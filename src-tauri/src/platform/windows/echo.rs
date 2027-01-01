//! The echo canceller of Windows: the same AEC3 as on the other systems, set up the same way (`unix::echo` says why).
//!
//! The crate of macOS and Linux builds the C++ of WebRTC with meson, which does not go with the compiler of Windows.
//! `sonora` is a port of the same code to Rust, so it needs no other tool. The tests of the pipeline measure both.

use crate::platform::{echo::{EchoCanceller, FRAME}, SAMPLE_RATE};
use sonora::{
    config::{Config, EchoCanceller as Echo, HighPassFilter, NoiseSuppression, NoiseSuppressionLevel},
    AudioProcessing, StreamConfig,
};

/// Frames in a row that the engine may refuse before it counts as broken (one second).
const REFUSALS_MAX: u32 = 100;

pub struct Aec3 {
    processor: AudioProcessing,
    /// High-pass filter and noise suppression only, for a microphone that hears no echo.
    voice: AudioProcessing,
    /// Frames refused in a row.
    refusals: u32,
}

fn engine(echo: Option<Echo>) -> AudioProcessing {
    let format = StreamConfig::new(SAMPLE_RATE, 1);
    let config = Config {
        echo_canceller: echo,
        high_pass_filter: Some(HighPassFilter::default()),
        noise_suppression: Some(NoiseSuppression { level: NoiseSuppressionLevel::Moderate, analyze_linear_aec_output_when_available: false }),
        ..Default::default()
    };
    AudioProcessing::builder().config(config).capture_config(format).render_config(format).build()
}

impl Aec3 {
    pub fn new() -> Self {
        Self { processor: engine(Some(Echo::default())), voice: engine(None), refusals: 0 }
    }
}

impl EchoCanceller for Aec3 {
    fn process(&mut self, far: &[f32], near: &mut [f32], cancel: bool) {
        if far.len() != FRAME || near.len() != FRAME || self.failed() {
            return;
        }
        // The engine writes to a copy, so a frame that it refuses stays as it came: a little echo is better than a hole.
        let (mut played, mut cleaned, mut cleaned_voice) = ([0.0f32; FRAME], [0.0f32; FRAME], [0.0f32; FRAME]);
        let done = self
            .processor
            .process_render_f32(&[far], &mut [&mut played])
            .and_then(|()| self.processor.process_capture_f32(&[&*near], &mut [&mut cleaned]));
        if done.is_err() {
            self.refusals = self.refusals.saturating_add(1);
            return;
        }
        self.refusals = 0;
        if cancel {
            near.copy_from_slice(&cleaned);
        } else if self.voice.process_capture_f32(&[&*near], &mut [&mut cleaned_voice]).is_ok() {
            near.copy_from_slice(&cleaned_voice);
        }
    }

    fn reset(&mut self) {
        *self = Self::new();
    }

    fn failed(&self) -> bool {
        self.refusals >= REFUSALS_MAX
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_length_stays_as_it_came_and_a_run_of_refusals_makes_it_fail() {
        let mut engine = Aec3::new();
        let mut near = vec![0.1f32; 100];
        engine.process(&[0.0; 160], &mut near, true);
        assert_eq!(near, vec![0.1f32; 100]);
        engine.refusals = REFUSALS_MAX;
        assert!(engine.failed());
        engine.reset();
        assert!(!engine.failed(), "a new engine starts clean");
    }
}
