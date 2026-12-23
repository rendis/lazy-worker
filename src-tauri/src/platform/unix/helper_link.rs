//! The link between the app and one of its model helpers (`src/platform/unix/helpers/models`, `src/platform/unix/helpers/llm`, the speakers helper): how it
//! starts, its standard input and output, and the limits that keep a stuck helper from stalling the app.
//!
//! A helper starts with an empty environment and gets the model files as open descriptors, from `FIRST_MODEL_FD` on. It
//! runs with no network and no files of its own to open, and says so in its first answer: the app uses no other. No
//! socket, no file name, no audio on the disk.
//!
//! A request can be 1.9 MB and a pipe holds 64 KiB, so writing it waits until the helper reads. A helper that hung
//! (a stalled GPU, a stopped process) never reads, and a write on the calling thread would never return. So a thread of
//! its own writes the frames, and the caller waits for the answer for a limited time. When the time passes, or the
//! writer is still busy with the last request, the helper is killed: the blocked write ends with a broken pipe and the
//! session is spent. The caller opens a new one.

use crate::platform::{Code, UNSUPPORTED};
use meetings_wire::{read_frame, ANSWER, FIRST_MODEL_FD};
use std::{
    fs::File,
    io::{self, BufReader, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::process::CommandExt,
    },
    path::PathBuf,
    process::{Child, ChildStdin, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// How long a helper gets to end after its quit frame before it is killed.
const END_WAIT: Duration = Duration::from_secs(2);

pub const LOAD_FAILED: Code = "meetingsModelLoadFailed";
/// A helper that runs unconfined could reach the network, so the app never uses it.
const UNSAFE: Code = "meetingsHelperUnsafe";

/// A helper of this app.
pub struct Program {
    pub name: &'static str,
    /// Where the build script left it, so the tests and `cargo run` need no bundle.
    pub built: Option<&'static str>,
}

impl Program {
    /// On macOS a helper sits next to the app, as the other sidecars do. On Linux the package puts it in the app's folder of
    /// `/usr/lib`, because a person never runs it. Only a debug build takes the one of the build script.
    fn path(&self) -> Option<PathBuf> {
        let installed = if cfg!(target_os = "linux") {
            PathBuf::from("/usr/lib/lazy-worker").join(self.name)
        } else {
            std::env::current_exe().ok()?.with_file_name(self.name)
        };
        match self.built {
            Some(built) if cfg!(debug_assertions) && (cfg!(target_os = "linux") || !installed.exists()) => Some(built.into()),
            _ => installed.exists().then_some(installed),
        }
    }
}

/// What a helper says and hears.
pub struct Protocol<A> {
    /// Reads the payload of an answer frame. An answer that does not parse ends the link.
    pub parse: fn(&[u8]) -> Option<A>,
    /// Whether the helper runs confined, when the answer is the one of a helper that loaded its models.
    pub ready: fn(&A) -> Option<bool>,
    /// The frame that asks the helper to end.
    pub quit: Vec<u8>,
}

pub struct Link<A: Send + 'static> {
    /// Frames, already encoded, for the writer thread. None once the link ends.
    requests: Option<mpsc::SyncSender<Vec<u8>>>,
    answers: mpsc::Receiver<A>,
    child: Child,
    quit: Vec<u8>,
    spent: bool,
}

/// Copies above the numbers that the helper gets, so no copy sits on one of them.
fn dup_above(file: &File, last: RawFd) -> io::Result<OwnedFd> {
    // SAFETY: duplicates a descriptor that the caller holds; the new one is close-on-exec and owned here.
    let copy = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD_CLOEXEC, last) };
    if copy < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `copy` is a fresh descriptor that nothing else owns.
    Ok(unsafe { OwnedFd::from_raw_fd(copy) })
}

impl<A: Send + 'static> Link<A> {
    /// Starts `program` with `files` as its descriptors, in that order, and waits up to `wait` until it loaded them.
    pub fn open(program: &Program, mode: Option<&str>, files: &[&File], wait: Duration, protocol: Protocol<A>) -> Result<Self, Code> {
        let path = program.path().ok_or(UNSUPPORTED)?;
        let last = FIRST_MODEL_FD + files.len() as RawFd;
        let held = files.iter().map(|file| dup_above(file, last)).collect::<Result<Vec<_>, _>>().map_err(|_| LOAD_FAILED)?;
        let sources: Vec<RawFd> = held.iter().map(AsRawFd::as_raw_fd).collect();
        let mut command = crate::spawn::command(path);
        command.args(mode).env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        // SAFETY: the closure makes system calls only. `dup2` gives each model its fixed number, without close-on-exec.
        unsafe {
            command.pre_exec(move || {
                for (index, source) in sources.iter().enumerate() {
                    if libc::dup2(*source, FIRST_MODEL_FD + index as RawFd) < 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        let child = command.spawn().map_err(|_| LOAD_FAILED)?;
        drop(held);
        let mut link = Self::new(child, protocol.parse, protocol.quit).map_err(|mut child| {
            let _ = child.kill();
            LOAD_FAILED
        })?;
        match link.first(wait).as_ref().and_then(protocol.ready) {
            Some(true) => Ok(link),
            Some(false) => Err(UNSAFE),
            None => Err(LOAD_FAILED),
        }
    }

    /// Takes the pipes of `child` (started with both piped).
    fn new(mut child: Child, parse: fn(&[u8]) -> Option<A>, quit: Vec<u8>) -> Result<Self, Child> {
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else { return Err(child) };
        let (requests, queued) = mpsc::sync_channel::<Vec<u8>>(1);
        thread::spawn(move || {
            let mut pipe: ChildStdin = stdin;
            // The end of the queue (the link ends) closes the pipe, which is how the helper learns to end.
            while let Ok(frame) = queued.recv() {
                if pipe.write_all(&frame).and_then(|()| pipe.flush()).is_err() {
                    return;
                }
            }
        });
        let (sender, answers) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some((kind, payload))) = read_frame(&mut reader) {
                let Some(answer) = (kind == ANSWER).then(|| parse(&payload)).flatten() else { return };
                if sender.send(answer).is_err() {
                    return;
                }
            }
        });
        Ok(Self { requests: Some(requests), answers, child, quit, spent: false })
    }

    /// The first answer of a helper that loads its models, which takes `wait` at most. A helper that is silent is killed.
    fn first(&mut self, wait: Duration) -> Option<A> {
        match self.answers.recv_timeout(wait) {
            Ok(answer) => Some(answer),
            Err(_) => {
                self.kill();
                None
            }
        }
    }

    /// Sends one request frame and waits `wait` for its answer. None when the helper does not answer in time, ends, or
    /// still holds the last request: the helper is then killed and the link is spent.
    pub fn ask(&mut self, frame: Vec<u8>, wait: Duration) -> Option<A> {
        if self.spent {
            return None;
        }
        // A writer that still holds the last frame means the helper stopped reading it.
        if self.requests.as_ref()?.try_send(frame).is_err() {
            self.kill();
            return None;
        }
        match self.answers.recv_timeout(wait) {
            Ok(answer) => Some(answer),
            Err(_) => {
                self.kill();
                None
            }
        }
    }

    fn kill(&mut self) {
        self.spent = true;
        self.requests = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Asks the helper to end, and kills it when it does not end in time. Its models and audio go with it.
    fn stop(&mut self) {
        if self.spent {
            return;
        }
        if let Some(requests) = self.requests.take() {
            let _ = requests.try_send(std::mem::take(&mut self.quit));
            // Dropping the queue ends the writer thread once it has written the quit frame.
        }
        let started = Instant::now();
        while started.elapsed() < END_WAIT {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                self.spent = true;
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        self.kill();
    }
}

impl<A: Send + 'static> Drop for Link<A> {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meetings_wire::write_frame;
    use std::process::Stdio;

    fn start(program: &str, args: &[&str]) -> Link<Vec<u8>> {
        let mut command = crate::spawn::command(program);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        Link::new(command.spawn().unwrap(), |payload| Some(payload.to_vec()), frame(1, b"quit")).unwrap_or_else(|_| panic!("no pipes"))
    }

    fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, kind, payload).unwrap();
        bytes
    }

    #[test]
    fn a_helper_that_answers_gets_its_answer_and_ends_when_asked() {
        // `cat` gives each frame back, so a frame of the answer kind is its own answer.
        let mut link = start("/bin/cat", &[]);
        assert_eq!(link.ask(frame(ANSWER, b"one"), Duration::from_secs(5)), Some(b"one".to_vec()));
        assert_eq!(link.ask(frame(ANSWER, b"two"), Duration::from_secs(5)), Some(b"two".to_vec()));
        link.stop();
        assert!(link.spent, "it ended");
    }

    #[test]
    fn a_helper_that_never_reads_cannot_block_the_caller() {
        // `sleep` never reads its input: a request of 2 MB fills the pipe and the write waits for ever.
        let mut link = start("/bin/sleep", &["600"]);
        let started = Instant::now();
        assert_eq!(link.ask(frame(1, &vec![0u8; 2 << 20]), Duration::from_millis(400)), None);
        assert!(started.elapsed() < Duration::from_secs(5), "the call returned after its wait: {:?}", started.elapsed());
        assert!(matches!(link.child.try_wait(), Ok(Some(_))), "the helper was killed");
        // The link is spent: a next request fails at once, and stopping it is harmless.
        let started = Instant::now();
        assert_eq!(link.ask(frame(1, b"x"), Duration::from_secs(60)), None);
        assert!(started.elapsed() < Duration::from_secs(1));
        link.stop();
    }

    #[test]
    fn a_second_request_while_the_writer_is_stuck_kills_the_helper_at_once() {
        let mut link = start("/bin/sleep", &["600"]);
        // Fills the pipe and the queue without waiting for an answer.
        let requests = link.requests.clone().unwrap();
        requests.send(vec![0u8; 2 << 20]).unwrap();
        requests.send(vec![0u8; 1024]).unwrap();
        let started = Instant::now();
        assert_eq!(link.ask(frame(1, b"x"), Duration::from_secs(60)), None);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(link.spent);
    }

    #[test]
    fn a_helper_that_is_silent_at_the_start_is_killed() {
        let mut link = start("/bin/sleep", &["600"]);
        assert_eq!(link.first(Duration::from_millis(200)), None);
        assert!(matches!(link.child.try_wait(), Ok(Some(_))));
    }
}
