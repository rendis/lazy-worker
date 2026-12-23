//! The Linux adapter of `Terminal`: a private script (`unix::scripts`) in the terminal that the person chose, which
//! `xdg-terminal-exec` finds.

use super::child::launch;
use crate::platform::{
    unix::scripts::{person_text, text, write, FAILED},
    Code, Run, Setup, Terminal,
};
use gtk::glib;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

pub fn adapter() -> Arc<dyn Terminal> {
    Arc::new(Scripts)
}

struct Scripts;

/// The runtime folder of the session belongs to the person alone, and it empties when they log out.
fn folder() -> PathBuf {
    glib::user_runtime_dir().join("lazy-worker-terminal")
}

fn show(script: &Path) -> Result<(), Code> {
    launch(crate::spawn::command("xdg-terminal-exec").arg(script)).map_err(|_| {
        let _ = fs::remove_file(script);
        FAILED
    })
}

impl Terminal for Scripts {
    fn open(&self, title: &str, run: &Run, setup: Setup) -> Result<(), Code> {
        show(&write(&folder(), title, |script| text(script, run, setup))?)
    }

    fn open_line(&self, title: &str, line: &str) -> Result<(), Code> {
        show(&write(&folder(), title, |script| person_text(script, line))?)
    }
}
