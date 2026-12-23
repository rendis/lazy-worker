//! Search of the library (S6): one box, words and meaning together.
//!
//! - **Words**: BM25 over passages (a title, the tags and people, the summary, the notes, and about 100 to 150 words of the
//!   transcript each), with letters folded, no accents, and no stop words. A query word of four characters or more also
//!   matches the beginning of a longer word, which stands in for a stem. `corpus`, `text`.
//! - **Meaning**: EmbeddingGemma 300M (Q8_0) in the sandboxed helper `meetings-llm` (started with `embed`), which gets the
//!   model as an open descriptor and has no network. Its vectors live in the vault, one record for each meeting, tied to
//!   the text that made them by a digest. A query is embedded for each search and never kept. `vault::search`.
//! - **Together**: reciprocal rank fusion of the two rankings, grouped by meeting, with the best passage as the snippet.
//!   Without the model, or when the helper fails, the answer is words only, never an error.
//!
//! The index works in the background: a thread that runs while the vault is open and the model is on this device. It
//! embeds a meeting once it has been quiet for a while, never while a recording runs (the transcription needs the device),
//! and it closes the helper after three minutes with no work. The word index is in memory and the vault's `lock` clears it.
//! Nothing here logs or returns a text of a meeting in an error: codes only.

pub mod corpus;
pub mod text;

#[cfg(test)]
mod real_tests;
#[cfg(test)]
mod tests;

use crate::{
    meetings::{
        model::{Filter, Item},
        models::ModelStore,
        vault::{search::Vector, Vault},
    },
    platform::{Code, Embedding, LanguageModel},
};
use corpus::{fuse, query_prompt, Docs};
use meetings_wire::llm::{MAX_EMBED_TEXT, MAX_EMBED_TEXTS};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, Weak},
    thread,
    time::{Duration, Instant},
};
use text::{snippet, tokens, Kind};

/// The most meetings that an answer lists.
const LIMIT: usize = 50;
/// A passage whose meaning is less close than this to the query is not a hit by meaning.
pub const MIN_MEANING: f32 = 0.30;
/// How long the helper stays loaded with no work.
const IDLE: Duration = Duration::from_secs(180);
/// A meeting that has not changed for this long is indexed. A recording grows every few seconds.
const QUIET: Duration = Duration::from_secs(20);
const TICK: Duration = Duration::from_secs(10);
/// After the helper failed, the next try waits this long.
const RETRY: Duration = Duration::from_secs(60);
/// The code of an embedding that failed. Nothing of the text is in it.
const FAILED: Code = "meetingsSearchFailed";

/// One meeting that the query found, with the passage that matched best.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub item: Item,
    pub kind: Kind,
    /// Plain text: about 240 characters around the match.
    pub snippet: String,
    /// The first segment of a passage of the transcript, so the view can jump to it.
    pub segment: Option<u64>,
    /// The passage was found by its meaning, with none of the words of the query.
    pub meaning: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub hits: Vec<Hit>,
    /// The meaning of the query was used. When it is not, the answer is words only.
    pub meaning: bool,
    /// How many meetings wait for their vectors. Their words are searched, their meaning is not yet.
    pub pending: usize,
}

#[derive(Default)]
struct Session {
    open: Option<(Box<dyn Embedding>, Instant)>,
    failed: Option<Instant>,
}

pub struct Search {
    vault: Arc<Vault>,
    model: Arc<dyn LanguageModel>,
    store: Arc<ModelStore>,
    session: Mutex<Session>,
}

/// The text that the helper gets: a long passage is cut, at a character.
fn clip(prompt: &str) -> String {
    if prompt.len() <= MAX_EMBED_TEXT {
        return prompt.to_owned();
    }
    let mut end = MAX_EMBED_TEXT;
    while !prompt.is_char_boundary(end) {
        end -= 1;
    }
    prompt[..end].to_owned()
}

impl Search {
    /// Search over `vault`. A thread follows the vault and indexes it in the background, for as long as this lives.
    pub fn new(vault: Arc<Vault>, model: Arc<dyn LanguageModel>, store: Arc<ModelStore>) -> Arc<Self> {
        let search = Self::manual(vault, model, store);
        let weak: Weak<Self> = Arc::downgrade(&search);
        thread::Builder::new()
            .name("meetings-search".into())
            .spawn(move || loop {
                thread::sleep(TICK);
                let Some(search) = weak.upgrade() else { return };
                let _ = search.index_pending(QUIET);
                search.close_if_idle();
            })
            .ok();
        search
    }

    /// Search with no background thread: the caller says when to index.
    pub fn manual(vault: Arc<Vault>, model: Arc<dyn LanguageModel>, store: Arc<ModelStore>) -> Arc<Self> {
        Arc::new(Self { vault, model, store, session: Mutex::default() })
    }

    fn close_if_idle(&self) {
        if let Ok(mut session) = self.session.lock() {
            if session.open.as_ref().is_some_and(|(_, used)| used.elapsed() >= IDLE) {
                session.open = None;
            }
        }
    }

    /// Runs `work` on the embedding session, which it opens first when none is open: the model is checked against its hash
    /// through the descriptor that the helper gets. A helper that fails is dropped, and the next try waits.
    fn with_session<T>(&self, work: impl FnOnce(&mut dyn Embedding) -> Result<T, Code>) -> Result<T, Code> {
        let mut session = self.session.lock().map_err(|_| FAILED)?;
        if session.open.is_none() {
            if session.failed.is_some_and(|at| at.elapsed() < RETRY) {
                return Err(FAILED);
            }
            let opened = self.store.open_embedding().and_then(|file| self.model.open_embedding(file));
            match opened {
                Ok(opened) => session.open = Some((opened, Instant::now())),
                Err(code) => {
                    session.failed = Some(Instant::now());
                    return Err(code);
                }
            }
        }
        let (embedding, used) = session.open.as_mut().expect("the session was opened above");
        let result = work(embedding.as_mut());
        *used = Instant::now();
        if result.is_err() {
            session.open = None;
            session.failed = Some(Instant::now());
        }
        result
    }

    /// Embeds the passages that have no vector, for every meeting that has been quiet for `quiet`, and writes the vectors
    /// to the vault. Returns how many meetings it wrote. It does nothing while the vault is locked, a recording runs, or
    /// the model is not on this device.
    pub fn index_pending(&self, quiet: Duration) -> Result<usize, Code> {
        if !self.store.embedding_ready() || !self.vault.is_open() || self.vault.recording_active() {
            return Ok(0);
        }
        let corpus = self.vault.search_corpus()?;
        let mut written = 0;
        for doc in corpus.docs.iter().filter(|doc| doc.stale() && doc.built.elapsed() >= quiet) {
            if self.vault.recording_active() || !self.vault.is_open() {
                break;
            }
            let mut fresh: HashMap<usize, Vector> = HashMap::new();
            let missing = doc.missing();
            for places in missing.chunks(MAX_EMBED_TEXTS) {
                // The meeting let its transcript go meanwhile: what is in flight is dropped, and nothing more is embedded.
                if self.vault.stand(&doc.item.id).epoch != doc.epoch {
                    break;
                }
                let prompts: Vec<String> = places.iter().map(|place| clip(doc.prompt(*place))).collect();
                let vectors = self.with_session(|embedding| embedding.embed(&prompts))?;
                if vectors.len() != places.len() {
                    return Err(FAILED);
                }
                for (place, vector) in places.iter().zip(vectors) {
                    fresh.insert(*place, Vector::new(doc.digest(*place), &vector));
                }
            }
            let record: Vec<Vector> = (0..doc.passages.len()).filter_map(|place| doc.vectors[place].clone().or_else(|| fresh.remove(&place))).collect();
            // A meeting deleted, locked or kept as its summary since is no loss: the next pass has the new state, and the
            // vault refuses vectors read before the transcript went (`put_embeddings`).
            if self.vault.put_embeddings(&doc.item.id, doc.epoch, &record).is_ok() {
                written += 1;
            }
        }
        Ok(written)
    }

    /// How alike a text is to each of some names, by meaning (cosine, -1 to 1): what decides whether two tags are one subject.
    /// Fails when the model of meaning is not on this device; nothing is kept.
    pub fn similarity(&self, text: &str, names: &[String]) -> Result<Vec<f32>, Code> {
        if names.is_empty() {
            return Ok(Vec::new());
        }
        if !self.store.embedding_ready() {
            return Err(FAILED);
        }
        let prompts: Vec<String> = std::iter::once(text).chain(names.iter().map(String::as_str)).map(|name| clip(&corpus::document_prompt("", name))).collect();
        let mut vectors = Vec::with_capacity(prompts.len());
        for chunk in prompts.chunks(MAX_EMBED_TEXTS) {
            vectors.extend(self.with_session(|embedding| embedding.embed(chunk))?);
        }
        let (first, rest) = vectors.split_first().ok_or(FAILED)?;
        let norm = |vector: &[f32]| vector.iter().map(|value| value * value).sum::<f32>().sqrt().max(1e-9);
        Ok(rest.iter().map(|vector| first.iter().zip(vector).map(|(a, b)| a * b).sum::<f32>() / (norm(first) * norm(vector))).collect())
    }

    /// The meetings that match `query` and `filter`, by words and, when the model is on this device, by meaning.
    pub fn search(&self, query: &str, filter: &Filter) -> Result<Answer, Code> {
        self.query(query, filter, true)
    }

    /// `search`, with the meaning side left out when `meaning` is false.
    pub fn query(&self, query: &str, filter: &Filter, meaning: bool) -> Result<Answer, Code> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Answer::default());
        }
        let corpus = self.vault.search_corpus()?;
        let family = match &filter.folder {
            Some(folder) if !folder.is_empty() => Some(self.vault.folder_family(folder)?),
            _ => None,
        };
        // An empty folder is the inbox: what is not filed.
        let inbox = filter.folder.as_deref() == Some("");
        let allow = |doc: &Docs| {
            let item = &doc.item;
            (!inbox || item.folder.is_none())
                && family.as_ref().is_none_or(|family| item.folder.as_ref().is_some_and(|folder| family.contains(folder)))
                && filter.tag.as_ref().is_none_or(|tag| item.tags.contains(tag))
                && filter.person.as_ref().is_none_or(|person| item.people.contains(person))
                && filter.from.is_none_or(|from| item.started_at >= from)
                && filter.to.is_none_or(|to| item.started_at <= to)
        };
        let mut words = tokens(query);
        let mut once = HashSet::new();
        words.retain(|word| once.insert(word.clone()));
        let vector = if meaning && corpus.has_vectors() && self.store.embedding_ready() {
            self.with_session(|embedding| embedding.embed(&[clip(&query_prompt(query))])).ok().and_then(|mut vectors| vectors.pop())
        } else {
            None
        };
        let by_words = if words.is_empty() { Vec::new() } else { corpus.keyword(&words, &allow) };
        let by_meaning: Vec<_> = vector.as_ref().map(|vector| corpus.semantic(vector, &allow)).unwrap_or_default().into_iter().filter(|(_, similarity)| *similarity >= MIN_MEANING).collect();
        let mut seen = HashSet::new();
        let mut hits = Vec::new();
        for found in fuse(&by_words, &by_meaning) {
            let (doc, place) = corpus.at(found.passage);
            if !seen.insert(doc.meeting) {
                continue;
            }
            let passage = &doc.passages[place];
            hits.push(Hit { item: doc.item.clone(), kind: passage.kind, snippet: snippet(&passage.text, &words), segment: passage.segment, meaning: !found.by_words });
            if hits.len() == LIMIT {
                break;
            }
        }
        Ok(Answer { hits, meaning: vector.is_some(), pending: corpus.pending().0 })
    }
}
