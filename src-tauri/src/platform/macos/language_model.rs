//! The macOS adapter of `LanguageModel`: the local engine helper (`src/platform/macos/llm/helper`), a program of its
//! own that runs inside the App Sandbox with no network (`poc/meetings/p4-helper`). The app starts it with an empty
//! environment, its standard input and output as pipes, and the model file as descriptor 3. It talks to it in the
//! bounded frames of `meetings-wire` (`llm`). No socket, no file name, nothing of a meeting on the disk.

use crate::platform::{
    language_model::{Completion, Embedding, LanguageModel, Part, Writing},
    Code, UNSUPPORTED,
};
use meetings_wire::{
    llm::{read_answer, write_request, LlmAnswer, LlmRequest, MAX_EMBED_TEXTS, MAX_OUTPUT_TOKENS},
    read_frame, ANSWER, FIRST_MODEL_FD,
};
use std::{
    fs::File,
    io::BufReader,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::process::CommandExt,
    },
    path::PathBuf,
    process::{Child, ChildStdin, Stdio},
    sync::{mpsc, Arc},
    thread,
    time::{Duration, Instant},
};

pub const FAILED: Code = "meetingsEngineFailed";
const LOAD_FAILED: Code = "meetingsModelLoadFailed";
/// A helper that runs without the sandbox could reach the network, so the app never uses it.
const UNSAFE: Code = "meetingsHelperUnsafe";
/// An 8 GB model loads in seconds, minutes when the disk is cold.
const LOAD_WAIT: Duration = Duration::from_secs(180);
/// A long summary of a long meeting on a busy device. A request that takes longer means the helper is stuck.
const WRITE_WAIT: Duration = Duration::from_secs(900);
/// A batch of texts to embed takes a second at most. A helper that takes longer is stuck.
const EMBED_WAIT: Duration = Duration::from_secs(120);
const END_WAIT: Duration = Duration::from_secs(2);

pub fn adapter() -> Arc<dyn LanguageModel> {
    Arc::new(Helper)
}

/// The helper sits next to the app, as the other sidecars do. A debug build also finds the one that the build script
/// signed in `binaries/`, so the tests and `cargo run` need no bundle.
fn program() -> Option<PathBuf> {
    let beside = std::env::current_exe().ok()?.with_file_name("meetings-llm");
    if beside.exists() {
        return Some(beside);
    }
    #[cfg(debug_assertions)]
    if let Some(built) = option_env!("MEETINGS_LLM_HELPER") {
        return Some(PathBuf::from(built));
    }
    None
}

struct Helper;

impl LanguageModel for Helper {
    fn open(&self, model: File) -> Result<Box<dyn Writing>, Code> {
        Ok(Box::new(start(model, None)?))
    }

    fn open_embedding(&self, model: File) -> Result<Box<dyn Embedding>, Code> {
        Ok(Box::new(start(model, Some("embed"))?))
    }
}

/// Starts the helper on `model`. With `mode` it loads the model as that kind (`embed`), with none as a model that writes.
fn start(model: File, mode: Option<&str>) -> Result<Session, Code> {
    let program = program().ok_or(UNSUPPORTED)?;
    // A copy above the number that the helper gets, so no copy sits on it.
    // SAFETY: duplicates a descriptor that the caller holds; the new one is close-on-exec and owned here.
    let copy = unsafe { libc::fcntl(model.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 10) };
    if copy < 0 {
        return Err(LOAD_FAILED);
    }
    // SAFETY: `copy` is a fresh descriptor that nothing else owns.
    let held = unsafe { OwnedFd::from_raw_fd(copy) };
    let source = held.as_raw_fd();
    let mut command = crate::spawn::command(program);
    command.env_clear().args(mode).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // SAFETY: the closure makes a system call only. `dup2` gives the model its fixed number, without close-on-exec.
    unsafe {
        command.pre_exec(move || {
            if libc::dup2(source, FIRST_MODEL_FD) < 0 {
                return Err(std::io::Error::last_os_error());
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
        Ok(LlmAnswer::Ready { sandboxed: true }) => Ok(session),
        Ok(LlmAnswer::Ready { sandboxed: false }) => Err(UNSAFE),
        _ => Err(LOAD_FAILED),
    }
}

struct Session {
    stdin: Option<ChildStdin>,
    answers: mpsc::Receiver<LlmAnswer>,
    child: Child,
}

impl Session {
    fn stop(&mut self) {
        if let Some(mut pipe) = self.stdin.take() {
            let _ = write_request(&mut pipe, &LlmRequest::Quit);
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

impl Writing for Session {
    fn complete(&mut self, parts: &[Part], max_tokens: u32) -> Result<Completion, Code> {
        let pipe = self.stdin.as_mut().ok_or(FAILED)?;
        let request = LlmRequest::Complete { parts: parts.to_vec(), max_tokens: max_tokens.min(MAX_OUTPUT_TOKENS) };
        write_request(pipe, &request).map_err(|_| FAILED)?;
        match self.answers.recv_timeout(WRITE_WAIT) {
            Ok(LlmAnswer::Done { text, prompt_tokens, output_tokens }) => Ok(Completion { text, prompt_tokens, output_tokens }),
            Ok(LlmAnswer::Failed { code }) => Err(if code == "meetingsEngineTooLong" { "meetingsEngineTooLong" } else { FAILED }),
            _ => Err(FAILED),
        }
    }
}

impl Embedding for Session {
    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, Code> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let mut vectors = Vec::with_capacity(texts.len());
        for chunk in texts.chunks(MAX_EMBED_TEXTS) {
            let pipe = self.stdin.as_mut().ok_or(FAILED)?;
            write_request(pipe, &LlmRequest::Embed { texts: chunk.to_vec() }).map_err(|_| FAILED)?;
            match self.answers.recv_timeout(EMBED_WAIT) {
                Ok(LlmAnswer::Embedded { dim, vectors: flat }) if flat.len() == dim as usize * chunk.len() => {
                    vectors.extend(flat.chunks(dim as usize).map(<[f32]>::to_vec));
                }
                _ => return Err(FAILED),
            }
        }
        Ok(vectors)
    }
}

impl Drop for Session {
    /// A helper that does not end when asked is killed. Its model goes with it.
    fn drop(&mut self) {
        self.stop();
    }
}
