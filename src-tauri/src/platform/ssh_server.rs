//! The SSH server of this device, for the person who runs the app, and its keys file.

use super::Code;
use std::path::{Path, PathBuf};

/// What the system says about logins over SSH to this user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RemoteLoginFacts {
    /// True while the server takes connections.
    pub on: bool,
    /// Whether the server takes a password. Nothing when it could not be read.
    pub password_login: Option<bool>,
    /// Whether the system lets this user in. Nothing when it could not be read.
    pub user_allowed: Option<bool>,
    /// True while our own settings are part of the server configuration.
    pub managed: bool,
    /// True while those settings hold the text of this version.
    pub managed_current: bool,
    /// True when every check of SSH protection passed.
    pub protected: bool,
}

pub trait SshServer: Send + Sync {
    fn status(&self) -> RemoteLoginFacts;
    /// Turns the server on for this user with our settings, after one administrator prompt.
    fn enable(&self) -> Result<RemoteLoginFacts, Code>;
    fn allow_password_login(&self) -> Result<RemoteLoginFacts, Code>;
    /// Where the server reads the keys of this user.
    fn keys_file(&self) -> Result<PathBuf, Code>;
    /// Checks the owner and mode that the server demands of the keys file and its folders.
    fn keys_file_trusted(&self, path: &Path) -> Result<(), Code>;
    /// The forced command of a keys line that runs `helper` with `args`, quoted as the server needs.
    fn helper_command(&self, helper: &Path, args: &[&str]) -> Result<String, Code>;
}
