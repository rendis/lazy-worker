//! Capture: from the audio the platform gives to the stream that the transcriber reads (stage S3).
//!
//! - `pipeline`: puts the two channels on one clock, fills a hole, cancels the echo (`platform::echo`), and cuts frames.
//!
//! # The stream for the transcriber
//!
//! The recorder (`meetings::recorder`) gives one `Signal` at a time to the `Sink` that the caller passed to
//! `Recorder::start`, in order, from one thread. The audio is 16 kHz mono `f32` in `-1.0..=1.0`, in memory only.
//! - `Speaker::You` is the microphone with the echo of the meeting removed ("Tú"). `Speaker::Others` is the meeting
//!   as the device played it ("Otros").
//! - The meeting clock counts milliseconds from the first sample of the recording. It goes on through a pause.
//! - A `Frame` holds 10 to 100 ms of one speaker and starts at `start_ms`. The frames of one speaker are contiguous:
//!   one starts where the one before it ended, so the transcriber needs no clock of its own. A short hole in the audio
//!   is filled with silence; a `Gap` before its frames says that audio is missing there (a headset joined, the
//!   capture was set up again).
//! - `Paused` and `Resumed` bracket a pause. No audio goes out during it, and the next `Frame` of each speaker starts
//!   at the clock after it.
//! - `Ended` is the last signal.
//! - The queue is bounded (`QUEUE`). A reader that falls behind loses audio, never memory: the recorder drops the
//!   signal it cannot queue.

pub mod losses;
pub mod pipeline;

pub use pipeline::Pipeline;

use std::sync::mpsc::SyncSender;

/// Signals that wait for the reader before the recorder starts to drop audio (about 50 s of speech).
pub const QUEUE: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Speaker {
    /// The person at this device: the microphone, cleaned of the meeting.
    You,
    /// Everyone else: the meeting.
    Others,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub speaker: Speaker,
    pub start_ms: u64,
    /// 16 kHz mono samples.
    pub samples: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Signal {
    Audio(Frame),
    /// Audio is missing for `ms` from `start_ms`. Silence takes its place in the frames.
    Gap { speaker: Speaker, start_ms: u64, ms: u64 },
    Paused { at_ms: u64 },
    Resumed { at_ms: u64 },
    /// After `Paused`: another call is recorded meanwhile, which may take long. Audio may still come after it.
    Held,
    Ended { at_ms: u64 },
}

pub type Sink = SyncSender<Signal>;
