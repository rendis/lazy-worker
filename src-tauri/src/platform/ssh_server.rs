//! The SSH server of this device, which other devices log in to.

use super::Code;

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
    /// True when the server of this device accepts that text.
    pub settings_accepted: bool,
}

pub trait SshServer: Send + Sync {
    /// It starts processes, so call it off the main thread.
    fn status(&self) -> RemoteLoginFacts;
    /// Turns the server on for this user with our settings, after one administrator prompt. Settings of an older version
    /// become the ones of this one. The server may need a moment more to listen.
    fn enable(&self) -> Result<(), Code>;
    /// Turns the server off, and keeps it off, after one administrator prompt.
    fn disable(&self) -> Result<(), Code>;
    /// Whether our settings in the server make it say which key each login used.
    fn names_accepted_key(&self) -> bool;
}
