use crate::platform::{
    transcriber::{Heard, Language, Listening, ModelFiles, Transcriber as Intent},
    Code,
};
use std::sync::{Arc, Mutex};

type Answer = dyn Fn(&[f32], Language, bool) -> Heard + Send + Sync;

/// A transcriber that answers from a function of the chunk, and keeps what it was asked.
pub struct Transcriber {
    answer: Arc<Answer>,
    /// The length in samples, the language and the `voices` flag of every chunk, in order.
    pub heard: Arc<Mutex<Vec<(usize, Language, bool)>>>,
    /// The length in samples of every provisional reading, in order. They never reach `heard`.
    pub glimpsed: Arc<Mutex<Vec<usize>>>,
}

impl Default for Transcriber {
    fn default() -> Self {
        Self::answering(|_, _, _| Heard::default())
    }
}

impl Transcriber {
    pub fn answering(answer: impl Fn(&[f32], Language, bool) -> Heard + Send + Sync + 'static) -> Self {
        Self { answer: Arc::new(answer), heard: Arc::default(), glimpsed: Arc::default() }
    }
}

impl Intent for Transcriber {
    fn open(&self, _: ModelFiles) -> Result<Box<dyn Listening>, Code> {
        Ok(Box::new(Session { answer: self.answer.clone(), heard: self.heard.clone(), glimpsed: self.glimpsed.clone() }))
    }
}

struct Session {
    answer: Arc<Answer>,
    heard: Arc<Mutex<Vec<(usize, Language, bool)>>>,
    glimpsed: Arc<Mutex<Vec<usize>>>,
}

impl Listening for Session {
    fn hear(&mut self, samples: &[f32], language: Language, voices: bool) -> Result<Heard, Code> {
        self.heard.lock().unwrap().push((samples.len(), language, voices));
        Ok((self.answer)(samples, language, voices))
    }

    /// The words of what the answer function says of the audio, marked with a trailing "…" so a test can tell a
    /// provisional text from a final one. No record in `heard`.
    fn hear_now(&mut self, samples: &[f32], language: Language) -> Result<String, Code> {
        self.glimpsed.lock().unwrap().push(samples.len());
        let heard = (self.answer)(samples, language, false);
        let words = heard.phrases.iter().map(|phrase| phrase.text.as_str()).collect::<Vec<_>>().join(" ");
        Ok(if words.is_empty() { words } else { format!("{words}…") })
    }
}
