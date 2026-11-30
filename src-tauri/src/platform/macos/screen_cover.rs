//! The macOS adapter of `ScreenCover`: the Activity helper's `--monitor-presentation` mode (`native/Presentation.swift`),
//! which reads the Control Center menu extra "Screen Recording is in use" through Accessibility (p5) and the sharing
//! bars of the browsers. It prints `hidden` and `visible`. It never prompts: without the permission it stays idle.
//! The lines "own" and "free" on its standard input say that this app captures the screen itself, so the item (which
//! cannot say who captures) is ignored meanwhile. Closing its standard input ends it.

use crate::platform::{
    screen_cover::{Cover, Report, ScreenCover, Watching},
    Code,
};
use std::{
    io::{BufRead, BufReader, Write},
    process::{ChildStdin, Stdio},
    sync::{Arc, Mutex},
    thread,
};

const FAILED: Code = "screenCoverFailed";

pub fn adapter() -> Arc<dyn ScreenCover> {
    Arc::new(Helper)
}

struct Helper;

/// The helper ends when this drops and its standard input closes.
struct Running {
    input: Mutex<ChildStdin>,
}

impl Watching for Running {
    fn own_capture(&self, on: bool) {
        if let Ok(mut input) = self.input.lock() {
            let _ = input.write_all(if on { b"own\n" } else { b"free\n" }).and_then(|()| input.flush());
        }
    }
}

impl ScreenCover for Helper {
    fn watch(&self, mut report: Report) -> Result<Box<dyn Watching>, Code> {
        let mut child = crate::activity::helper_command()
            .map_err(|_| FAILED)?
            .arg("--monitor-presentation")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| FAILED)?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(FAILED);
        };
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                match line.as_str() {
                    "hidden" => report(Some(Cover::Covered)),
                    "visible" => report(Some(Cover::Clear)),
                    _ => {}
                }
            }
            report(None);
            let _ = child.wait();
        });
        Ok(Box::new(Running { input: Mutex::new(input) }))
    }
}
