//! How this copy of the app is installed.

use std::path::PathBuf;

pub trait Install: Send + Sync {
    /// The program this process runs.
    fn own_program(&self) -> Option<PathBuf>;
    /// The identifier of the installed app. A test build has its own.
    fn identifier(&self) -> String;
    /// The folder that holds the whole installed app.
    fn install_root(&self) -> Option<PathBuf>;
}
