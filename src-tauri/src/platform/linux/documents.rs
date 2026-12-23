//! The Linux adapter of `Documents`.

use crate::platform::{zip, BackupExclusion, Code, Documents, UNSUPPORTED};
use std::{fs, path::Path, sync::Arc};

pub fn adapter() -> Arc<dyn Documents> {
    Arc::new(Desktop)
}

struct Desktop;

impl Documents for Desktop {
    fn open(&self, _: &Path) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }

    fn reveal(&self, _: &Path) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }

    /// Linux checks no file for where it came from. A program that arrives cannot run until the person allows it, since a
    /// new file has no right to run.
    fn mark_from_elsewhere(&self, _: &Path) {}

    /// The kernel shares the blocks of the original where the disk can.
    fn fast_copy(&self, from: &Path, to: &Path) -> Result<(), Code> {
        fs::copy(from, to).map(|_| ()).map_err(|_| "copyFailed")
    }

    fn compress_folder(&self, folder: &Path, to: &Path) -> Result<(), Code> {
        zip::folder(folder, to).map_err(|_| "compressFailed")
    }

    /// Ubuntu backs up only what the person chose, with no mark that keeps a folder out.
    fn exclude_from_backup(&self, _: &Path) -> BackupExclusion {
        BackupExclusion::Unsupported
    }
}
