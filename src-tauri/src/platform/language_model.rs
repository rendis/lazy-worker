//! A model on this device that reads text for the search: it turns text into vectors. The adapter runs the model
//! wherever the system keeps it safe (on macOS a sandboxed program with no network, which gets the model file as an open
//! descriptor). It answers in these domain terms. Nothing here names a helper, a pipe, or a framework. No model on this
//! device writes the summaries: the engine the person chose does (`meetings::engine`).

use super::Code;
use std::fs::File;

pub trait LanguageModel: Send + Sync {
    /// Loads an embedding model from its file, already opened and checked by the caller. It waits for the model, so it
    /// takes seconds.
    fn open_embedding(&self, model: File) -> Result<Box<dyn Embedding>, Code>;
}

/// An embedding model: turns text into a vector of length 1 whose direction says what the text is about, so the
/// dot product of two vectors is their similarity.
pub trait Embedding: Send {
    /// One vector for each text, in order, all of the same width. A text is plain text, never markup, and a text
    /// longer than the model reads is cut. At most `meetings_wire::llm::MAX_EMBED_TEXTS` texts a call.
    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, Code>;
}
