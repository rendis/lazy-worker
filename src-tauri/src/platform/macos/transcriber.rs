//! The macOS adapter of `Transcriber`: the model helper (`src/platform/macos/transcriber/helper`), a program of its own that runs
//! inside the App Sandbox with no network (`poc/meetings/p4-helper`). The app starts it with an empty environment,
//! its standard input and output as pipes, and the model files as descriptors starting at 3. It talks to it in the bounded
//! frames of `meetings-wire`. No socket, no file name, no audio on the disk.

use crate::platform::{
    transcriber::{Heard, Language, Listening, ModelFiles, SpeechFiles, Transcriber, Tuning, Voice},
    Code, UNSUPPORTED,
};
use super::helper_link::Link;
use meetings_wire::{encode_request, read_answer, write_frame, Answer, Request, COHERE_MODE, COHERE_WHISPER_MODE, FIRST_MODEL_FD, REQUEST};
use std::{
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::process::CommandExt,
    },
    path::PathBuf,
    process::Stdio,
    sync::Arc,
    time::Duration,
};

pub const FAILED: Code = "meetingsTranscribeFailed";
const LOAD_FAILED: Code = "meetingsModelLoadFailed";
/// A helper that runs without the sandbox could reach the network, so the app never uses it. The build script signs
/// the helper with the sandbox, so a debug build and the tests have one that is sandboxed.
const UNSAFE: Code = "meetingsHelperUnsafe";
/// The models take a few seconds to load, more when the disk is cold.
const LOAD_WAIT: Duration = Duration::from_secs(120);
/// One chunk of 30 s takes about two seconds. A request that takes this long means the helper is stuck.
const HEAR_WAIT: Duration = Duration::from_secs(180);

pub fn adapter() -> Arc<dyn Transcriber> {
    Arc::new(Helper)
}

/// The helper sits next to the app, as the other sidecars do. A debug build also finds the one that the build script
/// signed in `binaries/`, so the tests and `cargo run` need no bundle.
fn program() -> Option<PathBuf> {
    let beside = std::env::current_exe().ok()?.with_file_name("meetings-models");
    if beside.exists() {
        return Some(beside);
    }
    #[cfg(debug_assertions)]
    if let Some(built) = option_env!("MEETINGS_MODELS_HELPER") {
        return Some(PathBuf::from(built));
    }
    None
}

struct Helper;

impl Transcriber for Helper {
    fn open(&self, files: ModelFiles) -> Result<Box<dyn Listening>, Code> {
        let program = program().ok_or(UNSUPPORTED)?;
        let voice_files = [files.voice_segmentation, files.voice_embedding, files.voice_activity];
        let (files, mode) = match files.speech {
            SpeechFiles::Whisper(weights) => (std::iter::once(weights).chain(voice_files).collect::<Vec<_>>(), None),
            SpeechFiles::CohereNano { weights, tokenizer, alignment, whisper } => {
                let mode = if whisper.is_some() { COHERE_WHISPER_MODE } else { COHERE_MODE };
                (std::iter::once(weights).chain(voice_files).chain([tokenizer, alignment]).chain(whisper).collect(), Some(mode))
            }
        };
        // Copies above the numbers that the helper gets, so no copy sits on one of them.
        let held = files
            .iter()
            .map(|file| dup_above(file.as_raw_fd()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| LOAD_FAILED)?;
        let sources: Vec<RawFd> = held.iter().map(AsRawFd::as_raw_fd).collect();
        let mut command = crate::spawn::command(program);
        command.args(mode);
        command.env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        // SAFETY: the closure makes system calls only. `dup2` gives each model its fixed number, without close-on-exec.
        unsafe {
            command.pre_exec(move || {
                for (index, source) in sources.iter().enumerate() {
                    if libc::dup2(*source, FIRST_MODEL_FD + index as i32) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        let child = command.spawn().map_err(|_| LOAD_FAILED)?;
        drop(held);
        let mut link = Link::new(child, |payload| read_answer(payload).ok()).map_err(|mut child| {
            let _ = child.kill();
            LOAD_FAILED
        })?;
        match link.first(LOAD_WAIT) {
            Some(Answer::Ready { sandboxed: true }) => Ok(Box::new(Session { link, tuning: Tuning::FINAL })),
            Some(Answer::Ready { sandboxed: false }) => {
                link.stop(quit());
                Err(UNSAFE)
            }
            _ => Err(LOAD_FAILED),
        }
    }
}

fn dup_above(fd: RawFd) -> std::io::Result<OwnedFd> {
    // SAFETY: duplicates a descriptor that the caller holds; the new one is close-on-exec and owned here.
    let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, FIRST_MODEL_FD + 7) };
    if copy < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `copy` is a fresh descriptor that nothing else owns.
    Ok(unsafe { OwnedFd::from_raw_fd(copy) })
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

impl Drop for Session {
    /// A helper that does not end when asked is killed. Its audio and its models go with it.
    fn drop(&mut self) {
        self.link.stop(quit());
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
pub fn open_faces(model: &std::fs::File) -> Result<Faces, Code> {
    let program = program().ok_or(UNSUPPORTED)?;
    let held = dup_above(model.as_raw_fd()).map_err(|_| LOAD_FAILED)?;
    let source = held.as_raw_fd();
    let mut command = crate::spawn::command(program);
    command.env_clear().arg("faces").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // SAFETY: the closure makes a system call only. `dup2` gives the model its fixed number, without close-on-exec.
    unsafe {
        command.pre_exec(move || if libc::dup2(source, FIRST_MODEL_FD) < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
    }
    let child = command.spawn().map_err(|_| LOAD_FAILED)?;
    drop(held);
    let mut link = Link::new(child, |payload| read_answer(payload).ok()).map_err(|mut child| {
        let _ = child.kill();
        LOAD_FAILED
    })?;
    match link.first(LOAD_WAIT) {
        Some(Answer::Ready { sandboxed: true }) => Ok(Faces { link }),
        Some(Answer::Ready { sandboxed: false }) => {
            link.stop(quit());
            Err(UNSAFE)
        }
        _ => Err(LOAD_FAILED),
    }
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

impl Drop for Faces {
    fn drop(&mut self) {
        self.link.stop(quit());
    }
}
