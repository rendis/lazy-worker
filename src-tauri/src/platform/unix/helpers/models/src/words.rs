//! What a speech model that answers with text and the moment of each word gives, and the phrases it makes.

use meetings_wire::{sew, Phrase, Word, SAMPLE_RATE};

pub struct Recognition {
    pub language: String,
    pub text: String,
    /// Milliseconds from the start of the audio.
    pub words: Vec<Word>,
}

impl Recognition {
    /// Moves the words, which were timed from `offset` ms of the chunk.
    pub fn shift(&mut self, offset: u64) {
        for word in &mut self.words {
            word.start_ms += offset;
            word.end_ms += offset;
        }
    }

    /// What was said next in the same chunk, in another language.
    pub fn join(&mut self, next: Self) {
        self.text = sew(&self.text, &next.text).trim().to_owned();
        self.words.extend(next.words);
        // The line has one language: the last, which is the one that goes on.
        self.language = next.language;
    }

    /// The phrases of the text: cut at a pause and where the voice changes (`Phrase::split`).
    pub fn phrases(self, samples: usize, pause: u64, voice: impl Fn(u64, u64, Option<u32>) -> Option<u32>) -> Vec<Phrase> {
        let Self { language, text, mut words } = self;
        if text.is_empty() {
            return Vec::new();
        }
        let duration = samples as u64 * 1000 / u64::from(SAMPLE_RATE);
        for word in &mut words {
            word.start_ms = word.start_ms.min(duration);
            word.end_ms = word.end_ms.min(duration);
        }
        let (start_ms, end_ms) = words.first().zip(words.last()).map_or((0, duration), |(first, last)| (first.start_ms, last.end_ms));
        Phrase { start_ms, end_ms, text, language: Some(language), voice: None, words }.split(Some(pause), voice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start_ms: u64, end_ms: u64) -> Word {
        Word { text: text.into(), start_ms, end_ms }
    }

    #[test]
    fn japanese_joins_without_a_space() {
        let read = |text: &str| Recognition { language: "ja".into(), text: text.into(), words: Vec::new() };
        let mut line = read("会議を");
        line.join(read("始めます。"));
        assert_eq!(line.text, "会議を始めます。");
        line.join(read("Good morning."));
        assert_eq!(line.text, "会議を始めます。 Good morning.");
    }

    #[test]
    fn turns_split_the_transcript_without_dropping_unaligned_words() {
        let recognition = Recognition { language: "es".into(), text: "Hola, uh mundo. Sí.".into(), words: vec![word("Hola,", 100, 300), word("mundo.", 400, 600), word("Sí.", 650, 1100)] };
        let phrases = recognition.phrases(SAMPLE_RATE as usize, 300, |start, _, _| Some(u32::from(start >= 650)));
        assert_eq!(phrases.len(), 2);
        assert_eq!((&*phrases[0].text, phrases[0].voice, phrases[0].end_ms), ("Hola, uh mundo.", Some(0), 600));
        assert_eq!((&*phrases[1].text, phrases[1].voice, phrases[1].end_ms), ("Sí.", Some(1), 1000));
    }
}
