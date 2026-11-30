//! Echo cancellation: without headphones the microphone hears the meeting from the speakers, and the same words
//! would be transcribed twice, once as the person. The canceller takes what the meeting plays (the far end) and
//! removes it from the microphone (the near end).
//!
//! The engine is WebRTC's AEC3 through the `webrtc-audio-processing` crate, as the proof of concept `p2-echo` chose
//! (ERLE above 20 dB, correlation at or below 0.30 on a real recording, 2 to 4 % of a core). It is configured as the
//! crate's example does: the full echo canceller with the delay estimated by AEC3, and the high-pass filter. It adds
//! the noise suppression at the `Moderate` level, the crate's default (the crate documents that a higher level removes
//! more noise "at the expense of a higher speech distortion", and a transcriber reads distorted words worse). Only the
//! microphone goes through `process_capture_frame`: the meeting is the far end, which the engine only analyses, so the
//! meeting channel is never filtered (its program has cleaned it already). Automatic gain control stays off: it raises
//! the noise between words, and the transcriber needs no level help. With headphones the echo canceller would cut the
//! person's own words, so a second engine with the high-pass filter and the noise suppression alone cleans the
//! microphone then.

use crate::platform::Code;
use webrtc_audio_processing::Processor;
use webrtc_audio_processing_config::{Config, EchoCanceller as Echo, HighPassFilter, NoiseSuppression, NoiseSuppressionLevel};

/// Samples in 10 ms at 16 kHz: the only length the engine takes.
pub const FRAME: usize = 160;

/// Frames in a row that the engine may refuse before it counts as broken (one second).
pub const REFUSALS_MAX: u32 = 100;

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

/// WebRTC AEC3.
pub struct Aec3 {
    processor: Processor,
    /// High-pass filter and noise suppression only, for a microphone that hears no echo.
    voice: Processor,
    /// Frames refused in a row.
    pub(super) refusals: u32,
}

/// The noise suppression of the microphone: the crate's default level.
const NOISE: NoiseSuppression = NoiseSuppression { level: NoiseSuppressionLevel::Moderate, analyze_linear_aec_output: false };

impl Aec3 {
    pub fn new() -> Result<Self, Code> {
        let processor = Processor::new(crate::platform::SAMPLE_RATE).map_err(|_| "meetingEchoFailed")?;
        processor.set_config(Config {
            echo_canceller: Some(Echo::Full { stream_delay_ms: None }),
            high_pass_filter: Some(HighPassFilter::default()),
            noise_suppression: Some(NOISE),
            ..Default::default()
        });
        let voice = Processor::new(crate::platform::SAMPLE_RATE).map_err(|_| "meetingEchoFailed")?;
        voice.set_config(Config { echo_canceller: None, high_pass_filter: Some(HighPassFilter::default()), noise_suppression: Some(NOISE), ..Default::default() });
        Ok(Self { processor, voice, refusals: 0 })
    }
}

impl EchoCanceller for Aec3 {
    fn process(&mut self, far: &[f32], near: &mut [f32], cancel: bool) {
        // The engine panics on any other length.
        if far.len() != FRAME || near.len() != FRAME || self.failed() {
            return;
        }
        // The engine works on a copy, so a frame that it refuses stays as it came: a little echo is better than a hole.
        let mut cleaned = [0.0f32; FRAME];
        cleaned.copy_from_slice(near);
        let mut cleaned_voice = [0.0f32; FRAME];
        cleaned_voice.copy_from_slice(near);
        let done = self.processor.analyze_render_frame([far]).and_then(|()| self.processor.process_capture_frame([&mut cleaned[..]]));
        if done.is_err() {
            self.refusals = self.refusals.saturating_add(1);
            return;
        }
        self.refusals = 0;
        if cancel {
            near.copy_from_slice(&cleaned);
        } else if self.voice.process_capture_frame([&mut cleaned_voice[..]]).is_ok() {
            near.copy_from_slice(&cleaned_voice);
        }
    }

    fn reset(&mut self) {
        if let Ok(fresh) = Self::new() {
            *self = fresh;
        }
    }

    fn failed(&self) -> bool {
        self.refusals >= REFUSALS_MAX
    }
}

/// No cancelling. A device where the engine cannot start still records.
pub struct Passthrough;

impl EchoCanceller for Passthrough {
    fn process(&mut self, _far: &[f32], _near: &mut [f32], _cancel: bool) {}
}
