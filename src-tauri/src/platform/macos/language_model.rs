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
    llm::{read_answer, write_look, write_request, LlmAnswer, LlmRequest, MAX_EMBED_TEXTS, MAX_OUTPUT_TOKENS},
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
/// The local model that writes did not start, most often for want of free memory. Its words name that model, never the
/// transcription, which has a model of its own.
const LOCAL_LOAD_FAILED: Code = "meetingsLocalLoadFailed";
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
        Ok(Box::new(start(&[&model], None).map_err(|code| if code == LOAD_FAILED { LOCAL_LOAD_FAILED } else { code })?))
    }

    fn open_embedding(&self, model: File) -> Result<Box<dyn Embedding>, Code> {
        Ok(Box::new(start(&[&model], Some("embed"))?))
    }
}

/// Starts the helper on `models`, which arrive as descriptors 3 and up in this order. With `mode` it loads them as that kind
/// (`embed`, `vision`), with none as a model that writes.
fn start(models: &[&File], mode: Option<&str>) -> Result<Session, Code> {
    let program = program().ok_or(UNSUPPORTED)?;
    // Copies above the numbers that the helper gets, so no copy sits on one of them.
    let held = models
        .iter()
        .map(|model| {
            // SAFETY: duplicates a descriptor that the caller holds; the new one is close-on-exec and owned here.
            let copy = unsafe { libc::fcntl(model.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 10) };
            // SAFETY: `copy` is a fresh descriptor that nothing else owns.
            (copy >= 0).then(|| unsafe { OwnedFd::from_raw_fd(copy) })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(LOAD_FAILED)?;
    let sources: Vec<i32> = held.iter().map(AsRawFd::as_raw_fd).collect();
    let mut command = crate::spawn::command(program);
    command.env_clear().args(mode).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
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

/// What Qwen3-VL said of a picture, as the helper checked it: `rect` is `[x, y, width, height]` as fractions.
pub struct Seen {
    pub shared: bool,
    pub people: bool,
    pub rect: Option<[f32; 4]>,
}

/// The vision model of shared screens, loaded in a helper of its own (`vision` mode). It keeps no picture.
pub struct Eyes {
    session: Session,
}

/// A picture that is not read in this time is dropped: a helper that takes longer is stuck, and is killed.
const LOOK_WAIT: Duration = Duration::from_secs(120);

/// Loads Qwen3-VL (`vision`) and its projector. It waits for the model, so it takes seconds.
pub fn open_eyes(vision: &File, projector: &File) -> Result<Eyes, Code> {
    Ok(Eyes { session: start(&[vision, projector], Some("vision"))? })
}

impl Eyes {
    /// Reads one picture of `width` by `height` pixels of red, green, blue.
    pub fn look(&mut self, width: u32, height: u32, rgb: &[u8]) -> Result<Seen, Code> {
        let mut bytes = Vec::with_capacity(rgb.len() + 13);
        write_look(&mut bytes, width, height, rgb).map_err(|_| FAILED)?;
        match self.session.link.ask(bytes, LOOK_WAIT) {
            Some(LlmAnswer::Seen { shared, people, rect }) => Ok(Seen { shared, people, rect }),
            _ => Err(FAILED),
        }
    }
}
