//! Numbers to tune Meetings with, kept only by a copy that is not a release (a local build or Lazy Worker Dev):
//! `meetings-diagnostics.log` in the app's folder, 0600. A line holds a time, a kind and numbers: how much each voice
//! sounds like the person's print, how long a chunk waited and how long the model took, and why a shared screen was kept or dropped (status words, counts, reason codes). Never a word, a name, a
//! sound or an embedding of a meeting, and a release writes nothing at all.

use std::{
    fs::File,
    io::{Seek, SeekFrom, Write},
    path::Path,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

const FILE_NAME: &str = "meetings-diagnostics.log";
/// The file starts again past this size, so a long test never fills the disk.
const MAX_BYTES: u64 = 4 * 1024 * 1024;

static FILE: OnceLock<Mutex<File>> = OnceLock::new();

/// Starts the file in the app's folder when this copy is not a release. Once per process.
pub fn start(directory: &Path) {
    if crate::platform::released() {
        return;
    }
    let path = directory.join(FILE_NAME);
    let Ok(file) = crate::platform::open_private(&path, false) else { return };
    let long = file.metadata().map(|meta| meta.len() > MAX_BYTES).unwrap_or(false);
    if long {
        let _ = file.set_len(0);
    }
    let _ = FILE.set(Mutex::new(file));
}

/// Appends one line. Only numbers and fixed words: the caller never passes content of a meeting.
pub fn note(line: std::fmt::Arguments) {
    let Some(file) = FILE.get() else { return };
    let Ok(mut file) = file.lock() else { return };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_millis()).unwrap_or(0);
    let _ = file.seek(SeekFrom::End(0));
    let _ = writeln!(file, "{now} {line}");
}
