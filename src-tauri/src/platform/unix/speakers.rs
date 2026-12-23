//! The Unix adapter of `Speakers`: the speakers helper of each system (`platform/macos/speakers/helper` with FluidAudio,
//! `platform/linux/speakers/helper` with speakrs), a program of its own that runs confined, with no network. It gets the
//! model files in the order that `meetings_wire::speakers` gives for that library, and talks in the bounded frames of `meetings-wire` (`helper_link`).

use super::helper_link::{Link, Program, Protocol, LOAD_FAILED};
use crate::platform::{
    speakers::{Diarizing, Match, SpeakerEngine, SpeakerModels, Speakers, Turn},
    Code,
};
use meetings_wire::{
    speakers::{encode_speakers_request, read_speakers_answer, SpeakersAnswer, SpeakersRequest, MODEL_FILES, SPEAKRS_FILES},
    write_frame, MAX_SAMPLES, REQUEST,
};
use std::{fs::File, sync::Arc, time::Duration};

pub const FAILED: Code = "meetingsSpeakersFailed";
/// Core ML prepares the models for this Mac on their first load, which takes longer than the loads after it.
const LOAD_WAIT: Duration = Duration::from_secs(300);
/// Keeping a second of audio takes no time; this long means the helper is stuck.
const LISTEN_WAIT: Duration = Duration::from_secs(30);
/// A diarization takes about a second for each minute of the stream, so four hours take some four minutes.
const REFRESH_WAIT: Duration = Duration::from_secs(900);
/// Measuring a few stretches takes well under a second.
const WHO_WAIT: Duration = Duration::from_secs(60);

pub fn adapter() -> Arc<dyn Speakers> {
    Arc::new(Helper)
}

const PROGRAM: Program = Program { name: "meetings-speakers", built: option_env!("MEETINGS_SPEAKERS_HELPER") };

struct Helper;

impl Speakers for Helper {
    fn open(&self, models: SpeakerModels) -> Result<Box<dyn Diarizing>, Code> {
        let wanted = match crate::platform::SPEAKER_ENGINE {
            SpeakerEngine::FluidAudio => MODEL_FILES.len(),
            SpeakerEngine::Speakrs => SPEAKRS_FILES.len(),
        };
        if models.files.len() != wanted {
            return Err(LOAD_FAILED);
        }
        let protocol = Protocol {
            parse: |payload| read_speakers_answer(payload).ok(),
            ready: |answer| if let SpeakersAnswer::Ready { sandboxed } = answer { Some(*sandboxed) } else { None },
            quit: frame(&SpeakersRequest::Quit, &[]).unwrap_or_default(),
        };
        Ok(Box::new(Session { link: Link::open(&PROGRAM, None, &models.files.iter().collect::<Vec<&File>>(), LOAD_WAIT, protocol)? }))
    }
}

fn frame(request: &SpeakersRequest, samples: &[f32]) -> Option<Vec<u8>> {
    let bytes = encode_speakers_request(request, samples).ok()?;
    let mut frame = Vec::with_capacity(bytes.len() + 5);
    write_frame(&mut frame, REQUEST, &bytes).ok()?;
    Some(frame)
}

struct Session {
    link: Link<SpeakersAnswer>,
}

impl Session {
    fn ask(&mut self, request: &SpeakersRequest, samples: &[f32], wait: Duration) -> Result<SpeakersAnswer, Code> {
        let frame = frame(request, samples).ok_or(FAILED)?;
        match self.link.ask(frame, wait) {
            Some(SpeakersAnswer::Failed { code }) => Err(if code == "meetingsSpeakersFull" { "meetingsSpeakersFull" } else { FAILED }),
            Some(answer) => Ok(answer),
            None => Err(FAILED),
        }
    }
}

impl Diarizing for Session {
    fn listen(&mut self, samples: &[f32]) -> Result<(), Code> {
        // A frame carries at most `MAX_SAMPLES`, so a long stretch goes in parts, in order.
        for part in samples.chunks(MAX_SAMPLES) {
            match self.ask(&SpeakersRequest::Listen, part, LISTEN_WAIT)? {
                SpeakersAnswer::Kept { .. } => {}
                _ => return Err(FAILED),
            }
        }
        Ok(())
    }

    fn diarize(&mut self) -> Result<Vec<Turn>, Code> {
        match self.ask(&SpeakersRequest::Refresh, &[], REFRESH_WAIT)? {
            SpeakersAnswer::Turns { turns } => Ok(turns.into_iter().map(|[start_ms, end_ms, speaker]| Turn { start_ms, end_ms, speaker: speaker as u32 }).collect()),
            _ => Err(FAILED),
        }
    }

    fn who(&mut self, spans: &[(u64, u64)]) -> Result<Vec<Option<Match>>, Code> {
        let request = SpeakersRequest::Who { spans: spans.iter().map(|&(start, end)| [start, end]).collect() };
        match self.ask(&request, &[], WHO_WAIT)? {
            SpeakersAnswer::Speakers { speakers, scores } if speakers.len() == spans.len() => {
                // A helper that sends no scores (older) never says that a stretch sounds like nobody.
                Ok(speakers.into_iter().enumerate().map(|(at, speaker)| speaker.map(|speaker| Match { speaker, score: scores.get(at).copied().flatten().unwrap_or(1.0) })).collect())
            }
            _ => Err(FAILED),
        }
    }
}
