//! The Unix adapter of `Transcriber`: the model helper (`src/platform/unix/helpers/models`), a program of its own that runs confined, with no
//! network, and talks in the bounded frames of `meetings-wire` (`helper_link`).

use crate::platform::{
    transcriber::{Heard, Language, Listening, ModelFiles, SpeechFiles, Transcriber, Voice},
    Code,
};
use super::helper_link::{Link, Program, Protocol, LOAD_FAILED};
use meetings_wire::{encode_request, read_answer, write_frame, Answer, Face, Request, MODEL_FILES, REQUEST, SEPARATOR_MODE, SPEECH_MODE};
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

fn start(mode: &str, files: &[&File]) -> Result<Link<Answer>, Code> {
    let protocol = Protocol {
        parse: |payload| read_answer(payload).ok(),
        ready: |answer| if let Answer::Ready { sandboxed } = answer { Some(*sandboxed) } else { None },
        quit: quit(),
    };
    Link::open(&PROGRAM, Some(mode), files, LOAD_WAIT, protocol)
}

struct Helper;

impl Transcriber for Helper {
    fn open(&self, files: ModelFiles) -> Result<Box<dyn Listening>, Code> {
        let SpeechFiles { model, language } = &files.speech;
        let models: [&File; MODEL_FILES] = [model, &files.voice_segmentation, &files.voice_embedding, &files.voice_activity, language];
        let mode = if files.separator.is_some() { SEPARATOR_MODE } else { SPEECH_MODE };
        let link = start(mode, &models.into_iter().chain(&files.separator).collect::<Vec<_>>())?;
        Ok(Box::new(Session { link }))
    }
}

struct Session {
    link: Link<Answer>,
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
    fn hear(&mut self, samples: &[f32], language: Language, source: u32, voices: bool) -> Result<Heard, Code> {
        // A helper that does not answer in time is killed by the link, and the caller opens a new session.
        self.ask_heard(&Request::Transcribe { language, source, voices }, samples)
    }

    fn hear_now(&mut self, samples: &[f32], language: Language, source: u32) -> Result<String, Code> {
        let heard = self.ask_heard(&Request::Provisional { language, source }, samples)?;
        Ok(heard.phrases.iter().map(|phrase| phrase.text.as_str()).collect::<Vec<_>>().join(" "))
    }

    fn enroll(&mut self, samples: &[f32]) -> Result<Voice, Code> {
        self.ask_heard(&Request::Enroll, samples)?.voices.into_iter().next().ok_or(FAILED)
    }

    fn separate(&mut self, samples: &[f32]) -> Result<[Vec<f32>; 2], Code> {
        match self.ask(&Request::Separate, samples)? {
            Answer::Separated(tracks) if tracks[0].len() == samples.len() => Ok(tracks),
            _ => Err(FAILED),
        }
    }

    fn embedding(&mut self, samples: &[f32]) -> Result<Vec<f32>, Code> {
        match self.ask(&Request::Embedding, samples)? {
            Answer::Embedding { vector } => Ok(vector),
            _ => Err(FAILED),
        }
    }
}

impl Session {
    fn ask_heard(&mut self, request: &Request, samples: &[f32]) -> Result<Heard, Code> {
        match self.ask(request, samples)? {
            Answer::Heard(heard) => Ok(heard),
            _ => Err(FAILED),
        }
    }

    fn ask(&mut self, request: &Request, samples: &[f32]) -> Result<Answer, Code> {
        let bytes = encode_request(request, samples).map_err(|_| FAILED)?;
        let mut frame = Vec::with_capacity(bytes.len() + 5);
        write_frame(&mut frame, REQUEST, &bytes).map_err(|_| FAILED)?;
        match self.link.ask(frame, HEAR_WAIT) {
            Some(Answer::Failed { code }) => Err(if code == LOAD_FAILED { LOAD_FAILED } else { FAILED }),
            answer => answer.ok_or(FAILED),
        }
    }
}

/// The face detector of shared screens, loaded in the model helper's `faces` mode (YuNet through the onnxruntime that
/// helper already links). It keeps no picture.
pub struct Faces {
    link: Link<Answer>,
}

/// A picture that is not scanned in this time is dropped, and the helper is killed.
const SCAN_WAIT: Duration = Duration::from_secs(30);

/// Loads YuNet from its file.
pub fn open_faces(model: &File) -> Result<Faces, Code> {
    Ok(Faces { link: start("faces", &[model])? })
}

impl Faces {
    /// The faces in a picture of `width` by `height` pixels of red, green, blue, the highest score first.
    pub fn scan(&mut self, width: u32, height: u32, rgb: &[u8]) -> Result<Vec<Face>, Code> {
        let mut frame = Vec::with_capacity(rgb.len() + 13);
        meetings_wire::encode_pixels(width, height, rgb).and_then(|payload| write_frame(&mut frame, meetings_wire::PIXELS, &payload)).map_err(|_| FAILED)?;
        match self.link.ask(frame, SCAN_WAIT) {
            Some(Answer::Faces { faces }) => Ok(faces),
            _ => Err(FAILED),
        }
    }
}
