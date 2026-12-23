//! The Unix adapter of `Transcriber`: the model helper (`src/platform/unix/helpers/models`), a program of its own that runs confined, with no
//! network, and talks in the bounded frames of `meetings-wire` (`helper_link`).

use crate::platform::{
    transcriber::{Heard, Language, Listening, ModelFiles, SpeechFiles, Transcriber, Tuning, Voice},
    Code,
};
use super::helper_link::{Link, Program, Protocol, LOAD_FAILED};
use meetings_wire::{encode_request, read_answer, write_frame, Answer, Request, COHERE_MODE, COHERE_WHISPER_MODE, PARAKEET_MODE, REQUEST};
use std::{fs::File, sync::Arc, time::Duration};

pub const FAILED: Code = "meetingsTranscribeFailed";
/// The models take a few seconds to load, more when the disk is cold.
const LOAD_WAIT: Duration = Duration::from_secs(120);
/// One chunk of 30 s takes about two seconds. A request that takes this long means the helper is stuck.
const HEAR_WAIT: Duration = Duration::from_secs(180);

pub fn adapter() -> Arc<dyn Transcriber> {
    Arc::new(Helper)
}

const PROGRAM: Program = Program { name: "meetings-models", built: option_env!("MEETINGS_MODELS_HELPER") };

fn start(mode: Option<&str>, files: &[&File]) -> Result<Link<Answer>, Code> {
    let protocol = Protocol {
        parse: |payload| read_answer(payload).ok(),
        ready: |answer| if let Answer::Ready { sandboxed } = answer { Some(*sandboxed) } else { None },
        quit: quit(),
    };
    Link::open(&PROGRAM, mode, files, LOAD_WAIT, protocol)
}

struct Helper;

impl Transcriber for Helper {
    fn open(&self, files: ModelFiles) -> Result<Box<dyn Listening>, Code> {
        let voices = [&files.voice_segmentation, &files.voice_embedding, &files.voice_activity];
        // The speech model comes first, then the voices, then whatever else the speech model reads.
        let (mode, first, rest) = match &files.speech {
            SpeechFiles::Whisper(weights) => (None, weights, vec![]),
            SpeechFiles::Parakeet { encoder, decoder, joiner, tokens } => (Some(PARAKEET_MODE), encoder, vec![decoder, joiner, tokens]),
            SpeechFiles::CohereNano { weights, tokenizer, alignment, whisper: None } => (Some(COHERE_MODE), weights, vec![tokenizer, alignment]),
            SpeechFiles::CohereNano { weights, tokenizer, alignment, whisper: Some(whisper) } => (Some(COHERE_WHISPER_MODE), weights, vec![tokenizer, alignment, whisper]),
        };
        let link = start(mode, &std::iter::once(first).chain(voices).chain(rest).collect::<Vec<_>>())?;
        Ok(Box::new(Session { link, tuning: Tuning::FINAL }))
    }
}

struct Session {
    link: Link<Answer>,
    tuning: Tuning,
}

/// The frame that asks the helper to end.
fn quit() -> Vec<u8> {
    let mut frame = Vec::new();
    if let Ok(bytes) = encode_request(&Request::Quit, &[]) {
        let _ = write_frame(&mut frame, REQUEST, &bytes);
    }
    frame
}

impl Listening for Session {
    fn hear(&mut self, samples: &[f32], language: Language, voices: bool, prompt: &str) -> Result<Heard, Code> {
        // A helper that does not answer in time is killed by the link, and the caller opens a new session.
        self.ask_heard(&Request::Transcribe { language, voices, prompt: prompt.to_owned(), tuning: self.tuning }, samples, HEAR_WAIT)
    }

    fn hear_now(&mut self, samples: &[f32], language: Language, prompt: &str) -> Result<String, Code> {
        let heard = self.ask_heard(&Request::Provisional { language, prompt: prompt.to_owned() }, samples, HEAR_WAIT)?;
        Ok(heard.phrases.iter().map(|phrase| phrase.text.as_str()).collect::<Vec<_>>().join(" "))
    }

    fn tune(&mut self, tuning: Tuning) {
        self.tuning = tuning;
    }

    fn enroll(&mut self, samples: &[f32]) -> Result<Voice, Code> {
        self.ask_heard(&Request::Enroll, samples, HEAR_WAIT)?.voices.into_iter().next().ok_or(FAILED)
    }
}

impl Session {
    fn ask_heard(&mut self, request: &Request, samples: &[f32], wait: Duration) -> Result<Heard, Code> {
        let bytes = encode_request(request, samples).map_err(|_| FAILED)?;
        let mut frame = Vec::with_capacity(bytes.len() + 5);
        write_frame(&mut frame, REQUEST, &bytes).map_err(|_| FAILED)?;
        match self.link.ask(frame, wait) {
            Some(Answer::Heard(heard)) => Ok(heard),
            Some(Answer::Failed { code }) => Err(if code == LOAD_FAILED { LOAD_FAILED } else { FAILED }),
            _ => Err(FAILED),
        }
    }
}

/// The face detector of shared screens, loaded in the model helper's `faces` mode (YuNet through the onnxruntime that
/// helper already links). It answers scores only and keeps no picture.
pub struct Faces {
    link: Link<Answer>,
}

/// A picture that is not scanned in this time is dropped, and the helper is killed.
const SCAN_WAIT: Duration = Duration::from_secs(30);

/// Loads YuNet from its file.
pub fn open_faces(model: &File) -> Result<Faces, Code> {
    Ok(Faces { link: start(Some("faces"), &[model])? })
}

impl Faces {
    /// The score of each face in a picture of `width` by `height` pixels of red, green, blue, the highest first.
    pub fn scan(&mut self, width: u32, height: u32, rgb: &[u8]) -> Result<Vec<f32>, Code> {
        let mut frame = Vec::with_capacity(rgb.len() + 13);
        meetings_wire::encode_pixels(width, height, rgb).and_then(|payload| write_frame(&mut frame, meetings_wire::PIXELS, &payload)).map_err(|_| FAILED)?;
        match self.link.ask(frame, SCAN_WAIT) {
            Some(Answer::Faces { scores }) => Ok(scores),
            _ => Err(FAILED),
        }
    }
}
