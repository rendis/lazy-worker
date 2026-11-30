//! The macOS adapter of `ScreenCover`: the Activity helper's `--monitor-presentation` mode (`native/Presentation.swift`),
//! which reads the Control Center menu extra "Screen Recording is in use" through Accessibility (p5) and the sharing
//! bars of the browsers. It prints `hidden` and `visible`. It never prompts: without the permission it stays idle.
//! Closing its standard input ends it.

use crate::platform::{
    screen_cover::{Cover, Report, ScreenCover, Watching},
    Code,
};
use std::{
    io::{BufRead, BufReader},
    process::{ChildStdin, Stdio},
    sync::Arc,
    thread,
};

const FAILED: Code = "screenCoverFailed";

pub fn adapter() -> Arc<dyn ScreenCover> {
    Arc::new(Helper)
}

struct Helper;

/// The helper ends when this drops and its standard input closes.
struct Running {
    _input: ChildStdin,
}

impl Watching for Running {}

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
        Ok(Box::new(Running { _input: input }))
    }
}
