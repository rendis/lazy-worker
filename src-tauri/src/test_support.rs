//! What every test shares.

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        OnceLock,
    },
    time::Duration,
};

/// How long a test waits for something that must come, at most. It is far above the time the work takes on a loaded
/// Mac, so it never decides a result: it only turns a hang into a failure that names what never came. A test whose
/// subject is time does not use it; it drives the time itself (an injected clock, a limit that cannot pass, or zero).
pub const WAIT_BOUND: Duration = Duration::from_secs(60);

/// The folder of this test process for its files: `<temp>/lwt/<pid>`, short because a socket path on macOS holds at
/// most 104 bytes. Every test makes its folders here,
/// never at the top of the system's temporary folder. The first call removes the folders of test processes that ended,
/// so what a run leaves, even one that was killed, goes with the next run and never piles up.
pub fn temp_root() -> PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let base = std::env::temp_dir().join("lwt");
        if let Ok(entries) = std::fs::read_dir(&base) {
            for entry in entries.flatten() {
                let ended = entry.file_name().to_str().and_then(|name| name.parse::<i32>().ok()).is_some_and(|pid| !crate::platform::process_exists(pid));
                if ended {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
        let root = base.join(std::process::id().to_string());
        std::fs::create_dir_all(&root).expect("the test folder");
        root
    })
    .clone()
}

/// A path in the folder of this test process that no other test of it gets: `<label>-<n>`, with a counter of the
/// process. Never a time: the clock of macOS counts microseconds, and two tests that start in the same one would share
/// a folder, and the first to end would delete it under the other.
pub fn fresh_path(label: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    temp_root().join(format!("{label}-{}", COUNTER.fetch_add(1, Ordering::Relaxed)))
}
