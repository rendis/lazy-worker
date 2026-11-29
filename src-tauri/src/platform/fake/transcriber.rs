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
}

impl Default for Transcriber {
    fn default() -> Self {
        Self::answering(|_, _, _| Heard::default())
    }
}

impl Transcriber {
    pub fn answering(answer: impl Fn(&[f32], Language, bool) -> Heard + Send + Sync + 'static) -> Self {
        Self { answer: Arc::new(answer), heard: Arc::default() }
    }
}

impl Intent for Transcriber {
    fn open(&self, _: ModelFiles) -> Result<Box<dyn Listening>, Code> {
        Ok(Box::new(Session { answer: self.answer.clone(), heard: self.heard.clone() }))
    }
}

struct Session {
    answer: Arc<Answer>,
    heard: Arc<Mutex<Vec<(usize, Language, bool)>>>,
}

impl Listening for Session {
    fn hear(&mut self, samples: &[f32], language: Language, voices: bool) -> Result<Heard, Code> {
        self.heard.lock().unwrap().push((samples.len(), language, voices));
        Ok((self.answer)(samples, language, voices))
    }
}
