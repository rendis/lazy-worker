//! The macOS adapter of `LanguageModel`: the local engine helper (`src/platform/macos/llm/helper`), a program of its
//! own that runs inside the App Sandbox with no network (`poc/meetings/p4-helper`). The app starts it with an empty
//! environment, its standard input and output as pipes, and the model file as descriptor 3. It talks to it in the
//! bounded frames of `meetings-wire` (`llm`). No socket, no file name, nothing of a meeting on the disk.

use crate::platform::{
    language_model::{Completion, Embedding, LanguageModel, Part, Writing},
    Code, UNSUPPORTED,
};
use super::helper_link::Link;
use meetings_wire::{
    llm::{read_answer, write_request, LlmAnswer, LlmRequest, MAX_EMBED_TEXTS, MAX_OUTPUT_TOKENS},
    FIRST_MODEL_FD,
};
use std::{
    fs::File,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::process::CommandExt,
    },
    path::PathBuf,
    process::Stdio,
    sync::Arc,
    time::Duration,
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
    let child = command.spawn().map_err(|_| LOAD_FAILED)?;
    drop(held);
    let mut link = Link::new(child, |payload| read_answer(payload).ok()).map_err(|mut child| {
        let _ = child.kill();
        LOAD_FAILED
    })?;
    match link.first(LOAD_WAIT) {
        Some(LlmAnswer::Ready { sandboxed: true }) => Ok(Session { link }),
        Some(LlmAnswer::Ready { sandboxed: false }) => {
            link.stop(frame(&LlmRequest::Quit).unwrap_or_default());
            Err(UNSAFE)
        }
        _ => Err(LOAD_FAILED),
    }
}

struct Session {
    link: Link<LlmAnswer>,
}

/// One request as the frame that goes down the pipe.
fn frame(request: &LlmRequest) -> Result<Vec<u8>, Code> {
    let mut bytes = Vec::new();
    write_request(&mut bytes, request).map_err(|_| FAILED)?;
    Ok(bytes)
}

impl Writing for Session {
    fn complete(&mut self, parts: &[Part], max_tokens: u32) -> Result<Completion, Code> {
        let request = LlmRequest::Complete { parts: parts.to_vec(), max_tokens: max_tokens.min(MAX_OUTPUT_TOKENS) };
        // A helper that does not answer in time is killed by the link, and the caller opens a new session.
        match self.link.ask(frame(&request)?, WRITE_WAIT) {
            Some(LlmAnswer::Done { text, prompt_tokens, output_tokens }) => Ok(Completion { text, prompt_tokens, output_tokens }),
            Some(LlmAnswer::Failed { code }) => Err(if code == "meetingsEngineTooLong" { "meetingsEngineTooLong" } else { FAILED }),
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
            match self.link.ask(frame(&LlmRequest::Embed { texts: chunk.to_vec() })?, EMBED_WAIT) {
                Some(LlmAnswer::Embedded { dim, vectors: flat }) if flat.len() == dim as usize * chunk.len() => {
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
        self.link.stop(frame(&LlmRequest::Quit).unwrap_or_default());
    }
}
