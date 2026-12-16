//! The macOS adapter of `Speakers`: the speakers helper (`src/platform/macos/speakers/helper`, FluidAudio's offline
//! diarization), a program of its own in the App Sandbox with no network. The app starts it with an empty environment,
//! its standard input and output as pipes, and the model files as descriptors 3 and up, in the order of
//! `meetings_wire::speakers::MODEL_FILES`. It talks to it in the bounded frames of `meetings-wire`. No socket, no file
//! name, no audio on the disk.

use super::helper_link::Link;
use crate::platform::{
    speakers::{Diarizing, Match, SpeakerModels, Speakers, Turn},
    Code, UNSUPPORTED,
};
use meetings_wire::{
    speakers::{encode_speakers_request, read_speakers_answer, SpeakersAnswer, SpeakersRequest, MODEL_FILES},
    write_frame, FIRST_MODEL_FD, MAX_SAMPLES, REQUEST,
};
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

pub const FAILED: Code = "meetingsSpeakersFailed";
const LOAD_FAILED: Code = "meetingsModelLoadFailed";
/// A helper that runs without the sandbox could reach the network, so the app never uses it.
const UNSAFE: Code = "meetingsHelperUnsafe";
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

/// The helper sits next to the app, as the other sidecars do. A debug build also finds the one that the build script
/// signed in `binaries/`, so the tests and `cargo run` need no bundle.
fn program() -> Option<PathBuf> {
    let beside = std::env::current_exe().ok()?.with_file_name("meetings-speakers");
    if beside.exists() {
        return Some(beside);
    }
    #[cfg(debug_assertions)]
    if let Some(built) = option_env!("MEETINGS_SPEAKERS_HELPER") {
        return Some(PathBuf::from(built));
    }
    None
}

struct Helper;

impl Speakers for Helper {
    fn open(&self, models: SpeakerModels) -> Result<Box<dyn Diarizing>, Code> {
        if models.files.len() != MODEL_FILES.len() {
            return Err(LOAD_FAILED);
        }
        let program = program().ok_or(UNSUPPORTED)?;
        // Copies above the numbers that the helper gets, so no copy sits on one of them.
        let held = models.files.iter().map(|file| dup_above(file.as_raw_fd())).collect::<Result<Vec<_>, _>>().map_err(|_| LOAD_FAILED)?;
        let sources: Vec<RawFd> = held.iter().map(AsRawFd::as_raw_fd).collect();
        let mut command = crate::spawn::command(program);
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
        let mut link = Link::new(child, |payload| read_speakers_answer(payload).ok()).map_err(|mut child| {
            let _ = child.kill();
            LOAD_FAILED
        })?;
        match link.first(LOAD_WAIT) {
            Some(SpeakersAnswer::Ready { sandboxed: true }) => Ok(Box::new(Session { link })),
            Some(SpeakersAnswer::Ready { sandboxed: false }) => {
                link.stop(quit());
                Err(UNSAFE)
            }
            _ => Err(LOAD_FAILED),
        }
    }
}

fn dup_above(fd: RawFd) -> std::io::Result<OwnedFd> {
    // SAFETY: duplicates a descriptor that the caller holds; the new one is close-on-exec and owned here. It starts
    // above every number the helper gets.
    let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, FIRST_MODEL_FD + MODEL_FILES.len() as i32) };
    if copy < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `copy` is a fresh descriptor that nothing else owns.
    Ok(unsafe { OwnedFd::from_raw_fd(copy) })
}

/// The frame that asks the helper to end.
fn quit() -> Vec<u8> {
    frame(&SpeakersRequest::Quit, &[]).unwrap_or_default()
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

impl Drop for Session {
    /// A helper that does not end when asked is killed. Its audio and its models go with it.
    fn drop(&mut self) {
        self.link.stop(quit());
    }
}
