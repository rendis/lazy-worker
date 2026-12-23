//! The thread that measures the meeting, window by window, and groups what it measured when the app asks.

use crate::{
    stream::{Stream, RATE},
    voices::{Failure, Models},
};
use meetings_wire::speakers::MAX_SPEAKERS;
use speakrs::{
    inference::SegmentationModel,
    pipeline::{post_inference, InferenceArtifacts, PipelineConfig, PldaTransform},
    DiarizationPipeline, ExecutionMode,
};
use std::{
    sync::{
        mpsc::{channel, Receiver, Sender, TryRecvError},
        Arc,
    },
    thread,
};

/// The windows start every 2 s: what speakrs recommends for meetings. Three seconds lost people in ours.
const STEP: usize = 2 * RATE;
const WINDOW: usize = 10 * RATE;
/// The windows that are measured at once. The app waits for one lot at most, and each lot measures one window in vain (the
/// one that the end of its audio cuts).
const LOT: usize = 8;

/// Who spoke when, numbered from 0, and the voice of each.
#[derive(Default)]
pub struct Found {
    pub turns: Vec<[u64; 3]>,
    pub voices: Vec<(u32, Vec<f32>)>,
}

enum Job {
    Heard,
    Refresh(Sender<Result<Found, Failure>>),
}

pub struct Worker(Sender<Job>);

impl Worker {
    pub fn start(models: &Models, stream: Arc<Stream>) -> Result<Self, Failure> {
        let (send, jobs) = channel();
        let (ready, loaded) = channel();
        let folder = models.folder().to_owned();
        let mut segmentation = SegmentationModel::new(folder.join("segmentation-3.0.safetensors"), (STEP / RATE) as f32)?;
        let mut embedding = models.embedding()?;
        thread::Builder::new().name("speakers".into()).spawn(move || {
            let pipeline = DiarizationPipeline::new(&mut segmentation, &mut embedding, &folder).map_err(Failure::from);
            match pipeline.and_then(|pipeline| Ok((pipeline, PldaTransform::from_dir(&folder)?))) {
                Ok((pipeline, plda)) => {
                    let _ = ready.send(Ok(()));
                    Measured { pipeline, plda, stream, windows: 0, artifacts: None }.run(&jobs);
                }
                Err(error) => drop(ready.send(Err(error))),
            }
        })?;
        loaded.recv()??;
        Ok(Self(send))
    }

    /// There is new audio in the stream.
    pub fn heard(&self) {
        let _ = self.0.send(Job::Heard);
    }

    pub fn refresh(&self) -> Result<Found, Failure> {
        let (answer, found) = channel();
        self.0.send(Job::Refresh(answer))?;
        found.recv()?
    }
}

struct Measured<'a> {
    pipeline: DiarizationPipeline<'a>,
    plda: PldaTransform,
    stream: Arc<Stream>,
    /// The windows of the stream that are measured, and what they gave.
    windows: usize,
    artifacts: Option<InferenceArtifacts>,
}

impl Measured<'_> {
    fn run(mut self, jobs: &Receiver<Job>) {
        loop {
            // With a lot waiting, only look whether the app asks for something first.
            let job = if self.whole() >= self.windows + LOT { jobs.try_recv() } else { jobs.recv().map_err(|_| TryRecvError::Disconnected) };
            match job {
                Ok(Job::Heard) => {}
                Ok(Job::Refresh(answer)) => {
                    let _ = answer.send(self.group());
                }
                Err(TryRecvError::Empty) => {
                    // A lot that fails is tried again with the next refresh, which can say so.
                    if self.measure(LOT).is_err() {
                        match jobs.recv() {
                            Ok(Job::Refresh(answer)) => drop(answer.send(self.group())),
                            Ok(Job::Heard) => {}
                            Err(_) => return,
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => return,
            }
        }
    }

    /// The windows that have all their audio.
    fn whole(&self) -> usize {
        self.stream.len().checked_sub(WINDOW).map_or(0, |rest| rest / STEP + 1)
    }

    /// Measures the next windows and keeps what they gave.
    fn measure(&mut self, count: usize) -> Result<(), Failure> {
        let start = self.windows * STEP;
        let audio = self.stream.read(start, start + (count - 1) * STEP + WINDOW);
        let next = self.pipeline.run_inference_only(&audio)?.first(count);
        self.artifacts = Some(match &self.artifacts {
            Some(before) => before.join(&next)?,
            None => next,
        });
        self.windows += count;
        Ok(())
    }

    /// Who spoke in everything heard so far. The windows that the end cuts are measured for this answer only.
    fn group(&mut self) -> Result<Found, Failure> {
        if self.stream.len() < RATE {
            return Ok(Found::default());
        }
        while self.whole() > self.windows {
            self.measure((self.whole() - self.windows).min(LOT))?;
        }
        let rest = self.stream.read(self.windows * STEP, usize::MAX);
        let last = (!rest.is_empty()).then(|| self.pipeline.run_inference_only(&rest)).transpose()?;
        let all = match (&self.artifacts, last) {
            (Some(before), Some(last)) => before.join(&last)?,
            (None, Some(last)) => last,
            (Some(before), None) => before.clone(),
            (None, None) => return Ok(Found::default()),
        };
        let found = post_inference(all, &PipelineConfig::for_mode(ExecutionMode::Cpu), &self.plda)?;
        let number = |label: &str| label.strip_prefix("SPEAKER_").and_then(|number| number.parse::<u32>().ok()).filter(|number| *number < MAX_SPEAKERS);
        let ms = |seconds: f64| (seconds.max(0.0) * 1000.0).round() as u64;
        Ok(Found {
            turns: found.segments.iter().filter_map(|turn| Some([ms(turn.start), ms(turn.end).max(ms(turn.start)), u64::from(number(&turn.speaker)?)])).collect(),
            voices: found.speaker_centroids().into_iter().filter_map(|voice| Some((number(&voice.label)?, voice.embedding))).collect(),
        })
    }
}
