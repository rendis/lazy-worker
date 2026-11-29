use crate::platform;
use std::path::PathBuf;

/// An installation at the paths the test sets.
pub struct Install {
    pub program: Option<PathBuf>,
    pub identifier: String,
    pub root: Option<PathBuf>,
}

impl Default for Install {
    fn default() -> Self {
        Self { program: None, identifier: "test.lazyworker".into(), root: None }
    }
}

impl platform::Install for Install {
    fn own_program(&self) -> Option<PathBuf> {
        self.program.clone()
    }

    fn identifier(&self) -> String {
        self.identifier.clone()
    }

    fn install_root(&self) -> Option<PathBuf> {
        self.root.clone()
    }
}
