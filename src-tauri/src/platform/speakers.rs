//! Who speaks when in the meeting channel. The adapter hears the channel as one continuous stream for a whole meeting,
//! keeps it where the system keeps it safe (a sandboxed program with no network, which gets the model files as
//! open descriptors), and diarizes all of it on demand. It answers in these domain terms. Nothing here names a helper,
//! a pipe, or a framework.
//!
//! The audio is 16 kHz mono. Times count from the start of the stream.

use super::Code;
use std::fs::File;

/// The library that tells the speakers apart. Each system has one (`SPEAKER_ENGINE`), and each takes files of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeakerEngine {
    FluidAudio,
    Speakrs,
}

/// The files of the speaker models, already opened and checked by the caller, in the order the adapter documents
/// (`meetings_wire::speakers`: `MODEL_FILES`, `SPEAKRS_FILES`). The adapter hands them on and never opens a file by name.
pub struct SpeakerModels {
    pub files: Vec<File>,
}

/// One stretch of one speaker. Speakers are numbered from 0 by each diarization on its own: the same number in two
/// diarizations need not be the same person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    pub start_ms: u64,
    pub end_ms: u64,
    pub speaker: u32,
}

/// The speaker that a stretch sounds most like in the last diarization, and how much: cosine similarity between the
/// stretch and the speaker's centroid, both raw WeSpeaker embeddings (the space `THRESHOLD` of the voices belongs to). An
/// adapter with no measure says 1.0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Match {
    pub speaker: u32,
    pub score: f32,
}

pub trait Speakers: Send + Sync {
    /// Loads the models. It waits for them, so it takes seconds.
    fn open(&self, models: SpeakerModels) -> Result<Box<dyn Diarizing>, Code>;
}

pub trait Diarizing: Send {
    /// The next audio of the stream.
    fn listen(&mut self, samples: &[f32]) -> Result<(), Code>;
    /// Who spoke when in everything heard so far. It takes about a second for each minute of the stream.
    fn diarize(&mut self) -> Result<Vec<Turn>, Code>;
    /// The nearest speaker of each stretch `(start_ms, end_ms)`, among those of the last `diarize`, with the score; none
    /// when there is no diarization yet or the stretch is too short to measure. It never decides that nobody matches.
    fn who(&mut self, spans: &[(u64, u64)]) -> Result<Vec<Option<Match>>, Code>;
}
