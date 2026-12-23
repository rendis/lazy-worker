//! The files of the models, and the voices of the last refresh that a new stretch is compared with.

use crate::stream::{Stream, RATE};
use meetings_wire::{speakers::SPEAKRS_FILES, FIRST_MODEL_FD};
use ndarray::Array2;
use speakrs::inference::EmbeddingModel;
use std::{error::Error, fs, io, os::unix::fs::DirBuilderExt, path::PathBuf};

pub type Failure = Box<dyn Error + Send + Sync>;

/// speakrs opens its models by name. Each is copied from its descriptor into a folder in memory that only this person can
/// read, and the folder goes as soon as the libraries have loaded them.
pub struct Models(PathBuf);

impl Models {
    pub fn stage() -> Result<Self, Failure> {
        let folder = PathBuf::from(format!("/dev/shm/lazy-worker-speakers-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&folder)?;
        let models = Self(folder);
        for (index, name) in SPEAKRS_FILES.iter().enumerate() {
            // Opening `/dev/fd/N` opens the file again, with an offset of its own.
            let mut source = fs::File::open(format!("/dev/fd/{}", FIRST_MODEL_FD + index as i32))?;
            io::copy(&mut source, &mut fs::File::create_new(models.0.join(name))?)?;
        }
        Ok(models)
    }

    pub fn folder(&self) -> &std::path::Path {
        &self.0
    }

    pub fn embedding(&self) -> Result<EmbeddingModel, Failure> {
        Ok(EmbeddingModel::new(self.0.join("wespeaker-multimask-tail.safetensors"))?)
    }
}

impl Drop for Models {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The voice model hears 10 s at a time, and a mask of so many steps says which of them count.
const WINDOW: usize = 10 * RATE;
const MASK: usize = 589;
/// The masks that one pass of the model takes. The pass is the slow part (half a second), so stretches share it.
const TOGETHER: usize = 3;

/// A part of a stretch, in samples, no longer than a window.
struct Part {
    stretch: usize,
    start: usize,
    end: usize,
}

pub struct Voices {
    /// A copy of its own, so an answer never waits for the measuring of the meeting.
    model: EmbeddingModel,
    /// The number of each speaker of the last refresh, and the middle of what was heard of them.
    pub known: Vec<(u32, Vec<f32>)>,
}

impl Voices {
    pub fn load(models: &Models) -> Result<Self, Failure> {
        Ok(Self { model: models.embedding()?, known: Vec::new() })
    }

    /// For each stretch `[start_ms, end_ms]`, the speaker it sounds most like, and how much. The app decides what a score is
    /// worth. Nothing when no refresh ran yet, or the stretch is not in the stream or is too short to measure.
    pub fn who(&mut self, stream: &Stream, spans: &[[u64; 2]]) -> Result<Vec<Option<(u32, f32)>>, Failure> {
        if self.known.is_empty() {
            return Ok(vec![None; spans.len()]);
        }
        let voices = self.measure(stream, spans)?;
        // A score that is not a number names nobody.
        let closest = |voice: &Vec<f32>| {
            let scores = self.known.iter().map(|(speaker, known)| (*speaker, cosine(known, voice)));
            scores.filter(|(_, score)| score.is_finite()).max_by(|a, b| a.1.total_cmp(&b.1))
        };
        Ok(voices.iter().map(closest).collect())
    }

    /// The voice of each stretch, the way the meeting is measured: the model hears the 10 s around it, and a mask picks the
    /// stretch. On its own with silence after it, a stretch sounds like nobody. A long one is the mean of its parts.
    fn measure(&mut self, stream: &Stream, spans: &[[u64; 2]]) -> Result<Vec<Vec<f32>>, Failure> {
        let heard = stream.len();
        let at = |ms: u64| usize::try_from(ms).unwrap_or(usize::MAX).saturating_mul(RATE / 1000).min(heard);
        let mut parts: Vec<Part> = Vec::new();
        for (stretch, &[start, end]) in spans.iter().enumerate() {
            let end = at(end);
            parts.extend((at(start)..end).step_by(WINDOW).map(|start| Part { stretch, start, end: end.min(start + WINDOW) }));
        }
        parts.retain(|part| part.end - part.start >= self.model.min_num_samples());
        parts.sort_by_key(|part| part.start);
        let mut voices: Vec<Vec<f32>> = vec![Vec::new(); spans.len()];
        let mut rest = parts.as_slice();
        while let Some(first) = rest.first() {
            let count = rest.iter().take(TOGETHER).take_while(|part| part.end <= first.start + WINDOW).count();
            let (now, later) = rest.split_at(count);
            rest = later;
            let last = now.iter().map(|part| part.end).max().unwrap_or(first.end);
            // The parts in the middle of the window, which stays inside the stream.
            let from = first.start.saturating_sub((WINDOW - (last - first.start)) / 2).min(heard.saturating_sub(WINDOW));
            let mask = Array2::from_shape_fn((MASK, TOGETHER), |(step, column)| {
                let middle = from + (step * 2 + 1) * WINDOW / (MASK * 2);
                now.get(column).map_or(0.0, |part| f32::from(u8::from((part.start..part.end).contains(&middle))))
            });
            let measured = self.model.embed_chunk_speakers(&stream.read(from, from + WINDOW), mask.view(), &mask)?;
            for (part, voice) in now.iter().zip(measured.outer_iter()) {
                let sum = &mut voices[part.stretch];
                sum.resize(voice.len(), 0.0);
                for (total, value) in sum.iter_mut().zip(voice) {
                    *total += value * (part.end - part.start) as f32;
                }
            }
        }
        Ok(voices)
    }
}

/// How alike two voices are, from -1 to 1. Not a number when either is empty.
fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (mut dot, mut first, mut second) = (0.0f32, 0.0f32, 0.0f32);
    for (a, b) in a.iter().zip(b) {
        dot += a * b;
        first += a * a;
        second += b * b;
    }
    dot / (first * second).sqrt()
}
