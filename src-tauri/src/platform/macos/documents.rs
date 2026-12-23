//! The macOS adapter of `Documents`: Launch Services through `open`, and the tools of the system for the rest.

use crate::platform::{BackupExclusion, Code, Documents};
use std::{ffi::OsStr, fs, os::unix::ffi::OsStrExt, path::{Path, PathBuf}, process::Stdio, sync::Arc};

/// The extended attribute that marks a sticky Time Machine exclusion.
const EXCLUDE_ATTRIBUTE: &str = "com.apple.metadata:com_apple_backup_excludeItem";

/// Gives a folder the mark that `exclude_from_backup` looks for, without `tmutil`.
#[cfg(test)]
pub fn mark_out_of_backup(folder: &Path) {
    assert!(run("/usr/bin/xattr", &["-w".as_ref(), EXCLUDE_ATTRIBUTE.as_ref(), "com.apple.backupd".as_ref(), folder.as_os_str()]));
}

pub fn adapter() -> Arc<dyn Documents> {
    Arc::new(Mac)
}

struct Mac;

/// Runs a tool of the system with no input and no output. Each path given to one is absolute, so it never reads as an option.
fn run(program: &str, args: &[&OsStr]) -> bool {
    crate::spawn::command(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

impl Documents for Mac {
    fn open(&self, file: &Path) -> Result<(), Code> {
        if run("/usr/bin/open", &[file.as_os_str()]) { Ok(()) } else { Err("filesOpenFailed") }
    }

    fn reveal(&self, file: &Path) -> Result<(), Code> {
        if run("/usr/bin/open", &["-R".as_ref(), file.as_os_str()]) { Ok(()) } else { Err("filesOpenFailed") }
    }

    fn mark_from_elsewhere(&self, file: &Path) {
        let Ok(path) = std::ffi::CString::new(file.as_os_str().as_bytes()) else { return };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_secs());
        let value = format!("0081;{now:08x};Lazy Worker;");
        let name = c"com.apple.quarantine";
        // SAFETY: both strings end with NUL and live for the call, and the value is `len` bytes.
        unsafe {
            libc::setxattr(path.as_ptr(), name.as_ptr(), value.as_ptr().cast(), value.len(), 0, 0);
        }
    }

    /// A copy that shares the blocks of the original on APFS, or a plain copy elsewhere.
    fn fast_copy(&self, from: &Path, to: &Path) -> Result<(), Code> {
        if run("/bin/cp", &["-c".as_ref(), from.as_os_str(), to.as_os_str()]) {
            return Ok(());
        }
        let _ = fs::remove_file(to);
        fs::copy(from, to).map(|_| ()).map_err(|_| "copyFailed")
    }

    fn compress_folder(&self, folder: &Path, zip: &Path) -> Result<(), Code> {
        let done = run("/usr/bin/ditto", &["-c".as_ref(), "-k".as_ref(), "--keepParent".as_ref(), folder.as_os_str(), zip.as_os_str()]);
        if done { Ok(()) } else { Err("compressFailed") }
    }

    /// Sets the sticky Time Machine exclusion, which needs no root. `tmutil` can take ten seconds, so a folder that already
    /// has the mark is not sent to it again.
    fn exclude_from_backup(&self, folder: &Path) -> BackupExclusion {
        let done = run("/usr/bin/xattr", &["-p".as_ref(), EXCLUDE_ATTRIBUTE.as_ref(), folder.as_os_str()])
            || run("/usr/bin/tmutil", &["addexclusion".as_ref(), folder.as_os_str()]);
        if done { BackupExclusion::Excluded } else { BackupExclusion::Failed }
    }

    /// The last one is iCloud Drive.
    fn guarded_places(&self, home: &Path) -> Vec<PathBuf> {
        ["Desktop", "Documents", "Downloads", "Library/Mobile Documents"].map(|name| home.join(name)).to_vec()
    }

    /// The disks mounted under `/Volumes`, not counting the one that holds the system.
    fn guarded_disks(&self) -> Vec<PathBuf> {
        let mut disks: Vec<PathBuf> = std::fs::read_dir("/Volumes")
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|item| item.path())
            .filter(|path| std::fs::canonicalize(path).is_ok_and(|real| real != Path::new("/")))
            .collect();
        disks.sort();
        disks
    }
}
