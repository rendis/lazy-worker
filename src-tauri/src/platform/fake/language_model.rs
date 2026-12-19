use crate::platform::{
    language_model::{Embedding, LanguageModel as Intent},
    Code,
};
use std::{
    fs::File,
    sync::{Arc, Mutex},
};

/// An embedding model that makes a vector from the words of a text, and keeps the texts it was asked to embed.
#[derive(Default)]
pub struct LanguageModel {
    pub embedded: Arc<Mutex<Vec<String>>>,
}

impl Intent for LanguageModel {
    fn open_embedding(&self, _: File) -> Result<Box<dyn Embedding>, Code> {
        Ok(Box::new(Embedder { embedded: self.embedded.clone() }))
    }
}

/// An embedding session: each word adds to one of `DIM` places, so two texts that share words are close and two that
/// share none are not.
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
