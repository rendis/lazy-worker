use super::Calls;
use crate::platform::{self, Code, HostedShell, LocalStream, ShellControl};
use std::{
    io::{Read, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

/// A shell that prints what is typed in upper case, and exits with 7 at a line `exit`.
#[derive(Default)]
pub struct ShellHost {
    pub sizes: Arc<Calls<(u16, u16)>>,
    pub ended: Arc<AtomicBool>,
}

struct Control {
    sizes: Arc<Calls<(u16, u16)>>,
    ended: Arc<AtomicBool>,
    exited: Arc<AtomicBool>,
    terminal: LocalStream,
}

impl platform::ShellHost for ShellHost {
    fn open(&self, rows: u16, cols: u16) -> Result<HostedShell, Code> {
        self.sizes.push((rows, cols));
        let pair = || LocalStream::pair().map_err(|_| "shellUnavailable");
        let ((keys, mut typed), (screen, mut shown)) = (pair()?, pair()?);
        let terminal = shown.try_clone().map_err(|_| "shellUnavailable")?;
        let exited = Arc::new(AtomicBool::new(false));
        let done = exited.clone();
        std::thread::spawn(move || {
            let (mut all, mut chunk) = (Vec::new(), [0u8; 256]);
            while let Ok(count @ 1..) = typed.read(&mut chunk) {
                all.extend_from_slice(&chunk[..count]);
                if shown.write_all(&chunk[..count].to_ascii_uppercase()).is_err() || all.ends_with(b"exit\r") {
                    break;
                }
            }
            done.store(true, Ordering::SeqCst);
        });
        let control = Control { sizes: self.sizes.clone(), ended: self.ended.clone(), exited, terminal };
        Ok(HostedShell { keys: Box::new(keys), screen: Box::new(screen), control: Arc::new(control) })
    }
}

impl ShellControl for Control {
    fn resize(&self, rows: u16, cols: u16) {
        self.sizes.push((rows, cols));
    }

    fn exited(&self, wait: Duration) -> Option<i32> {
        if !self.exited.load(Ordering::SeqCst) {
            std::thread::sleep(wait);
        }
        self.exited.load(Ordering::SeqCst).then_some(7)
    }

    fn end(&self) {
        self.ended.store(true, Ordering::SeqCst);
        platform::end_local(&self.terminal);
    }
}
