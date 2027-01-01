//! The meeting as one channel. Windows gives each program of a meeting as a stream of its own, and gives nothing while
//! a program is quiet. The mixer adds the streams at their moments and fills the quiet, so the channel never stops.

use crate::platform::SAMPLE_RATE;
use std::collections::{HashMap, VecDeque};

/// Nanoseconds of one sample at 16 kHz, a whole number.
const SAMPLE_NS: u64 = 1_000_000_000 / SAMPLE_RATE as u64;
/// Samples that start this close to where their stream ended are the next ones: the times have a little jitter.
const TOLERANCE: u64 = SAMPLE_RATE as u64 * 40 / 1000;
/// After more than this with nothing taken, the device slept: the channel goes on at the present.
const SLEPT: u64 = SAMPLE_RATE as u64 * 5;

pub struct Mixer {
    /// The next sample to give, counted from the start of the clock.
    from: u64,
    waiting: VecDeque<f32>,
    /// Where each stream ended.
    ends: HashMap<u32, u64>,
}

impl Mixer {
    pub fn new(now_ns: u64) -> Self {
        Self { from: now_ns / SAMPLE_NS, waiting: VecDeque::new(), ends: HashMap::new() }
    }

    pub fn add(&mut self, stream: u32, at_ns: u64, samples: &[f32]) {
        let mut start = at_ns / SAMPLE_NS;
        if let Some(&end) = self.ends.get(&stream) {
            if start.abs_diff(end) <= TOLERANCE {
                start = end;
            }
        }
        self.ends.insert(stream, start + samples.len() as u64);
        // What comes after its moment went out is lost.
        let late = self.from.saturating_sub(start).min(samples.len() as u64) as usize;
        let at = (start + late as u64).saturating_sub(self.from) as usize;
        let samples = &samples[late..];
        if at + samples.len() > self.waiting.len() {
            self.waiting.resize(at + samples.len(), 0.0);
        }
        for (sum, sample) in self.waiting.range_mut(at..).zip(samples) {
            *sum += sample;
        }
    }

    pub fn end(&mut self, stream: u32) {
        self.ends.remove(&stream);
    }

    /// Everything up to this moment, with the time of its first sample.
    pub fn take(&mut self, until_ns: u64) -> Option<(u64, Vec<f32>)> {
        let until = until_ns / SAMPLE_NS;
        let count = until.checked_sub(self.from).filter(|count| *count > 0)?;
        let at = self.from;
        self.from = until;
        if count > SLEPT {
            self.waiting.clear();
            return None;
        }
        let ready = self.waiting.len().min(count as usize);
        let mut samples: Vec<f32> = self.waiting.drain(..ready).map(|sample| sample.clamp(-1.0, 1.0)).collect();
        samples.resize(count as usize, 0.0);
        Some((at * SAMPLE_NS, samples))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn two_programs_sound_together_and_quiet_has_its_length() {
        let mut mixer = Mixer::new(0);
        mixer.add(1, 0, &[0.25; 160]);
        mixer.add(2, 5 * MS, &[0.5; 160]);
        let (at, samples) = mixer.take(20 * MS).unwrap();
        assert_eq!((at, samples.len()), (0, 320));
        assert_eq!([samples[0], samples[100], samples[200], samples[300]], [0.25, 0.75, 0.5, 0.0]);
        assert_eq!(mixer.take(30 * MS), Some((20 * MS, vec![0.0; 160])));
        assert_eq!(mixer.take(30 * MS), None);
    }

    #[test]
    fn jitter_leaves_no_hole_and_what_is_late_is_lost() {
        let mut mixer = Mixer::new(0);
        mixer.add(1, 0, &[0.5; 160]);
        mixer.add(1, 12 * MS, &[0.5; 160]);
        assert_eq!(mixer.take(20 * MS).unwrap().1, vec![0.5; 320]);
        mixer.add(2, 10 * MS, &[0.5; 320]);
        assert_eq!(mixer.take(40 * MS).unwrap().1, [vec![0.5; 160], vec![0.0; 160]].concat());
    }

    #[test]
    fn loud_programs_do_not_pass_the_limit_and_a_sleep_is_not_filled() {
        let mut mixer = Mixer::new(0);
        mixer.add(1, 0, &[0.9; 160]);
        mixer.add(2, 0, &[0.9; 160]);
        assert_eq!(mixer.take(10 * MS).unwrap().1, vec![1.0; 160]);
        assert_eq!(mixer.take(3_600_000 * MS), None);
        assert_eq!(mixer.take(3_600_010 * MS).unwrap().1.len(), 160);
    }
}
