use crate::platform::{
    speakers::{Diarizing, Match, SpeakerModels, Speakers as Intent, Turn},
    Code, UNSUPPORTED,
};
use std::sync::{Arc, Mutex};

type Diarize = dyn Fn(u64) -> Vec<Turn> + Send + Sync;
/// The score of a stretch `(start_ms, end_ms)` against the speaker that `who` found.
type Score = dyn Fn(u64, u64) -> f32 + Send + Sync;

/// Speakers that answer from a function of how much audio was heard. By default there are none, as on a device
/// without the models, so a test that does not ask for them keeps the voices of the transcriber alone.
#[derive(Default)]
pub struct Speakers {
    diarize: Option<Arc<Diarize>>,
    score: Option<Arc<Score>>,
    /// How many samples each `listen` carried, in order.
    pub heard: Arc<Mutex<Vec<usize>>>,
    /// How much audio, in ms, each `diarize` covered, in order.
    pub refreshed: Arc<Mutex<Vec<u64>>>,
}

impl Speakers {
    /// `diarize` gets the length of the stream in ms and answers its turns. `who` answers the speaker of the last
    /// diarization that overlaps a stretch most, with score 1.0 unless `scoring` says otherwise.
    pub fn answering(diarize: impl Fn(u64) -> Vec<Turn> + Send + Sync + 'static) -> Self {
        Self { diarize: Some(Arc::new(diarize)), ..Self::default() }
    }

    /// `score` gets a stretch `(start_ms, end_ms)` and answers how alike it sounds to the speaker `who` found for it.
    pub fn scoring(mut self, score: impl Fn(u64, u64) -> f32 + Send + Sync + 'static) -> Self {
        self.score = Some(Arc::new(score));
        self
    }
}

impl Intent for Speakers {
    fn open(&self, _: SpeakerModels) -> Result<Box<dyn Diarizing>, Code> {
        let diarize = self.diarize.clone().ok_or(UNSUPPORTED)?;
        Ok(Box::new(Session { diarize, score: self.score.clone(), samples: 0, last: None, heard: self.heard.clone(), refreshed: self.refreshed.clone() }))
    }
}

struct Session {
    diarize: Arc<Diarize>,
    score: Option<Arc<Score>>,
    samples: u64,
    last: Option<Vec<Turn>>,
    heard: Arc<Mutex<Vec<usize>>>,
    refreshed: Arc<Mutex<Vec<u64>>>,
}

impl Diarizing for Session {
    fn listen(&mut self, samples: &[f32]) -> Result<(), Code> {
        self.samples += samples.len() as u64;
        self.heard.lock().unwrap().push(samples.len());
        Ok(())
    }

    fn diarize(&mut self) -> Result<Vec<Turn>, Code> {
        let heard_ms = self.samples / 16;
        self.refreshed.lock().unwrap().push(heard_ms);
        let turns = (self.diarize)(heard_ms);
        self.last = Some(turns.clone());
        Ok(turns)
    }

    fn who(&mut self, spans: &[(u64, u64)]) -> Result<Vec<Option<Match>>, Code> {
        let Some(last) = &self.last else { return Ok(vec![None; spans.len()]) };
        Ok(spans
            .iter()
            .map(|&(start, end)| {
                last.iter()
                    .map(|turn| (turn.end_ms.min(end).saturating_sub(turn.start_ms.max(start)), turn.speaker))
                    .filter(|(overlap, _)| *overlap > 0)
                    .max_by_key(|(overlap, _)| *overlap)
                    .map(|(_, speaker)| Match { speaker, score: self.score.as_ref().map_or(1.0, |score| score(start, end)) })
            })
            .collect())
    }
}
