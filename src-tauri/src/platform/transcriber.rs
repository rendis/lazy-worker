//! Understanding speech: turns a chunk of audio into text and tells the voices of the chunk apart. The adapter runs
//! the models wherever the system keeps them safe (on macOS a sandboxed program with no network, which gets the model
//! files as open descriptors). It answers in these domain terms. Nothing here names a helper, a pipe, or a framework.
//!
//! The audio is 16 kHz mono, at most 30 s per chunk, and lives in memory for the call only. A session keeps the models
//! loaded, so open one for a whole meeting.

use super::Code;
use std::fs::File;

pub use meetings_wire::{Heard, Language, Phrase, Tuning, Voice};

pub enum SpeechFiles {
    Whisper(File),
    CohereNano {
        weights: File,
        tokenizer: File,
        alignment: File,
        /// Whisper identifies the allowed languages and reads any the Cohere model does not cover.
        whisper: Option<File>,
    },
}

/// The model files, already opened and checked by the caller. The adapter hands them on and never opens a file by name.
pub struct ModelFiles {
    /// The speech model.
    pub speech: SpeechFiles,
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
    /// from the start of the chunk. `prompt` is the words of the person that help the model spell what it hears (empty
    /// for none); the speech model takes it as its initial prompt.
    fn hear(&mut self, samples: &[f32], language: Language, voices: bool, prompt: &str) -> Result<Heard, Code>;
    /// A quick, provisional reading of the audio of a phrase that is still being said: the words so far, or an empty
    /// text. It never separates voices, never moves the language of the meeting, and what it returns is not kept.
    fn hear_now(&mut self, samples: &[f32], language: Language, prompt: &str) -> Result<String, Code>;
    /// How the speech model decodes the chunks that follow. The default is what meetings use; only the dev-only speech
    /// benchmark (`npm run test:speech`) sets another. An adapter that cannot tune ignores it.
    fn tune(&mut self, _: Tuning) {}
    /// Measures the voice of the person who spoke to the microphone alone: how it sounds, as the average over the speech
    /// of `samples`, and how much speech there was (`Voice::speech_ms`). The caller drops the audio at once.
    fn enroll(&mut self, samples: &[f32]) -> Result<Voice, Code>;
}
