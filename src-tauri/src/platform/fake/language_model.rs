use crate::platform::{
    language_model::{Completion, LanguageModel as Intent, Part, Writing},
    Code,
};
use std::{
    fs::File,
    sync::{Arc, Mutex},
};

type Answer = dyn Fn(&[Part]) -> Result<String, Code> + Send + Sync;

/// A language model that answers from a function of the prompt, and keeps the prompts it was asked.
pub struct LanguageModel {
    answer: Arc<Answer>,
    pub asked: Arc<Mutex<Vec<Vec<Part>>>>,
}

impl Default for LanguageModel {
    fn default() -> Self {
        Self::answering(|_| Ok(String::new()))
    }
}

impl LanguageModel {
    pub fn answering(answer: impl Fn(&[Part]) -> Result<String, Code> + Send + Sync + 'static) -> Self {
        Self { answer: Arc::new(answer), asked: Arc::default() }
    }
}

impl Intent for LanguageModel {
    fn open(&self, _: File) -> Result<Box<dyn Writing>, Code> {
        Ok(Box::new(Session { answer: self.answer.clone(), asked: self.asked.clone() }))
    }
}

struct Session {
    answer: Arc<Answer>,
    asked: Arc<Mutex<Vec<Vec<Part>>>>,
}

impl Writing for Session {
    fn complete(&mut self, parts: &[Part], _: u32) -> Result<Completion, Code> {
        self.asked.lock().unwrap().push(parts.to_vec());
        let text = (self.answer)(parts)?;
        Ok(Completion { prompt_tokens: parts.iter().map(|part| part.text.len() as u32 / 4).sum(), output_tokens: text.len() as u32 / 4, text })
    }
}
