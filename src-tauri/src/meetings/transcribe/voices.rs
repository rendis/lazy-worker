//! The voices of the meeting channel ("Otros"). The helper separates the voices inside one chunk and measures how each
//! sounds (a speaker embedding). This book gives each sound a name that holds for the whole meeting: a voice that
//! sounds like one already heard is that voice, and a new sound is a new voice (`v1`, `v2`, ...).
//!
//! The match is the cosine similarity of the embedding with the average of each known voice. The average follows the
//! voice (weighted by how long it spoke), so the book gets better as the meeting goes. The embeddings are the
//! voiceprints that the vault keeps for naming people later (S7); they never leave the device.

/// How alike two embeddings must be to be one voice. Tuned on the voices of `poc/meetings/p8-speaker-names`: the
/// same person across chunks stays above it, and two people stay below.
pub const MATCH: f32 = 0.5;
/// The most voices one meeting has. A voice over this joins the nearest one.
pub const MAX_VOICES: usize = 24;
/// Speech longer than this adds no more weight to the average of a voice.
const WEIGHT_CAP_MS: f32 = 10_000.0;

pub struct Voice {
    pub id: String,
    /// The average embedding, with length 1.
    pub centroid: Vec<f32>,
    weight: f32,
}

impl Voice {
    /// How long this voice has spoken, as far as it counts (about, in milliseconds).
    pub fn speech_ms(&self) -> u64 {
        self.weight as u64
    }
}

#[derive(Default)]
pub struct Book {
    voices: Vec<Voice>,
    /// The voice that spoke last. A chunk too short to measure belongs to it.
    last: Option<usize>,
}

/// Which voice, and whether it was just made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    pub index: usize,
    pub new: bool,
}

fn normalized(embedding: &[f32]) -> Option<Vec<f32>> {
    let length = embedding.iter().map(|x| x * x).sum::<f32>().sqrt();
    (length > 1e-6 && embedding.iter().all(|x| x.is_finite())).then(|| embedding.iter().map(|x| x / length).collect())
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

impl Book {
    pub fn voices(&self) -> &[Voice] {
        &self.voices
    }

    pub fn id(&self, index: usize) -> &str {
        &self.voices[index].id
    }

    /// The voice that spoke last, for audio that cannot be measured.
    pub fn last(&self) -> Option<usize> {
        self.last
    }

    /// The voice of one measured sound. An embedding of another size than the first (a different model) is ignored.
    pub fn pick(&mut self, embedding: &[f32], speech_ms: u64) -> Option<Pick> {
        let unit = normalized(embedding)?;
        if self.voices.first().is_some_and(|voice| voice.centroid.len() != unit.len()) {
            return None;
        }
        let nearest = self
            .voices
            .iter()
            .enumerate()
            .map(|(index, voice)| (index, cosine(&voice.centroid, &unit)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let weight = (speech_ms as f32).clamp(1.0, WEIGHT_CAP_MS);
        let pick = match nearest {
            Some((index, similarity)) if similarity >= MATCH || self.voices.len() >= MAX_VOICES => {
                let voice = &mut self.voices[index];
                let merged: Vec<f32> = voice.centroid.iter().zip(&unit).map(|(old, new)| old * voice.weight + new * weight).collect();
                voice.centroid = normalized(&merged).unwrap_or_else(|| voice.centroid.clone());
                voice.weight = (voice.weight + weight).min(WEIGHT_CAP_MS * 6.0);
                Pick { index, new: false }
            }
            _ => {
                self.voices.push(Voice { id: format!("v{}", self.voices.len() + 1), centroid: unit, weight });
                Pick { index: self.voices.len() - 1, new: true }
            }
        };
        self.last = Some(pick.index);
        Some(pick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two directions that stand for two people, and a little noise around each.
    fn person(which: usize, wobble: f32) -> Vec<f32> {
        let mut v = vec![0.0; 8];
        v[which] = 1.0;
        v[(which + 4) % 8] = wobble;
        v
    }

    #[test]
    fn the_same_voice_keeps_its_name_and_another_voice_gets_a_new_one() {
        let mut book = Book::default();
        let first = book.pick(&person(0, 0.1), 4000).unwrap();
        assert_eq!(first, Pick { index: 0, new: true });
        assert_eq!(book.id(0), "v1");
        let again = book.pick(&person(0, 0.3), 2000).unwrap();
        assert_eq!(again, Pick { index: 0, new: false });
        let other = book.pick(&person(1, 0.1), 3000).unwrap();
        assert_eq!(other, Pick { index: 1, new: true });
        assert_eq!(book.id(1), "v2");
        assert_eq!(book.pick(&person(1, 0.2), 1000).unwrap().index, 1);
        assert_eq!(book.last(), Some(1));
    }

    #[test]
    fn a_voice_follows_the_average_of_what_it_said() {
        let mut book = Book::default();
        book.pick(&person(0, 0.0), 5000);
        for _ in 0..5 {
            book.pick(&[1.0, 0.6, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], 5000);
        }
        // The average has moved toward the second direction, so a sound near it still belongs to the voice.
        assert!(!book.pick(&[0.8, 0.8, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], 2000).unwrap().new);
        assert_eq!(book.voices().len(), 1);
    }

    #[test]
    fn a_sound_that_cannot_be_measured_is_ignored() {
        let mut book = Book::default();
        assert_eq!(book.pick(&[], 5000), None);
        assert_eq!(book.pick(&[0.0; 8], 5000), None);
        assert_eq!(book.pick(&[f32::NAN; 8], 5000), None);
        book.pick(&person(0, 0.0), 5000);
        assert_eq!(book.pick(&[1.0, 0.0], 5000), None, "another size is not this model");
        assert_eq!(book.voices().len(), 1);
    }

    #[test]
    fn a_crowd_over_the_limit_joins_the_nearest_voice() {
        let mut book = Book::default();
        for i in 0..MAX_VOICES {
            let mut v = vec![0.0; MAX_VOICES + 1];
            v[i] = 1.0;
            assert!(book.pick(&v, 1000).unwrap().new);
        }
        let mut v = vec![0.0; MAX_VOICES + 1];
        v[MAX_VOICES] = 1.0;
        assert!(!book.pick(&v, 1000).unwrap().new);
        assert_eq!(book.voices().len(), MAX_VOICES);
    }
}
