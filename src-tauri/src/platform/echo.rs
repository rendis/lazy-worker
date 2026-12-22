//! Echo cancellation: without headphones the microphone hears the meeting from the speakers, and the same words
//! would be transcribed twice, once as the person. The canceller takes what the meeting plays (the far end) and
//! removes it from the microphone (the near end).

/// Samples in 10 ms at 16 kHz: the only length the engine takes.
pub const FRAME: usize = 160;

pub trait EchoCanceller: Send {
    /// Takes 10 ms of the meeting (`far`) and 10 ms of the microphone at the same moments (`near`). The engine hears
    /// both on every call, so its model of the room stays current; `near` is cleaned only when `cancel` is set (with
    /// headphones the microphone hears no echo, and the canceller would cut the person's own words).
    fn process(&mut self, far: &[f32], near: &mut [f32], cancel: bool);

    /// Starts the model of the room again, after audio went missing: the delay it learned no longer holds.
    fn reset(&mut self) {}

    /// The engine refused frames for too long. Nothing is cancelled any more and the person should know.
    fn failed(&self) -> bool {
        false
    }
}

/// No cancelling. A device where the engine cannot start still records.
pub struct Passthrough;

impl EchoCanceller for Passthrough {
    fn process(&mut self, _far: &[f32], _near: &mut [f32], _cancel: bool) {}
}
