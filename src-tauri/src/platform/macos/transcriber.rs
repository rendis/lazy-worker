//! The macOS adapter of `Transcriber`: the model helper (`src/platform/macos/transcriber/helper`), a program of its own that runs
//! inside the App Sandbox with no network (`poc/meetings/p4-helper`). The app starts it with an empty environment,
//! its standard input and output as pipes, and the model files as descriptors 3, 4 and 5. It talks to it in the bounded
//! frames of `meetings-wire`. No socket, no file name, no audio on the disk.

use crate::platform::{
    transcriber::{Heard, Language, Listening, ModelFiles, Transcriber},
    Code, UNSUPPORTED,
};
use meetings_wire::{encode_request, read_answer, read_frame, write_frame, Answer, Request, ANSWER, FIRST_MODEL_FD, REQUEST};
use std::{
    io::BufReader,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::process::CommandExt,
    },
    path::PathBuf,
    process::{Child, ChildStdin, Stdio},
    sync::{mpsc, Arc},
    thread,
    time::{Duration, Instant},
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
const END_WAIT: Duration = Duration::from_secs(2);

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
        // Copies above the numbers that the helper gets, so no copy sits on one of them.
        let held = [files.speech, files.voice_segmentation, files.voice_embedding]
            .iter()
            .map(|file| dup_above(file.as_raw_fd()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| LOAD_FAILED)?;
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
        let mut child = command.spawn().map_err(|_| LOAD_FAILED)?;
        drop(held);
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(LOAD_FAILED);
        };
        let (sender, answers) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some((kind, payload))) = read_frame(&mut reader) {
                let Some(Ok(answer)) = (kind == ANSWER).then(|| read_answer(&payload)) else { return };
                if sender.send(answer).is_err() {
                    return;
                }
            }
        });
        let session = Session { stdin: Some(stdin), answers, child };
        match session.answers.recv_timeout(LOAD_WAIT) {
            Ok(Answer::Ready { sandboxed: true }) => Ok(Box::new(session)),
            Ok(Answer::Ready { sandboxed: false }) => Err(UNSAFE),
            _ => Err(LOAD_FAILED),
        }
    }
}

fn dup_above(fd: RawFd) -> std::io::Result<OwnedFd> {
    // SAFETY: duplicates a descriptor that the caller holds; the new one is close-on-exec and owned here.
    let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10) };
    if copy < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `copy` is a fresh descriptor that nothing else owns.
    Ok(unsafe { OwnedFd::from_raw_fd(copy) })
}

struct Session {
    stdin: Option<ChildStdin>,
    answers: mpsc::Receiver<Answer>,
    child: Child,
}

impl Session {
    fn stop(&mut self) {
        if let Some(mut pipe) = self.stdin.take() {
            if let Ok(bytes) = encode_request(&Request::Quit, &[]) {
                let _ = write_frame(&mut pipe, REQUEST, &bytes);
            }
        }
        let started = Instant::now();
        while started.elapsed() < END_WAIT {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Listening for Session {
    fn hear(&mut self, samples: &[f32], language: Language, voices: bool) -> Result<Heard, Code> {
        let pipe = self.stdin.as_mut().ok_or(FAILED)?;
        let bytes = encode_request(&Request::Transcribe { language, voices }, samples).map_err(|_| FAILED)?;
        write_frame(pipe, REQUEST, &bytes).map_err(|_| FAILED)?;
        match self.answers.recv_timeout(HEAR_WAIT) {
            Ok(Answer::Heard(heard)) => Ok(heard),
            Ok(Answer::Failed { code }) => Err(if code == LOAD_FAILED { LOAD_FAILED } else { FAILED }),
            _ => Err(FAILED),
        }
    }
}

impl Drop for Session {
    /// A helper that does not end when asked is killed. Its audio and its models go with it.
    fn drop(&mut self) {
        self.stop();
    }
}
