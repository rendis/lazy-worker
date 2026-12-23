//! Files as the person sees them: open, show, mark, copy, compress, and keep out of backups.

use super::Code;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupExclusion {
    Excluded,
    Failed,
    /// This system has no backup to leave it out of.
    Unsupported,
}

/// Every path here is absolute.
pub trait Documents: Send + Sync {
    /// Opens the file in its default application.
    fn open(&self, file: &Path) -> Result<(), Code>;
    /// Shows the file in the file manager.
    fn reveal(&self, file: &Path) -> Result<(), Code>;
    /// Marks a file that came from another device, so the system checks it before it runs.
    fn mark_from_elsewhere(&self, file: &Path);
    /// Copies a file, as a clone where the disk can make one.
    fn fast_copy(&self, from: &Path, to: &Path) -> Result<(), Code>;
    fn compress_folder(&self, folder: &Path, zip: &Path) -> Result<(), Code>;
    fn exclude_from_backup(&self, folder: &Path) -> BackupExclusion;
    /// The places under `home` that this system closes behind a question the first time an app reads them.
    fn guarded_places(&self, _home: &Path) -> Vec<PathBuf> {
        Vec::new()
    }
    /// The disks that it closes the same way.
    fn guarded_disks(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}
