use super::Calls;
use crate::platform::{self, BackupExclusion, Code};
use std::path::{Path, PathBuf};

/// One call to the fake documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Document {
    Open(PathBuf),
    Reveal(PathBuf),
    Marked(PathBuf),
    Copied(PathBuf, PathBuf),
    Compressed(PathBuf, PathBuf),
    Excluded(PathBuf),
}

/// Records each call. A copy is a real copy, so the test can read the result.
#[derive(Default)]
pub struct Documents {
    pub calls: Calls<Document>,
    /// What `startup_places` answers, under the home it gets.
    pub startup: Vec<PathBuf>,
}

impl platform::Documents for Documents {
    fn open(&self, file: &Path) -> Result<(), Code> {
        self.calls.push(Document::Open(file.to_owned()));
        Ok(())
    }

    fn reveal(&self, file: &Path) -> Result<(), Code> {
        self.calls.push(Document::Reveal(file.to_owned()));
        Ok(())
    }

    fn mark_from_elsewhere(&self, file: &Path) {
        self.calls.push(Document::Marked(file.to_owned()));
    }

    fn fast_copy(&self, from: &Path, to: &Path) -> Result<(), Code> {
        self.calls.push(Document::Copied(from.to_owned(), to.to_owned()));
        std::fs::copy(from, to).map(|_| ()).map_err(|_| "fakeCopyFailed")
    }

    fn compress_folder(&self, folder: &Path, zip: &Path) -> Result<(), Code> {
        self.calls.push(Document::Compressed(folder.to_owned(), zip.to_owned()));
        Ok(())
    }

    fn exclude_from_backup(&self, folder: &Path) -> BackupExclusion {
        self.calls.push(Document::Excluded(folder.to_owned()));
        BackupExclusion::Excluded
    }

    fn startup_places(&self, home: &Path) -> Vec<PathBuf> {
        self.startup.iter().map(|place| home.join(place)).collect()
    }
}
