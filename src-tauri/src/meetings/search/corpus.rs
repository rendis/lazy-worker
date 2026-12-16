//! The passages of the meetings and the two ways to rank them: by words (BM25) and by meaning (the dot product of vectors
//! of length 1). `fuse` joins the two rankings by rank. All of it is in memory, built from text that the vault decrypted,
//! and dropped when the vault locks.

use super::text::{passages, tokens, Parts, Passage, PREFIX_MIN};
use crate::meetings::{
    model::Item,
    vault::search::{digest, Vector},
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Instant,
};

const K1: f32 = 1.2;
const B: f32 = 0.75;
/// A word of the query also counts as the beginning of a longer word of a passage, a little less than the same word.
const PREFIX_WEIGHT: f32 = 0.7;
const PREFIX_MAX: usize = 30;
/// The ranks that fusion reads from each side, and its constant (the one of the paper that introduced it).
const TOP: usize = 100;
const RRF_K: f32 = 60.0;

/// The prompt that EmbeddingGemma wants for a passage and for a query (the model card of Google).
pub fn document_prompt(title: &str, text: &str) -> String {
    let title = title.trim();
    format!("title: {} | text: {}", if title.is_empty() { "none" } else { title }, text)
}

pub fn query_prompt(query: &str) -> String {
    format!("task: search result | query: {query}")
}

/// One meeting for search: its passages, the words of each, and the vectors that belong to the text now.
pub struct Docs {
    pub meeting: u64,
    pub item: Item,
    pub passages: Vec<Passage>,
    /// The digest of the prompt of each passage.
    digests: Vec<[u8; 16]>,
    prompts: Vec<String>,
    terms: Vec<Vec<(String, u16)>>,
    lens: Vec<u32>,
    pub vectors: Vec<Option<Vector>>,
    /// The record holds vectors of text that is not here any more (a passage that changed, or a transcript that is gone).
    extra: bool,
    /// When this was read, which is when the meeting last changed. A meeting that still grows is not indexed yet.
    pub built: Instant,
    /// Where the transcript stood when this was read (`Vault::stand`): vectors made from it are refused once it moved.
    pub epoch: u64,
}

impl Docs {
    pub fn new(meeting: u64, item: Item, parts: &Parts, stored: Vec<Vector>) -> Self {
        let passages = passages(parts);
        let prompts: Vec<String> = passages.iter().map(|passage| document_prompt(parts.title, &passage.text)).collect();
        let digests: Vec<[u8; 16]> = prompts.iter().map(|prompt| digest(prompt)).collect();
        let mut terms = Vec::with_capacity(passages.len());
        let mut lens = Vec::with_capacity(passages.len());
        for passage in &passages {
            let all = tokens(&passage.text);
            lens.push(all.len() as u32);
            let mut counts: HashMap<String, u16> = HashMap::new();
            for token in all {
                let count = counts.entry(token).or_default();
                *count = count.saturating_add(1);
            }
            terms.push(counts.into_iter().collect());
        }
        let extra = stored.len() != passages.len() || stored.iter().any(|vector| !digests.contains(&vector.digest));
        let by_digest: HashMap<[u8; 16], Vector> = stored.into_iter().map(|vector| (vector.digest, vector)).collect();
        let vectors = digests.iter().map(|digest| by_digest.get(digest).cloned()).collect();
        Self { meeting, item, passages, digests, prompts, terms, lens, vectors, extra, built: Instant::now(), epoch: 0 }
    }

    /// The passages that have no vector yet.
    pub fn missing(&self) -> Vec<usize> {
        (0..self.passages.len()).filter(|place| self.vectors[*place].is_none()).collect()
    }

    /// The vectors are not the ones of the text now: some are missing, or the record holds what is gone.
    pub fn stale(&self) -> bool {
        self.extra || self.vectors.iter().any(Option::is_none)
    }

    pub fn prompt(&self, place: usize) -> &str {
        &self.prompts[place]
    }

    pub fn digest(&self, place: usize) -> [u8; 16] {
        self.digests[place]
    }
}

/// A passage found by one side, by its place in the corpus.
pub type Ranked = (u32, f32);

pub struct Corpus {
    pub docs: Vec<Arc<Docs>>,
    /// For each passage of the corpus: its meeting (a place in `docs`) and its place in that meeting.
    owner: Vec<(u32, u32)>,
    postings: BTreeMap<String, Vec<(u32, u16)>>,
    lens: Vec<u32>,
    average: f32,
}

impl Corpus {
    pub fn new(docs: Vec<Arc<Docs>>) -> Self {
        let mut owner = Vec::new();
        let mut lens = Vec::new();
        let mut postings: BTreeMap<String, Vec<(u32, u16)>> = BTreeMap::new();
        for (at, doc) in docs.iter().enumerate() {
            for place in 0..doc.passages.len() {
                let global = owner.len() as u32;
                owner.push((at as u32, place as u32));
                lens.push(doc.lens[place]);
                for (term, count) in &doc.terms[place] {
                    postings.entry(term.clone()).or_default().push((global, *count));
                }
            }
        }
        let average = if lens.is_empty() { 1.0 } else { (lens.iter().map(|len| *len as f32).sum::<f32>() / lens.len() as f32).max(1.0) };
        Self { docs, owner, postings, lens, average }
    }

    pub fn passages(&self) -> usize {
        self.owner.len()
    }

    /// The meeting and the place of a passage of the corpus.
    pub fn at(&self, passage: u32) -> (&Arc<Docs>, usize) {
        let (doc, place) = self.owner[passage as usize];
        (&self.docs[doc as usize], place as usize)
    }

    /// How many meetings wait for their vectors, and how many there are.
    pub fn pending(&self) -> (usize, usize) {
        (self.docs.iter().filter(|doc| doc.stale()).count(), self.docs.len())
    }

    /// Whether any passage has a vector.
    pub fn has_vectors(&self) -> bool {
        self.docs.iter().any(|doc| doc.vectors.iter().any(Option::is_some))
    }

    /// The passages that hold a word of the query, best first (BM25). A word of four characters or more also counts as the
    /// beginning of a longer word.
    pub fn keyword(&self, query: &[String], allow: &dyn Fn(&Docs) -> bool) -> Vec<Ranked> {
        let total = self.passages() as f32;
        let mut scores: HashMap<u32, f32> = HashMap::new();
        for word in query {
            let mut best: HashMap<u32, f32> = HashMap::new();
            let tokens: Vec<(&String, &Vec<(u32, u16)>)> = if word.chars().count() >= PREFIX_MIN {
                self.postings.range(word.clone()..).take_while(|(token, _)| token.starts_with(word.as_str())).take(PREFIX_MAX).collect()
            } else {
                self.postings.get_key_value(word).into_iter().collect()
            };
            for (token, list) in tokens {
                let weight = if token == word { 1.0 } else { PREFIX_WEIGHT };
                let idf = (1.0 + (total - list.len() as f32 + 0.5) / (list.len() as f32 + 0.5)).ln();
                for (passage, count) in list {
                    let tf = *count as f32;
                    let norm = 1.0 - B + B * self.lens[*passage as usize] as f32 / self.average;
                    let score = weight * idf * tf * (K1 + 1.0) / (tf + K1 * norm);
                    let entry = best.entry(*passage).or_default();
                    *entry = entry.max(score);
                }
            }
            for (passage, score) in best {
                *scores.entry(passage).or_default() += score;
            }
        }
        let mut ranked: Vec<Ranked> = scores.into_iter().filter(|(passage, _)| allow(self.at(*passage).0)).collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        ranked.truncate(TOP);
        ranked
    }

    /// The passages whose vector is close to the vector of the query, best first, with their similarity.
    pub fn semantic(&self, query: &[f32], allow: &dyn Fn(&Docs) -> bool) -> Vec<Ranked> {
        let mut ranked = Vec::new();
        let mut global = 0u32;
        for doc in &self.docs {
            let allowed = allow(doc);
            for vector in &doc.vectors {
                if let Some(vector) = vector.as_ref().filter(|vector| allowed && vector.dim() == query.len()) {
                    ranked.push((global, vector.dot(query)));
                }
                global += 1;
            }
        }
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        ranked.truncate(TOP);
        ranked
    }
}

/// A passage after fusion.
#[derive(Debug, PartialEq)]
pub struct Fused {
    pub passage: u32,
    pub score: f32,
    pub by_words: bool,
}

/// Reciprocal rank fusion: a passage scores `1 / (60 + rank)` for each list that has it, so one that both sides like
/// comes first and the scales of the two sides never need to match.
pub fn fuse(words: &[Ranked], meaning: &[Ranked]) -> Vec<Fused> {
    let mut all: HashMap<u32, Fused> = HashMap::new();
    for (rank, (passage, _)) in words.iter().enumerate() {
        all.insert(*passage, Fused { passage: *passage, score: 1.0 / (RRF_K + rank as f32 + 1.0), by_words: true });
    }
    for (rank, (passage, _)) in meaning.iter().enumerate() {
        let add = 1.0 / (RRF_K + rank as f32 + 1.0);
        all.entry(*passage).and_modify(|fused| fused.score += add).or_insert(Fused { passage: *passage, score: add, by_words: false });
    }
    let mut fused: Vec<Fused> = all.into_values().collect();
    fused.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.passage.cmp(&b.passage)));
    fused
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings::search::text::Kind;

    fn item(id: &str) -> Item {
        Item { id: id.into(), title: id.into(), started_at: 0, seconds: 0, app: None, folder: None, tags: vec![], people: vec![], favorite: false, cover: None, waiting: false, unnamed: 0, suggested_title: None, title_auto: false, kind: None, series: None, suggested: None, organized: None, tasks: Vec::new() }
    }

    fn docs(meeting: u64, title: &str, summary: &str, segments: &[(u64, &str)]) -> Arc<Docs> {
        let segments: Vec<(u64, String)> = segments.iter().map(|(id, text)| (*id, text.to_string())).collect();
        Arc::new(Docs::new(meeting, item(&format!("{meeting}")), &Parts { title, tags: &[], people: &[], summary, notes: "", segments: &segments }, vec![]))
    }

    fn all(_: &Docs) -> bool {
        true
    }

    fn query(text: &str) -> Vec<String> {
        tokens(text)
    }

    #[test]
    fn words_rank_the_passage_that_has_them_and_the_rarer_word_counts_more() {
        let corpus = Corpus::new(vec![
            docs(1, "Precios", "", &[(1, "hablamos del lanzamiento y de los precios del plan anual")]),
            docs(2, "Equipo", "", &[(1, "contratamos a una persona para el equipo de soporte")]),
            docs(3, "Auditoria", "", &[(1, "la auditoria de seguridad encontro dos problemas")]),
        ]);
        let found = corpus.keyword(&query("precios"), &all);
        let places: Vec<(u64, Kind)> = found.iter().map(|(passage, _)| (corpus.at(*passage).0.meeting, corpus.at(*passage).0.passages[corpus.at(*passage).1].kind)).collect();
        assert_eq!(places.len(), 2, "the title and the transcript of the first meeting: {places:?}");
        assert!(places.iter().all(|(meeting, _)| *meeting == 1));
        assert_eq!(places[0].1, Kind::Title, "a short passage with the word ranks over a long one");
        // Accents fold in the query and in the text, and the query is a stem of the word.
        assert_eq!(corpus.keyword(&query("AUDITORÍA seguridad"), &all).len(), 2);
        assert_eq!(corpus.keyword(&query("segur"), &all).len(), 1, "four characters or more match the beginning of a word");
        assert!(corpus.keyword(&query("seg"), &all).is_empty(), "three characters match whole words only");
        assert!(corpus.keyword(&query("el de y los"), &all).is_empty(), "stop words say nothing");
        // The filter keeps out a meeting.
        assert!(corpus.keyword(&query("precios"), &|doc| doc.meeting != 1).is_empty());
    }

    #[test]
    fn a_word_that_few_passages_have_beats_one_that_many_have() {
        let many: Vec<(u64, &str)> = vec![(1, "reunion semanal de seguimiento"), (2, "reunion de equipo")];
        let corpus = Corpus::new(vec![docs(1, "A", "", &many), docs(2, "B", "", &[(1, "reunion con un presupuesto nuevo")])]);
        let found = corpus.keyword(&query("reunion presupuesto"), &all);
        assert_eq!(corpus.at(found[0].0).0.meeting, 2, "presupuesto is rare and reunion is everywhere");
    }

    #[test]
    fn fusion_puts_first_what_both_sides_like_and_keeps_what_only_one_finds() {
        let words = [(10, 5.0), (11, 4.0), (12, 3.0)];
        let meaning = [(12, 0.9), (13, 0.8), (10, 0.7)];
        let fused = fuse(&words, &meaning);
        assert_eq!(fused.iter().map(|f| f.passage).collect::<Vec<_>>(), [10, 12, 11, 13]);
        assert!(fused[0].by_words && !fused[3].by_words);
        assert!(fuse(&[], &[]).is_empty());
        assert_eq!(fuse(&[], &meaning).len(), 3);
    }

    #[test]
    fn a_vector_counts_only_while_the_text_that_made_it_is_the_same() {
        fn parts(text: &str) -> Parts<'_> {
            Parts { title: "T", tags: &[], people: &[], summary: text, notes: "", segments: &[] }
        }
        let first = Docs::new(1, item("1"), &parts("uno"), vec![]);
        assert!(first.stale() && first.missing() == vec![0, 1]);
        let stored: Vec<Vector> = (0..2).map(|place| Vector::new(first.digest(place), &[1.0, 0.0])).collect();
        let same = Docs::new(1, item("1"), &parts("uno"), stored.clone());
        assert!(!same.stale() && same.vectors.iter().all(Option::is_some));
        let changed = Docs::new(1, item("1"), &parts("otra cosa"), stored.clone());
        assert!(changed.stale());
        assert_eq!(changed.missing(), vec![1], "the title is the same, the summary is not");
        // Text that is gone leaves vectors that nothing uses: the record is stale until it is written again.
        let gone = Docs::new(1, item("1"), &Parts { title: "T", tags: &[], people: &[], summary: "", notes: "", segments: &[] }, stored);
        assert!(gone.missing().is_empty() && gone.stale());
        assert_eq!(document_prompt("", "x"), "title: none | text: x");
        assert_eq!(query_prompt("q"), "task: search result | query: q");
    }

    #[test]
    fn meaning_ranks_by_the_dot_product_of_the_vectors_and_skips_a_meeting_that_the_filter_drops() {
        let make = |meeting: u64, vector: &[f32]| {
            let probe = Docs::new(meeting, item(&format!("{meeting}")), &Parts { title: "T", tags: &[], people: &[], summary: "", notes: "", segments: &[] }, vec![]);
            Arc::new(Docs::new(meeting, item(&format!("{meeting}")), &Parts { title: "T", tags: &[], people: &[], summary: "", notes: "", segments: &[] }, vec![Vector::new(probe.digest(0), vector)]))
        };
        let corpus = Corpus::new(vec![make(1, &[1.0, 0.0]), make(2, &[0.8, 0.6]), make(3, &[0.0, 1.0])]);
        let found = corpus.semantic(&[1.0, 0.0], &all);
        assert_eq!(found.iter().map(|(passage, _)| corpus.at(*passage).0.meeting).collect::<Vec<_>>(), [1, 2, 3]);
        assert!((found[1].1 - 0.8).abs() < 0.01);
        assert_eq!(corpus.semantic(&[1.0, 0.0], &|doc| doc.meeting == 3).len(), 1);
        assert!(corpus.semantic(&[1.0, 0.0, 0.0], &all).is_empty(), "another width is no match");
        assert!(corpus.has_vectors());
        assert_eq!(corpus.pending(), (0, 3));
    }
}
