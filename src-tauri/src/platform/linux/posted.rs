//! When Lazy Worker last sent an input to this desktop, for every program of it: a mirror gives way to the person at the
//! device, and the input that another mirror or Keep active sends is not theirs. The desktop counts both alike.

use super::IDENTIFIER;
use std::{
    fs::{File, OpenOptions},
    path::PathBuf,
    sync::OnceLock,
    time::{Duration, SystemTime},
};

fn path() -> Option<PathBuf> {
    // The folder of the session, which only the person can read and which goes when they sign out.
    std::env::var_os("XDG_RUNTIME_DIR").map(|folder| PathBuf::from(folder).join(format!("{IDENTIFIER}.posted")))
}

/// Says that an input went now. The time of a file is enough, and costs one call.
pub fn mark() {
    static KEPT: OnceLock<Option<File>> = OnceLock::new();
    let file = KEPT.get_or_init(|| OpenOptions::new().create(true).truncate(false).write(true).open(path()?).ok());
    if let Some(file) = file {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// How long ago the last one went.
pub fn age() -> Option<Duration> {
    let at = std::fs::metadata(path()?).ok()?.modified().ok()?;
    Some(SystemTime::now().duration_since(at).unwrap_or_default())
}
