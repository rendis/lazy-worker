//! Echo cancellation: without headphones the microphone hears the meeting from the speakers, and the same words
//! would be transcribed twice, once as the person. The canceller takes what the meeting plays (the far end) and
//! removes it from the microphone (the near end).
//!
//! The engine is WebRTC's AEC3 through the `webrtc-audio-processing` crate, as the proof of concept `p2-echo` chose
//! (ERLE above 20 dB, correlation at or below 0.30 on a real recording, 2 to 4 % of a core). It is configured as the
//! crate's example does: the full echo canceller with the delay estimated by AEC3, and the high-pass filter. Noise
//! suppression and gain control stay off, because the transcriber wants the voice as it is.

use crate::platform::Code;
use webrtc_audio_processing::Processor;
use webrtc_audio_processing_config::{Config, EchoCanceller as Echo, HighPassFilter};

/// Samples in 10 ms at 16 kHz: the only length the engine takes.
pub const FRAME: usize = 160;

pub trait EchoCanceller: Send {
    /// Takes 10 ms of the meeting (`far`) and 10 ms of the microphone at the same moments (`near`), and cleans `near`.
    fn process(&mut self, far: &[f32], near: &mut [f32]);
}

/// WebRTC AEC3.
pub struct Aec3(Processor);

impl Aec3 {
    pub fn new() -> Result<Self, Code> {
        let processor = Processor::new(crate::platform::SAMPLE_RATE).map_err(|_| "meetingEchoFailed")?;
        processor.set_config(Config {
            echo_canceller: Some(Echo::Full { stream_delay_ms: None }),
            high_pass_filter: Some(HighPassFilter::default()),
            ..Default::default()
        });
        Ok(Self(processor))
    }
}

impl EchoCanceller for Aec3 {
    fn process(&mut self, far: &[f32], near: &mut [f32]) {
        debug_assert!(far.len() == FRAME && near.len() == FRAME);
        // A frame that the engine refuses stays as it came: a little echo is better than a hole.
        if self.0.analyze_render_frame([far]).is_ok() {
            let _ = self.0.process_capture_frame([&mut *near]);
        }
    }
}

/// No cancelling. Headphones need none, and a device where the engine cannot start still records.
pub struct Passthrough;

impl EchoCanceller for Passthrough {
    fn process(&mut self, _far: &[f32], _near: &mut [f32]) {}
}
