//! Understanding speech: turns a chunk of audio into text and tells the voices of the chunk apart. The adapter runs
//! the models wherever the system keeps them safe (on macOS a sandboxed program with no network, which gets the model
//! files as open descriptors). It answers in these domain terms. Nothing here names a helper, a pipe, or a framework.
//!
//! The audio is 16 kHz mono, at most 30 s per chunk, and lives in memory for the call only. A session keeps the models
//! loaded, so open one for a whole meeting.

use super::Code;
use std::fs::File;

pub use meetings_wire::{Heard, Language, Phrase, Voice};

/// Saved on new segments. Historical transcripts retain their own identifiers.
pub const TRANSCRIPTION_MODEL: &str = "cohere-transcribe-2.0-q8";

pub struct SpeechFiles {
    pub model: File,
    /// The model that says which language a person speaks.
    pub language: File,
}

/// The model files, already opened and checked by the caller. The adapter hands them on and never opens a file by name.
pub struct ModelFiles {
    /// The speech model.
    pub speech: SpeechFiles,
    /// Conv-TasNet is independent of the language model and only needed for the final pass.
    pub separator: Option<File>,
    /// The model that finds where each voice speaks.
    pub voice_segmentation: File,
    /// The model that measures how a voice sounds.
    pub voice_embedding: File,
    /// The model that tells speech from noise, so only speech reaches the speech model.
    pub voice_activity: File,
}

pub trait Transcriber: Send + Sync {
    /// Loads the models. It waits for them, so it takes seconds.
    fn open(&self, files: ModelFiles) -> Result<Box<dyn Listening>, Code>;
}

pub trait Listening: Send {
    /// Writes down one chunk. With `voices`, it also separates the speakers of the chunk. Times in the answer count
    /// from the start of the chunk. `source` is who the audio comes from, a channel or a track of one voice: each keeps a
    /// language of its own.
    fn hear(&mut self, samples: &[f32], language: Language, source: u32, voices: bool) -> Result<Heard, Code>;
    /// A quick, provisional reading of the audio of a phrase that is still being said: the words so far, or an empty
    /// text. It never separates voices, never moves the language of its source, and what it returns is not kept.
    fn hear_now(&mut self, samples: &[f32], language: Language, source: u32) -> Result<String, Code>;
    /// Measures the voice of the person who spoke to the microphone alone: how it sounds, as the average over the speech
    /// of `samples`, and how much speech there was (`Voice::speech_ms`). The caller drops the audio at once.
    fn enroll(&mut self, samples: &[f32]) -> Result<Voice, Code>;
    /// Two tracks on the original clock. Their order may change between calls.
    fn separate(&mut self, _: &[f32]) -> Result<[Vec<f32>; 2], Code> {
        Err(super::UNSUPPORTED)
    }
    /// The unit vector of this entire clip (300 ms to 30 s), with no silence removed.
    fn embedding(&mut self, _: &[f32]) -> Result<Vec<f32>, Code> {
        Err(super::UNSUPPORTED)
    }
}
