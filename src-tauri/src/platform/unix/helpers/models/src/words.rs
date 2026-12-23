//! What a speech model that answers with text and the moment of each word gives, and the phrases it makes.

use meetings_wire::{Phrase, SAMPLE_RATE};

pub struct Word {
    pub text: String,
    /// Milliseconds from the start of the audio.
    pub start: u64,
    pub end: u64,
}

pub struct Recognition {
    pub text: String,
    pub words: Vec<Word>,
}

impl Recognition {
    /// Use the timing and speaker changes without rewriting the model's text or dropping unaligned words.
    pub fn phrases(
        self,
        language: Option<&str>,
        samples: usize,
        pause: u64,
        voice: impl Fn(u64, u64) -> Option<u32>,
    ) -> Vec<Phrase> {
        let Self { text, words } = self;
        if text.is_empty() {
            return Vec::new();
        }
        let phrase = |text: &str, start_ms, end_ms, voice| Phrase {
            start_ms,
            end_ms,
            text: text.trim().to_owned(),
            language: language.map(str::to_owned),
            voice,
        };
        let duration = samples as u64 * 1000 / u64::from(SAMPLE_RATE);
        let mut byte = 0;
        let aligned: Option<Vec<_>> = words
            .iter()
            .map(|word| {
                let offset = byte + text.get(byte..)?.find(&word.text)?;
                byte = offset + word.text.len();
                Some((offset, word.start.min(duration), word.end.min(duration)))
            })
            .collect();
        let Some(aligned) = aligned.filter(|aligned| !aligned.is_empty()) else {
            return vec![phrase(&text, 0, duration, voice(0, duration))];
        };
        let (_, mut start, mut end) = aligned[0];
        let mut speaker = voice(start, end);
        let mut from = 0;
        let mut phrases = Vec::new();
        for &(offset, start_ms, end_ms) in &aligned[1..] {
            let next = voice(start_ms, end_ms);
            if next != speaker || start_ms.saturating_sub(end) >= pause {
                phrases.push(phrase(&text[from..offset], start, end, speaker));
                start = start_ms;
                from = offset;
                speaker = next;
            }
            end = end_ms;
        }
        phrases.push(phrase(&text[from..], start, end, speaker));
        phrases
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_split_the_transcript_without_dropping_unaligned_words() {
        let recognition = Recognition {
            text: "Hola, uh mundo. Sí.".into(),
            words: vec![
                Word {
                    text: "Hola,".into(),
                    start: 100,
                    end: 300,
                },
                Word {
                    text: "mundo.".into(),
                    start: 400,
                    end: 600,
                },
                Word {
                    text: "Sí.".into(),
                    start: 650,
                    end: 1100,
                },
            ],
        };
        let phrases = recognition.phrases(Some("es"), SAMPLE_RATE as usize, 300, |start, _| {
            Some(u32::from(start >= 650))
        });
        assert_eq!(phrases.len(), 2);
        assert_eq!(
            (&*phrases[0].text, phrases[0].voice, phrases[0].end_ms),
            ("Hola, uh mundo.", Some(0), 600)
        );
        assert_eq!(
            (&*phrases[1].text, phrases[1].voice, phrases[1].end_ms),
            ("Sí.", Some(1), 1000)
        );
    }
}
