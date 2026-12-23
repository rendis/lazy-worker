use super::Calls;
use crate::platform::{self, Code, MirrorPermission, MirrorProcess, MirrorSession, MirrorSize, MirrorStatus, MIRROR_NOT_ALLOWED};
use std::{
    io::{self, Read, Write},
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
};

/// The one application that the fake counts as a terminal.
pub const TERMINAL: &str = "com.example.terminal";

/// A mirror with no program behind it: a session gives the bytes of `frames` and keeps what it is sent in `sent`.
pub struct AppMirror {
    pub status: Mutex<MirrorStatus>,
    pub frames: Mutex<Vec<u8>>,
    pub sent: Arc<Mutex<Vec<u8>>>,
    /// Why a session that gives no bytes ended, as the program's exit code says it.
    pub exit: Mutex<Result<(), Code>>,
    /// When it is set, a session gives its bytes and then waits for its end (`MirrorProcess::end`) instead of ending.
    pub hold: Mutex<bool>,
    /// A refusal that `share` gives before it starts anything.
    pub refusal: Mutex<Option<Code>>,
    pub shared: Calls<(String, MirrorSize)>,
    pub shown: Calls<String>,
    pub requested: Calls<MirrorPermission>,
    /// The sessions that were ended, by `MirrorProcess::end`.
    pub ended: Arc<Mutex<u32>>,
}

impl Default for AppMirror {
    fn default() -> Self {
        Self {
            status: Mutex::new(MirrorStatus { supported: true, screen_recording: true, accessibility: true, sign_out: false }),
            frames: Mutex::default(),
            sent: Arc::default(),
            exit: Mutex::new(Ok(())),
            hold: Mutex::new(false),
            refusal: Mutex::new(None),
            shared: Calls::default(),
            shown: Calls::default(),
            requested: Calls::default(),
            ended: Arc::default(),
        }
    }
}

struct Sent(Arc<Mutex<Vec<u8>>>);

impl Write for Sent {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The bytes of a session, then the end, or a wait for `Ended::end` when the session is held.
struct Output {
    frames: io::Cursor<Vec<u8>>,
    waiting: Option<Receiver<()>>,
}

impl Read for Output {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.frames.read(buffer)?;
        if read == 0 {
            if let Some(waiting) = self.waiting.take() {
                // The sender drops when the session ends.
                let _ = waiting.recv();
            }
        }
        Ok(read)
    }
}

struct Ended {
    exit: Result<(), Code>,
    hold: Option<Sender<()>>,
    count: Arc<Mutex<u32>>,
}

impl MirrorProcess for Ended {
    fn end(&mut self) {
        if self.hold.take().is_some() {
            *self.count.lock().unwrap() += 1;
        }
    }

    fn wait(&mut self) -> Result<(), Code> {
        self.exit
    }
}

impl AppMirror {
    fn session(&self) -> MirrorSession {
        let (hold, waiting) = if *self.hold.lock().unwrap() {
            let (sender, receiver) = mpsc::channel();
            (Some(sender), Some(receiver))
        } else {
            (None, None)
        };
        let output = Output { frames: io::Cursor::new(self.frames.lock().unwrap().clone()), waiting };
        let process = Ended { exit: *self.exit.lock().unwrap(), hold, count: self.ended.clone() };
        MirrorSession { input: Box::new(Sent(self.sent.clone())), output: Box::new(output), process: Box::new(process) }
    }
}

impl platform::AppMirror for AppMirror {
    fn status(&self) -> MirrorStatus {
        *self.status.lock().unwrap()
    }

    fn request(&self, permission: MirrorPermission) -> MirrorStatus {
        self.requested.push(permission);
        self.status()
    }

    fn share(&self, bundle_id: &str, _: &std::path::Path, size: MirrorSize) -> Result<MirrorSession, Code> {
        if let Some(code) = *self.refusal.lock().unwrap() {
            return Err(code);
        }
        if !self.status().ready() {
            return Err(MIRROR_NOT_ALLOWED);
        }
        self.shared.push((bundle_id.to_owned(), size));
        Ok(self.session())
    }

    fn show(&self, title: &str, _: platform::MirrorWords) -> Result<MirrorSession, Code> {
        self.shown.push(title.to_owned());
        Ok(self.session())
    }

    fn runs_commands(&self, bundle_id: &str) -> bool {
        bundle_id == TERMINAL
    }

    fn badges(&self) -> std::collections::HashMap<String, String> {
        Default::default()
    }
}
