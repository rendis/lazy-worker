//! From the two raw channels to the stream that the transcriber reads.
//!
//! The helper gives the microphone and the meeting as chunks of 16 kHz samples, each with the host time of its first
//! sample, on one clock. This pipeline puts both on one timeline (the meeting clock, in milliseconds from the first
//! sample), fills a short hole with silence, removes the echo of the meeting from the microphone, and gives back
//! frames that say where they are on the clock.
//!
//! Rules that the transcriber (and every test here) can rely on:
//! - A speaker's frames are contiguous: each starts where the one before it ended. A hole in the audio is filled
//!   with silence, announced by a `Gap` before its frames. Only a pause jumps the clock (`Paused`, `Resumed`).
//! - "You" is the microphone, cleaned of the meeting. "Others" is the meeting as it came.
//! - Nothing here reads or writes a file. The samples live in the queues until the next stage takes them.

use super::{
    echo::{EchoCanceller, FRAME},
    Frame, Signal, Speaker,
};
use crate::platform::{Channel, Route, SAMPLE_RATE};
use std::collections::VecDeque;

const RATE: u64 = SAMPLE_RATE as u64;
/// A chunk that starts this close to where the last one ended is the next one. The two clocks of a headset differ a
/// little, and the callbacks have jitter.
const TOLERANCE: u64 = RATE * 40 / 1000;
/// A hole shorter than this is filled with silence and not announced. A longer one is a `Gap`.
const GAP_MIN: u64 = RATE / 5;
/// After a hole of this length (1 s) the echo canceller starts again: the delay that it learned may not hold.
const RESET_MIN: u64 = RATE;
/// A hole longer than this is not filled: the lane starts again (a long pause of the helper, not a short loss).
const FILL_MAX: u64 = RATE * 5;
/// When one channel has this much more audio than the other, the other is late: it gets silence to catch up.
const SKEW_MAX: usize = (RATE * 300 / 1000) as usize;
/// What stays unfilled when it catches up, for a chunk that is only late.
const SKEW_KEEP: usize = (RATE * 100 / 1000) as usize;
/// Samples of one speaker that go out together (100 ms).
const BATCH: usize = (RATE / 10) as usize;

fn ms(index: u64) -> u64 {
    index * 1000 / RATE
}

#[derive(Default)]
struct Lane {
    /// Audio from the clock on: `buffer[0]` is the sample at the pipeline clock.
    buffer: VecDeque<f32>,
    /// The index after the last sample put in (real or silence). `None` before the first chunk.
    end: Option<u64>,
    /// Real audio came since the lane (re)started. A lane that never heard anything is late for no reason to report.
    heard: bool,
    /// The index after the last real sample. Silence that the pipeline added does not move it.
    real_end: u64,
    /// Cleaned samples that wait for the rest of their batch, and where the batch starts.
    out: Vec<f32>,
    out_start: u64,
}

pub struct Pipeline {
    canceller: Box<dyn EchoCanceller>,
    /// Remove the echo. Off with headphones, which let the microphone hear nothing of the meeting.
    cancelling: bool,
    origin_ns: Option<u64>,
    /// The index of the next sample to process.
    clock: Option<u64>,
    /// 0 is "You" (the microphone), 1 is "Others" (the meeting).
    lanes: [Lane; 2],
    /// The latest index received on either channel.
    heard_to: u64,
    /// A hole in the audio came in: the canceller starts again before the next frame.
    echo_reset: bool,
}

impl Pipeline {
    pub fn new(canceller: Box<dyn EchoCanceller>) -> Self {
        Self { canceller, cancelling: true, origin_ns: None, clock: None, lanes: [Lane::default(), Lane::default()], heard_to: 0, echo_reset: false }
    }

    /// The canceller refused frames for too long, so the microphone goes out as it came.
    pub fn echo_failed(&self) -> bool {
        self.canceller.failed()
    }

    /// The route changed: with headphones there is no echo to remove, and the canceller would cut the person's own
    /// words while the meeting speaks, so it stays out.
    pub fn set_route(&mut self, route: Route) {
        self.cancelling = !route.headphones;
    }

    /// Where the latest audio is on the meeting clock.
    pub fn heard_ms(&self) -> u64 {
        ms(self.heard_to)
    }

    /// Where a host time falls on the meeting clock, in milliseconds.
    pub fn clock_ms(&self, at_ns: u64) -> u64 {
        let origin = self.origin_ns.unwrap_or(at_ns);
        at_ns.saturating_sub(origin) / 1_000_000
    }

    /// Takes a chunk of one channel and gives back what is ready.
    pub fn push(&mut self, channel: Channel, at_ns: u64, samples: &[f32]) -> Vec<Signal> {
        let mut signals = Vec::new();
        let origin = *self.origin_ns.get_or_insert(at_ns);
        let relative = i128::from(at_ns) - i128::from(origin);
        let index = relative * i128::from(RATE) / 1_000_000_000;
        // A chunk that is a little before the first one loses the part before the clock starts.
        let (start, samples) = if index < 0 {
            let skip = usize::try_from(-index).unwrap_or(usize::MAX).min(samples.len());
            (0, &samples[skip..])
        } else {
            (index as u64, samples)
        };
        let which = match channel {
            Channel::Microphone => 0,
            Channel::Meeting => 1,
        };
        self.place(which, start, samples, &mut signals);
        self.heard_to = self.heard_to.max(start + samples.len() as u64);
        self.process(&mut signals);
        signals
    }

    /// Ends the stream: what is left goes out, a late channel padded with silence.
    pub fn finish(&mut self) -> Vec<Signal> {
        let mut signals = Vec::new();
        // A channel that ends before the other left silence at the end: that is a hole too.
        let target = self.lanes.iter().filter_map(|lane| lane.end).max().unwrap_or(0);
        for (which, lane) in self.lanes.iter().enumerate() {
            if lane.heard && target > lane.real_end + GAP_MIN {
                signals.push(Signal::Gap { speaker: speaker(which), start_ms: ms(lane.real_end), ms: ms(target - lane.real_end) });
            }
        }
        let longest = self.lanes.iter().map(|lane| lane.buffer.len()).max().unwrap_or(0);
        for lane in &mut self.lanes {
            let missing = longest - lane.buffer.len();
            lane.buffer.extend(std::iter::repeat(0.0).take(missing));
        }
        self.process(&mut signals);
        self.flush(&mut signals);
        signals
    }

    /// A pause: what is whole goes out, and both channels start again at the next chunk. The clock keeps its origin,
    /// so the meeting clock goes on through the pause.
    pub fn restart(&mut self) -> Vec<Signal> {
        let signals = self.finish();
        self.clock = None;
        self.lanes = [Lane::default(), Lane::default()];
        signals
    }

    fn place(&mut self, which: usize, start: u64, samples: &[f32], signals: &mut Vec<Signal>) {
        let clock = *self.clock.get_or_insert(start);
        let lane = &mut self.lanes[which];
        let speaker = speaker(which);
        let mut start = start;
        let mut samples = samples;
        if let Some(end) = lane.end {
            // The hole is counted from the last real sample, so silence that a late channel got is part of it.
            if lane.heard && start > lane.real_end + GAP_MIN {
                signals.push(Signal::Gap { speaker, start_ms: ms(lane.real_end), ms: ms(start - lane.real_end) });
                // A short hole leaves the learned delay as it was. A long one means a route changed.
                self.echo_reset |= start - lane.real_end >= RESET_MIN;
            }
            if start > end + TOLERANCE {
                let missing = start - end;
                if missing <= FILL_MAX {
                    lane.buffer.extend(std::iter::repeat(0.0).take(missing as usize));
                    lane.end = Some(start);
                } else {
                    // Too long to fill: this lane starts again at the new chunk.
                    Self::flush_lane(lane, speaker, signals);
                    lane.buffer.clear();
                    lane.out_start = start;
                    lane.end = None;
                    lane.heard = false;
                }
            } else if start + TOLERANCE < end {
                // The chunk overlaps what is there: only its new part counts.
                let skip = ((end - start) as usize).min(samples.len());
                samples = &samples[skip..];
                start = end;
            }
        }
        if lane.end.is_none() {
            // The first chunk of the lane. Whatever came before it on the other lane is silence here, not a hole.
            if start < clock {
                let skip = ((clock - start) as usize).min(samples.len());
                samples = &samples[skip..];
                start = clock;
            }
            lane.buffer.extend(std::iter::repeat(0.0).take((start - clock) as usize));
            lane.end = Some(start);
        }
        lane.buffer.extend(samples.iter().copied());
        lane.end = lane.end.map(|end| end + samples.len() as u64);
        if !samples.is_empty() {
            lane.heard = true;
            lane.real_end = start + samples.len() as u64;
        }
    }

    /// Cleans every whole 10 ms and sends them on, letting a late channel catch up with silence first.
    fn process(&mut self, signals: &mut Vec<Signal>) {
        loop {
            let (you, others) = (self.lanes[0].buffer.len(), self.lanes[1].buffer.len());
            if you > others + SKEW_MAX {
                self.catch_up(1, you - SKEW_KEEP);
            } else if others > you + SKEW_MAX {
                self.catch_up(0, others - SKEW_KEEP);
            }
            if self.lanes.iter().any(|lane| lane.buffer.len() < FRAME) {
                break;
            }
            let Some(clock) = self.clock else { break };
            let far: Vec<f32> = self.lanes[1].buffer.drain(..FRAME).collect();
            let mut near: Vec<f32> = self.lanes[0].buffer.drain(..FRAME).collect();
            // Audio went missing since the last frame: what the canceller learned of the room no longer holds.
            if std::mem::take(&mut self.echo_reset) {
                self.canceller.reset();
            }
            self.canceller.process(&far, &mut near, self.cancelling);
            self.clock = Some(clock + FRAME as u64);
            for (which, frame) in [(0, near), (1, far)] {
                let lane = &mut self.lanes[which];
                if lane.out.is_empty() {
                    lane.out_start = clock;
                }
                lane.out.extend_from_slice(&frame);
                if lane.out.len() >= BATCH {
                    Self::flush_lane(lane, speaker(which), signals);
                }
            }
        }
    }

    /// A channel that is late gets silence up to `target` samples.
    fn catch_up(&mut self, which: usize, target: usize) {
        let lane = &mut self.lanes[which];
        let missing = target.saturating_sub(lane.buffer.len());
        lane.buffer.extend(std::iter::repeat(0.0).take(missing));
        lane.end = Some(lane.end.unwrap_or(self.clock.unwrap_or(0)) + missing as u64);
    }

    fn flush(&mut self, signals: &mut Vec<Signal>) {
        for which in 0..2 {
            Self::flush_lane(&mut self.lanes[which], speaker(which), signals);
        }
    }

    fn flush_lane(lane: &mut Lane, speaker: Speaker, signals: &mut Vec<Signal>) {
        if lane.out.is_empty() {
            return;
        }
        let samples = std::mem::take(&mut lane.out);
        let next = lane.out_start + samples.len() as u64;
        signals.push(Signal::Audio(Frame { speaker, start_ms: ms(lane.out_start), samples }));
        lane.out_start = next;
    }
}

fn speaker(which: usize) -> Speaker {
    if which == 0 { Speaker::You } else { Speaker::Others }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings::capture::echo::{Aec3, Passthrough};

    const NS: u64 = 1_000_000_000;

    /// The frames of one speaker as one run of samples, with the clock of its first sample.
    fn collect(signals: &[Signal], who: Speaker) -> (u64, Vec<f32>) {
        let mut start = None;
        let mut samples = Vec::new();
        for signal in signals {
            if let Signal::Audio(frame) = signal {
                if frame.speaker == who {
                    let first = *start.get_or_insert(frame.start_ms);
                    // Contiguous: every frame starts where the audio before it ended.
                    assert_eq!(frame.start_ms, first + ms(samples.len() as u64), "frames of {who:?} are contiguous");
                    samples.extend_from_slice(&frame.samples);
                }
            }
        }
        (start.unwrap_or(0), samples)
    }

    /// Noise that sounds like speech to an echo canceller: broadband with a slow envelope. Deterministic.
    fn voice(seconds: usize, seed: u32) -> Vec<f32> {
        let mut state = seed;
        (0..seconds * RATE as usize)
            .map(|i| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (state >> 8) as f32 / 8_388_608.0 - 1.0;
                let envelope = 0.5 + 0.5 * (i as f32 / RATE as f32 * 3.0).sin().abs();
                noise * envelope * 0.3
            })
            .collect()
    }

    fn energy(samples: &[f32]) -> f32 {
        samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len().max(1) as f32
    }

    /// Feeds pieces of each channel in 20 ms chunks, in the order of their host times, as the helper would.
    /// A piece is `(channel, start_ms, samples)`.
    fn feed(pipeline: &mut Pipeline, pieces: &[(Channel, u64, &[f32])]) -> Vec<Signal> {
        let step = (RATE / 50) as usize;
        let mut chunks = Vec::new();
        for (channel, start_ms, samples) in pieces {
            for (n, part) in samples.chunks(step).enumerate() {
                chunks.push((start_ms * 1_000_000 + (n * step) as u64 * NS / RATE, *channel, part));
            }
        }
        chunks.sort_by_key(|(at, ..)| *at);
        let mut signals = Vec::new();
        for (at, channel, part) in chunks {
            signals.extend(pipeline.push(channel, at, part));
        }
        signals.extend(pipeline.finish());
        signals
    }

    #[test]
    fn both_channels_land_on_one_clock_even_when_one_starts_later() {
        let mut pipeline = Pipeline::new(Box::new(Passthrough));
        let microphone: Vec<f32> = (0..RATE * 3).map(|i| if i < RATE { 0.1 } else { 0.2 }).collect();
        let meeting = vec![0.5; (RATE * 2) as usize];
        // The meeting channel starts 1.2 s after the microphone, as a tap built after the microphone does.
        let signals = feed(&mut pipeline, &[(Channel::Microphone, 0, &microphone), (Channel::Meeting, 1200, &meeting)]);
        let (you_start, you) = collect(&signals, Speaker::You);
        let (others_start, others) = collect(&signals, Speaker::Others);
        assert_eq!(you_start, 0);
        assert_eq!(others_start, 0, "the lane is padded to the clock: the first sample of the meeting is silence");
        // The first real meeting sample sits at 1.2 s on the clock.
        let first = others.iter().position(|sample| *sample > 0.0).unwrap();
        assert!((ms(first as u64) as i64 - 1200).abs() <= 20, "meeting audio starts at {} ms", ms(first as u64));
        assert!(you.len() >= (RATE * 3) as usize - FRAME);
        assert!((you[100] - 0.1).abs() < 1e-6 && (you[(RATE * 2) as usize] - 0.2).abs() < 1e-6, "no cancelling: the microphone is as it came");
    }

    #[test]
    fn the_meeting_is_removed_from_the_microphone_when_the_speakers_play_it() {
        let meeting = voice(8, 7);
        // The microphone hears the meeting 125 ms late and at half level, as the proof of concept measured.
        let delay = (RATE / 8) as usize;
        let microphone: Vec<f32> = (0..meeting.len()).map(|i| if i >= delay { meeting[i - delay] * 0.5 } else { 0.0 }).collect();
        let mut pipeline = Pipeline::new(Box::new(Aec3::new().unwrap()));
        let signals = feed(&mut pipeline, &[(Channel::Microphone, 0, &microphone), (Channel::Meeting, 0, &meeting)]);
        let (_, you) = collect(&signals, Speaker::You);
        let (_, others) = collect(&signals, Speaker::Others);
        // After the canceller adapts, the echo drops by at least 15 dB (the proof of concept saw 20 dB or more).
        let from = (RATE * 4) as usize;
        let before = energy(&microphone[from..you.len()]);
        let after = energy(&you[from..]);
        let reduction = 10.0 * (before / after.max(1e-12)).log10();
        assert!(reduction > 15.0, "echo reduced by {reduction:.1} dB");
        assert_eq!(others.len(), you.len());
        assert!((energy(&others[from..]) - energy(&meeting[from..others.len()])).abs() < 1e-6, "the meeting channel is not touched");
    }

    #[test]
    fn with_headphones_the_microphone_keeps_the_voice_and_is_not_cut_by_the_echo_canceller() {
        let meeting = voice(2, 3);
        let microphone = voice(2, 99);
        let mut pipeline = Pipeline::new(Box::new(Aec3::new().unwrap()));
        pipeline.set_route(Route { headphones: true, lid_closed: false, built_in_microphone: false });
        let signals = feed(&mut pipeline, &[(Channel::Microphone, 0, &microphone), (Channel::Meeting, 0, &meeting)]);
        let (_, you) = collect(&signals, Speaker::You);
        // Only the high-pass filter and the noise suppression touch it. The test tone is stationary, so the noise
        // suppression takes part of it: what counts is that the echo canceller leaves more of it than it does with
        // speakers, where the microphone holds the same sound as the meeting and the canceller removes it.
        let energy = |samples: &[f32]| samples.iter().map(|sample| sample * sample).sum::<f32>();
        let mut speakers = Pipeline::new(Box::new(Aec3::new().unwrap()));
        speakers.set_route(Route { headphones: false, lid_closed: false, built_in_microphone: false });
        let (_, cancelled) = collect(&feed(&mut speakers, &[(Channel::Microphone, 0, &microphone), (Channel::Meeting, 0, &meeting)]), Speaker::You);
        let end = microphone.len() - FRAME;
        assert!(energy(&you[..end]) > 0.0 && energy(&you[..end]) > energy(&cancelled[..end]) , "headphones {} speakers {}", energy(&you[..end]), energy(&cancelled[..end]));
    }

    #[test]
    fn a_hole_in_the_meeting_audio_is_announced_and_filled_so_the_clock_holds() {
        let mut pipeline = Pipeline::new(Box::new(Passthrough));
        let microphone = vec![0.3f32; (RATE * 4) as usize];
        // The meeting has 1 s, loses 1.5 s (a headset joined), and comes back until the end.
        let before = vec![0.3f32; RATE as usize];
        let after = vec![0.3f32; (RATE * 3 / 2) as usize];
        let signals = feed(&mut pipeline, &[(Channel::Microphone, 0, &microphone), (Channel::Meeting, 0, &before), (Channel::Meeting, 2500, &after)]);
        let gaps: Vec<_> = signals.iter().filter_map(|signal| if let Signal::Gap { speaker, start_ms, ms } = signal { Some((*speaker, *start_ms, *ms)) } else { None }).collect();
        assert_eq!(gaps.len(), 1, "{gaps:?}");
        assert_eq!(gaps[0].0, Speaker::Others);
        assert!((gaps[0].1 as i64 - 1000).abs() <= 20 && (gaps[0].2 as i64 - 1500).abs() <= 20, "{gaps:?}");
        let (_, others) = collect(&signals, Speaker::Others);
        // The silence is in its place, and the audio after the hole starts at 2.5 s.
        assert_eq!(others[(RATE * 2) as usize - 100], 0.0);
        assert_eq!(others[(RATE * 5 / 2) as usize + 200], 0.3);
        let (_, you) = collect(&signals, Speaker::You);
        assert!(you.iter().take(you.len() - FRAME).all(|sample| *sample == 0.3), "the microphone did not lose a sample");
    }

    #[test]
    fn a_jitter_of_the_callbacks_is_not_a_hole() {
        let mut pipeline = Pipeline::new(Box::new(Passthrough));
        let chunk = vec![0.1f32; 320];
        let mut signals = Vec::new();
        for i in 0..200u64 {
            // Each chunk is 20 ms, with a host time that is up to 10 ms off.
            let jitter = if i % 2 == 0 { 8_000_000 } else { 0 };
            signals.extend(pipeline.push(Channel::Microphone, i * 20_000_000 + jitter, &chunk));
            signals.extend(pipeline.push(Channel::Meeting, i * 20_000_000, &chunk));
        }
        signals.extend(pipeline.finish());
        assert!(!signals.iter().any(|signal| matches!(signal, Signal::Gap { .. })));
        let (_, you) = collect(&signals, Speaker::You);
        assert_eq!(you.len(), 200 * 320, "no sample was added or lost");
    }

    #[test]
    fn a_restart_after_a_pause_jumps_the_clock_instead_of_filling_the_pause() {
        let mut pipeline = Pipeline::new(Box::new(Passthrough));
        let second = vec![0.2f32; RATE as usize];
        let mut signals = Vec::new();
        signals.extend(pipeline.push(Channel::Microphone, 0, &second));
        signals.extend(pipeline.push(Channel::Meeting, 0, &second));
        signals.extend(pipeline.restart());
        // Ten minutes later.
        signals.extend(pipeline.push(Channel::Microphone, 600 * NS, &second));
        signals.extend(pipeline.push(Channel::Meeting, 600 * NS, &second));
        signals.extend(pipeline.finish());
        let frames: Vec<&Frame> = signals.iter().filter_map(|signal| if let Signal::Audio(frame) = signal { Some(frame) } else { None }).collect();
        let total: usize = frames.iter().filter(|frame| frame.speaker == Speaker::You).map(|frame| frame.samples.len()).sum();
        assert!(total <= 2 * RATE as usize, "the pause was not filled: {total} samples");
        let last = frames.iter().filter(|frame| frame.speaker == Speaker::You).last().unwrap();
        assert!(last.start_ms >= 599_000, "the clock went on through the pause: {}", last.start_ms);
    }

    /// A canceller that counts what the pipeline asks of it.
    #[derive(Default)]
    struct Spy {
        calls: std::sync::Arc<std::sync::Mutex<(usize, usize, usize)>>,
    }

    impl EchoCanceller for Spy {
        fn process(&mut self, _far: &[f32], _near: &mut [f32], cancel: bool) {
            let mut calls = self.calls.lock().unwrap();
            calls.0 += 1;
            calls.1 += usize::from(cancel);
        }
        fn reset(&mut self) {
            self.calls.lock().unwrap().2 += 1;
        }
    }

    #[test]
    fn with_headphones_the_canceller_still_hears_the_meeting_but_does_not_clean_the_microphone() {
        let spy = Spy::default();
        let calls = spy.calls.clone();
        let mut pipeline = Pipeline::new(Box::new(spy));
        pipeline.set_route(Route { headphones: true, ..Route::default() });
        let second = vec![0.2f32; RATE as usize];
        feed(&mut pipeline, &[(Channel::Microphone, 0, &second), (Channel::Meeting, 0, &second)]);
        let (all, cleaning, _) = *calls.lock().unwrap();
        assert!(all >= 90, "every frame went through the canceller: {all}");
        assert_eq!(cleaning, 0);
    }

    #[test]
    fn a_hole_of_a_second_starts_the_canceller_again_and_a_short_one_does_not() {
        let spy = Spy::default();
        let calls = spy.calls.clone();
        let mut pipeline = Pipeline::new(Box::new(spy));
        let half = vec![0.1f32; (RATE / 2) as usize];
        // A hole of 400 ms, then one of 2 s, on the meeting lane.
        feed(&mut pipeline, &[(Channel::Microphone, 0, &vec![0.1; (RATE * 4) as usize]), (Channel::Meeting, 0, &half), (Channel::Meeting, 900, &half), (Channel::Meeting, 3400, &half)]);
        assert_eq!(calls.lock().unwrap().2, 1, "only the long hole resets it");
    }

    #[test]
    fn a_canceller_that_refuses_frames_leaves_them_as_they_came() {
        struct Broken;
        impl EchoCanceller for Broken {
            fn process(&mut self, _far: &[f32], _near: &mut [f32], _cancel: bool) {}
            fn failed(&self) -> bool {
                true
            }
        }
        let mut pipeline = Pipeline::new(Box::new(Broken));
        assert!(pipeline.echo_failed());
        let microphone = vec![0.3f32; RATE as usize];
        let signals = feed(&mut pipeline, &[(Channel::Microphone, 0, &microphone), (Channel::Meeting, 0, &microphone)]);
        let (_, you) = collect(&signals, Speaker::You);
        assert!(you.iter().all(|sample| (sample - 0.3).abs() < 1e-6));
    }

    #[test]
    fn the_engine_takes_a_wrong_length_without_a_panic_and_a_run_of_refusals_makes_it_fail() {
        let mut engine = Aec3::new().unwrap();
        let mut near = vec![0.1f32; 100];
        engine.process(&[0.0; 160], &mut near, true);
        assert_eq!(near, vec![0.1f32; 100]);
        assert!(!engine.failed());
        engine.refusals = crate::meetings::capture::echo::REFUSALS_MAX;
        assert!(engine.failed());
        engine.reset();
        assert!(!engine.failed(), "a new engine starts clean");
    }

    #[test]
    fn a_channel_that_never_starts_does_not_hold_the_other_back() {
        let mut pipeline = Pipeline::new(Box::new(Passthrough));
        let mut signals = Vec::new();
        for i in 0..50u64 {
            signals.extend(pipeline.push(Channel::Microphone, i * 100_000_000, &vec![0.1; 1600]));
        }
        signals.extend(pipeline.finish());
        let (_, you) = collect(&signals, Speaker::You);
        assert_eq!(you.len(), 50 * 1600);
        assert!(!signals.iter().any(|signal| matches!(signal, Signal::Gap { .. })), "a lane that never heard anything has no hole to report");
    }
}
