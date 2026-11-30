//! A language model on this device: writes text from text. The adapter runs the model wherever the system keeps it
//! safe (on macOS a sandboxed program with no network, which gets the model file as an open descriptor). It answers
//! in these domain terms. Nothing here names a helper, a pipe, or a framework.
//!
//! A session keeps the model loaded, so open one for as long as work comes. The prompt is made of parts: a trusted
//! part is ours, an untrusted part comes from a meeting and is never read as markup of the model.

use super::Code;
use std::fs::File;

pub use meetings_wire::llm::Part;

/// What the model wrote, and how much it read and wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub text: String,
    pub prompt_tokens: u32,
    pub output_tokens: u32,
}

pub trait LanguageModel: Send + Sync {
    /// Loads the model from its file, already opened and checked by the caller. It waits for the model, so it takes
    /// seconds.
    fn open(&self, model: File) -> Result<Box<dyn Writing>, Code>;

    /// Loads an embedding model from its file, with the same care as `open`.
    fn open_embedding(&self, model: File) -> Result<Box<dyn Embedding>, Code>;
}

/// An embedding model: turns text into a vector of length 1 whose direction says what the text is about, so the
/// dot product of two vectors is their similarity.
pub trait Embedding: Send {
    /// One vector for each text, in order, all of the same width. A text is plain text, never markup, and a text
    /// longer than the model reads is cut. At most `meetings_wire::llm::MAX_EMBED_TEXTS` texts a call.
    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, Code>;
}

pub trait Writing: Send {
    /// Writes the answer to one user turn made of `parts`, at most `max_tokens` long, with the model's reasoning off.
    fn complete(&mut self, parts: &[Part], max_tokens: u32) -> Result<Completion, Code>;
}
