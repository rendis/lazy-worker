//! The vault side of search (S6): what the index reads out of the vault, and the vectors it keeps in it.
//!
//! - The vectors of a meeting are one record of kind `EMBEDDINGS`, sealed with the key of the meeting like every record:
//!   a passage's digest, then its vector as bytes (`i8` with one scale), so a search over many meetings stays small in
//!   memory. A vector is used only while the digest of the text it came from is the digest of the passage now.
//! - The word index is in memory only. `Index` holds the passages of each meeting that the vault has decrypted for search,
//!   and `Vault::lock` clears it, so a locked vault keeps no word of a meeting. Nothing of it reaches the disk.
//! - What changed is told by the newest record number of each meeting, read with no decryption (`Container::newest`), so
//!   no write of the vault needs a hook.

use super::{id_of, meeting_of, records, Unlocked, Vault, LOCKED};
use crate::{
    meetings::search::{
        corpus::{Corpus, Docs},
        text::{summary_text, Parts},
    },
    platform::Code,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{hash_map::DefaultHasher, BTreeMap, HashMap, HashSet},
    hash::{Hash, Hasher},
    sync::{Arc, Mutex},
};

/// The records whose change changes what search finds or knows.
const SEARCHED: &[u8] = &[records::SEGMENT, records::SUMMARY, records::SUMMARY_DOC, records::NOTES, records::EMBEDDINGS, records::VOICES];
/// The start of a record of vectors. It names the model and the layout, so another model never reads these.
const MAGIC: &[u8; 4] = b"LWE1";
const DIGEST_LEN: usize = 16;
const MAX_DIM: usize = 4096;

/// The vector of one passage: a digest of the text it came from, and the numbers as bytes with one scale.
#[derive(Clone, Debug, PartialEq)]
pub struct Vector {
    pub digest: [u8; DIGEST_LEN],
    scale: f32,
    values: Vec<i8>,
}

/// The digest that ties a vector to the text it was made from.
pub fn digest(text: &str) -> [u8; DIGEST_LEN] {
    let mut out = [0u8; DIGEST_LEN];
    out.copy_from_slice(&Sha256::digest(text.as_bytes())[..DIGEST_LEN]);
    out
}

impl Vector {
    pub fn new(digest: [u8; DIGEST_LEN], vector: &[f32]) -> Self {
        let largest = vector.iter().fold(0f32, |largest, x| largest.max(x.abs()));
        let scale = if largest > 0.0 { largest / 127.0 } else { 1.0 };
        Self { digest, scale, values: vector.iter().map(|x| (x / scale).round().clamp(-127.0, 127.0) as i8).collect() }
    }

    pub fn dim(&self) -> usize {
        self.values.len()
    }

    /// The dot product with a vector of length 1: their similarity.
    pub fn dot(&self, other: &[f32]) -> f32 {
        self.scale * self.values.iter().zip(other).map(|(a, b)| *a as f32 * b).sum::<f32>()
    }
}

/// The record of a meeting's vectors, one for each passage that has one.
pub fn encode(vectors: &[Vector]) -> Vec<u8> {
    let dim = vectors.first().map_or(0, Vector::dim);
    let mut out = Vec::with_capacity(12 + vectors.len() * (DIGEST_LEN + 4 + dim));
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(dim as u32).to_le_bytes());
    out.extend_from_slice(&(vectors.len() as u32).to_le_bytes());
    for vector in vectors.iter().filter(|vector| vector.dim() == dim) {
        out.extend_from_slice(&vector.digest);
        out.extend_from_slice(&vector.scale.to_le_bytes());
        out.extend(vector.values.iter().map(|value| *value as u8));
    }
    out
}

/// The vectors of a record, or none when it is not one of ours (another model, a broken record).
pub fn decode(data: &[u8]) -> Option<Vec<Vector>> {
    if data.get(..4)? != MAGIC {
        return None;
    }
    let dim = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?) as usize;
    let count = u32::from_le_bytes(data.get(8..12)?.try_into().ok()?) as usize;
    let each = DIGEST_LEN + 4 + dim;
    if count == 0 {
        return Some(Vec::new());
    }
    if dim == 0 || dim > MAX_DIM || data.len() != 12 + count.checked_mul(each)? {
        return None;
    }
    data[12..]
        .chunks_exact(each)
        .map(|chunk| {
            Some(Vector {
                digest: chunk[..DIGEST_LEN].try_into().ok()?,
                scale: f32::from_le_bytes(chunk[DIGEST_LEN..DIGEST_LEN + 4].try_into().ok()?),
                values: chunk[DIGEST_LEN + 4..].iter().map(|byte| *byte as i8).collect(),
            })
        })
        .collect()
}

/// The text of a meeting as search reads it, with the vectors that it has.
pub struct Texts {
    pub meta: records::Meta,
    pub summary: String,
    pub notes: String,
    pub segments: Vec<(u64, String)>,
    pub stored: Vec<Vector>,
}

fn read_texts(unlocked: &Unlocked, meeting: u64) -> Result<Texts, Code> {
    let meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
    let mut segments: BTreeMap<u64, records::Segment> = BTreeMap::new();
    let (mut summary, mut doc, mut notes, mut stored) = (Vec::new(), Vec::new(), String::new(), Vec::new());
    let mut voices = records::Voices::default();
    for (sub, _, data) in unlocked.container.read(meeting, SEARCHED)? {
        match sub {
            records::SEGMENT => segments.extend(records::decode::<records::Segment>(&data).map(|segment| (segment.id, segment))),
            records::SUMMARY => summary = data.to_vec(),
            records::SUMMARY_DOC => doc = data.to_vec(),
            records::NOTES => notes = String::from_utf8_lossy(&data).into_owned(),
            records::VOICES => voices = records::decode(&data).unwrap_or_default(),
            _ => stored = decode(&data).unwrap_or_default(),
        }
    }
    // The people of a summary are tokens; search reads their names as of now, so a rename or a yes changes what is found.
    let roster = crate::meetings::summary::Roster::of(&voices, None, std::iter::empty::<records::Segment>());
    let (summary, doc) = (summary_text(&summary, &roster), summary_text(&doc, &roster));
    let mut segments: Vec<records::Segment> = segments.into_values().collect();
    segments.sort_by_key(|segment| (segment.start_ms, segment.id));
    // The summary that the person wrote replaces the one that the model made. A meeting kept as its summary has no transcript.
    let segments = if meta.summary_only { Vec::new() } else { segments.into_iter().map(|segment| (segment.id, segment.text)).collect() };
    // The pending items that the person edited are structured, so they are not in the text of their summary.
    let edited = !doc.trim().is_empty();
    let mut summary = if edited { doc } else { summary };
    if edited || meta.tasks_edited {
        for task in &meta.tasks {
            summary.push('\n');
            summary.push_str(&roster.resolve(&task.text, crate::meetings::export::Language::En));
        }
    }
    Ok(Texts { meta, summary, notes, segments, stored })
}

fn fingerprint(newest: u64, meta: &records::Meta) -> u64 {
    let mut hasher = DefaultHasher::new();
    newest.hash(&mut hasher);
    records::encode(meta).hash(&mut hasher);
    hasher.finish()
}

struct Cached {
    fingerprint: u64,
    docs: Arc<Docs>,
}

#[derive(Default)]
struct State {
    cached: HashMap<u64, Cached>,
    corpus: Option<Arc<Corpus>>,
}

/// What the vault keeps for search, in memory. `Vault::lock` clears it.
#[derive(Default)]
pub struct Index {
    /// One refresh at a time, and none while it clears.
    gate: Mutex<()>,
    state: Mutex<State>,
}

impl Index {
    /// Forgets every passage and every word. It waits for a refresh that runs.
    pub fn clear(&self) {
        let _one = self.gate.lock();
        if let Ok(mut state) = self.state.lock() {
            *state = State::default();
        }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.state.lock().map(|state| state.cached.is_empty() && state.corpus.is_none()).unwrap_or(false)
    }
}

impl Vault {
    /// Whether the vault is unlocked now. Search work never opens it: only the person does.
    pub fn is_open(&self) -> bool {
        self.inner.lock().map(|inner| inner.is_some()).unwrap_or(false)
    }

    /// Whether the search index holds nothing of a meeting.
    #[cfg(test)]
    pub fn search_index_empty(&self) -> bool {
        self.search.is_empty()
    }

    /// Whether a recording runs. Work that competes with its transcription waits.
    pub fn recording_active(&self) -> bool {
        self.recordings.load(std::sync::atomic::Ordering::SeqCst) > 0
    }

    /// The passages of every meeting, ready to search. It reads again only the meetings that changed since the last call.
    pub fn search_corpus(&self) -> Result<Arc<Corpus>, Code> {
        let _one = self.search.gate.lock().map_err(|_| LOCKED)?;
        let current: HashMap<u64, u64> = self.with(|unlocked| {
            let newest = unlocked.container.newest(SEARCHED);
            Ok(unlocked.index.iter().map(|(meeting, meta)| (*meeting, fingerprint(newest.get(meeting).copied().unwrap_or(0), meta))).collect())
        })?;
        let (changed, removed, built) = {
            let state = self.search.state.lock().map_err(|_| LOCKED)?;
            let changed: Vec<(u64, u64)> = current.iter().filter(|(meeting, print)| state.cached.get(meeting).is_none_or(|cached| cached.fingerprint != **print)).map(|(a, b)| (*a, *b)).collect();
            let removed: Vec<u64> = state.cached.keys().filter(|meeting| !current.contains_key(meeting)).copied().collect();
            (changed, removed, state.corpus.is_some())
        };
        let mut fresh = Vec::new();
        for (meeting, print) in &changed {
            // A meeting deleted since the list was made is gone from the next one.
            // The epoch is read under the same lock as the lines: a keep-only after it moves it (`put_embeddings`).
            let Ok((texts, epoch)) = self.with(|unlocked| Ok((read_texts(unlocked, *meeting)?, self.epoch(*meeting)))) else { continue };
            let parts = Parts { title: &texts.meta.title, tags: &texts.meta.tags, people: &texts.meta.people, summary: &texts.summary, notes: &texts.notes, segments: &texts.segments };
            let mut docs = Docs::new(*meeting, texts.meta.item(id_of(*meeting)), &parts, texts.stored.clone());
            docs.epoch = epoch;
            fresh.push((*meeting, Cached { fingerprint: *print, docs: Arc::new(docs) }));
        }
        let mut state = self.search.state.lock().map_err(|_| LOCKED)?;
        if built && fresh.is_empty() && removed.is_empty() {
            return state.corpus.clone().ok_or(LOCKED);
        }
        state.cached.extend(fresh);
        for meeting in removed {
            state.cached.remove(&meeting);
        }
        let mut docs: Vec<(u64, Arc<Docs>)> = state.cached.iter().map(|(meeting, cached)| (*meeting, cached.docs.clone())).collect();
        docs.sort_by_key(|(meeting, _)| *meeting);
        let corpus = Arc::new(Corpus::new(docs.into_iter().map(|(_, docs)| docs).collect()));
        state.corpus = Some(corpus.clone());
        Ok(corpus)
    }

    /// Replaces the vectors of a meeting. They are kept only while their digests are those of the passages. `epoch` is where
    /// the transcript stood when the passages were read (`Docs::epoch`): vectors of a meeting that let its transcript go
    /// since are refused under the lock, so no vector of a dropped line comes back.
    pub fn put_embeddings(&self, id: &str, epoch: u64, vectors: &[Vector]) -> Result<(), Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            if self.epoch(meeting) != epoch || !unlocked.index.contains_key(&meeting) {
                return Err(crate::meetings::NOT_FOUND);
            }
            unlocked.container.append(meeting, records::EMBEDDINGS, &encode(vectors))
        })
    }

    /// The vectors that a meeting has.
    pub fn embeddings(&self, id: &str) -> Result<Vec<Vector>, Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let found = unlocked.container.read(meeting, &[records::EMBEDDINGS])?.pop().and_then(|(_, _, data)| decode(&data));
            Ok(found.unwrap_or_default())
        })
    }

    /// The folder and every folder below it.
    pub fn folder_family(&self, folder: &str) -> Result<HashSet<String>, Code> {
        self.with(|unlocked| {
            let mut family: HashSet<String> = HashSet::from([folder.to_owned()]);
            loop {
                let before = family.len();
                for found in &unlocked.folders {
                    if found.parent.as_ref().is_some_and(|parent| family.contains(parent)) {
                        family.insert(found.id.clone());
                    }
                }
                if family.len() == before {
                    return Ok(family);
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vector_keeps_its_direction_through_the_record() {
        let a: Vec<f32> = (0..64).map(|i| ((i * 7 % 13) as f32 - 6.0) / 10.0).collect();
        let norm = a.iter().map(|x| x * x).sum::<f32>().sqrt();
        let a: Vec<f32> = a.iter().map(|x| x / norm).collect();
        let vectors = vec![Vector::new(digest("uno"), &a), Vector::new(digest("dos"), &a.iter().map(|x| -x).collect::<Vec<_>>())];
        let back = decode(&encode(&vectors)).unwrap();
        assert_eq!(back, vectors);
        assert!((back[0].dot(&a) - 1.0).abs() < 0.01, "{}", back[0].dot(&a));
        assert!((back[1].dot(&a) + 1.0).abs() < 0.01);
        assert_eq!(decode(&encode(&[])).unwrap(), vec![]);
    }

    #[test]
    fn a_record_that_is_not_ours_or_is_cut_reads_as_none() {
        let good = encode(&[Vector::new(digest("x"), &[0.6, 0.8])]);
        assert!(decode(&good).is_some());
        assert!(decode(&good[..good.len() - 1]).is_none());
        let mut other = good.clone();
        other[3] = b'2';
        assert!(decode(&other).is_none(), "another model or layout");
        assert!(decode(b"").is_none());
        let mut huge = good.clone();
        huge[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(&huge).is_none());
    }

    #[test]
    fn a_digest_follows_the_text() {
        assert_eq!(digest("a"), digest("a"));
        assert_ne!(digest("a"), digest("b"));
    }
}
