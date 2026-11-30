use crate::platform::{
    language_model::{Completion, Embedding, LanguageModel as Intent, Part, Writing},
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
    /// The texts that embedding sessions were asked to embed.
    pub embedded: Arc<Mutex<Vec<String>>>,
}

impl Default for LanguageModel {
    fn default() -> Self {
        Self::answering(|_| Ok(String::new()))
    }
}

impl LanguageModel {
    pub fn answering(answer: impl Fn(&[Part]) -> Result<String, Code> + Send + Sync + 'static) -> Self {
        Self { answer: Arc::new(answer), asked: Arc::default(), embedded: Arc::default() }
    }
}

impl Intent for LanguageModel {
    fn open(&self, _: File) -> Result<Box<dyn Writing>, Code> {
        Ok(Box::new(Session { answer: self.answer.clone(), asked: self.asked.clone() }))
    }

    fn open_embedding(&self, _: File) -> Result<Box<dyn Embedding>, Code> {
        Ok(Box::new(Embedder { embedded: self.embedded.clone() }))
    }
}

/// An embedding session that makes a vector from the words of a text: each word adds to one of `DIM` places, so two
/// texts that share words are close and two that share none are not. It keeps the texts it was asked.
struct Embedder {
    embedded: Arc<Mutex<Vec<String>>>,
}

/// The width of a fake vector.
pub const DIM: usize = 64;

/// The vector of the fake embedding model for a text.
pub fn vector(text: &str) -> Vec<f32> {
    let mut vector = vec![0f32; DIM];
    for word in text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()) {
        let hash = word.to_lowercase().bytes().fold(5381u32, |hash, byte| hash.wrapping_mul(33) ^ byte as u32);
        vector[hash as usize % DIM] += 1.0;
    }
    let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        vector.iter_mut().for_each(|x| *x /= norm);
    } else {
        vector[0] = 1.0;
    }
    vector
}

impl Embedding for Embedder {
    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, Code> {
        self.embedded.lock().unwrap().extend(texts.iter().cloned());
        Ok(texts.iter().map(|text| vector(text)).collect())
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
