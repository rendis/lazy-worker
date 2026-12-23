//! The meeting channel so far, in the memory of this program: 16-bit samples, half of what floats take and far below what a
//! voice model hears.

use std::sync::Mutex;

pub const RATE: usize = 16_000;
/// The longest stream: four hours, 460 MB. Past it the app goes on without this helper.
const LONGEST: usize = 4 * 3600 * RATE;

#[derive(Default)]
pub struct Stream(Mutex<Vec<i16>>);

impl Stream {
    /// Keeps the next audio and says how many milliseconds it holds, or nothing when it is full.
    pub fn append(&self, more: &[f32]) -> Option<u64> {
        let mut samples = self.0.lock().unwrap();
        if samples.len() + more.len() > LONGEST {
            return None;
        }
        samples.extend(more.iter().map(|sample| (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16));
        Some((samples.len() / (RATE / 1000)) as u64)
    }

    pub fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    /// The samples from `start` to `end`, or to the last one.
    pub fn read(&self, start: usize, end: usize) -> Vec<f32> {
        let samples = self.0.lock().unwrap();
        let end = end.min(samples.len());
        samples.get(start..end).unwrap_or_default().iter().map(|&sample| f32::from(sample) / f32::from(i16::MAX)).collect()
    }
}
