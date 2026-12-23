//! The macOS adapter of `Terminal`: a private `.command` script (`unix::scripts`) that the default terminal opens.

use crate::platform::{
    unix::scripts::{person_text, text, write, FAILED},
    Code, Run, Setup, Terminal,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};

pub fn adapter() -> Arc<dyn Terminal> {
    Arc::new(Scripts)
}

struct Scripts;

/// The temporary folder of macOS belongs to the user alone.
fn folder() -> PathBuf {
    std::env::temp_dir().join("lazy-worker-terminal")
}

/// Opens the script with `app`, or with the app that macOS uses for `.command` files, which is the default terminal.
fn show(script: &Path, app: Option<&str>) -> Result<(), Code> {
    let mut command = crate::spawn::command("/usr/bin/open");
    if let Some(app) = app {
        command.args(["-a", app]);
    }
    match command.arg(script).stdin(Stdio::null()).status() {
        Ok(status) if status.success() => Ok(()),
        _ => {
            let _ = fs::remove_file(script);
            Err(FAILED)
        }
    }
}

impl Terminal for Scripts {
    fn open(&self, title: &str, run: &Run, setup: Setup) -> Result<(), Code> {
        let script = write(&folder(), title, |script| text(script, run, setup))?;
        show(&script, (setup == Setup::Person).then_some("Terminal"))
    }

    fn open_line(&self, title: &str, line: &str) -> Result<(), Code> {
        // `open` starts an app by itself. Any other line needs a terminal to show its interface.
        if line.starts_with("open ") {
            let opened = crate::spawn::command("/bin/sh").args(["-c", line]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
            return opened.is_ok_and(|status| status.success()).then_some(()).ok_or(FAILED);
        }
        let script = write(&folder(), title, |script| person_text(script, line))?;
        show(&script, Some("Terminal"))
    }
}
