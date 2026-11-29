//! The screen sharing service of the system, and its viewer.

use super::Code;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScreenState {
    /// True while the service listens for connections.
    pub on: bool,
    /// Whether the system lets this user in. Nothing when it could not be read.
    pub user_allowed: Option<bool>,
}

pub trait ScreenSharing: Send + Sync {
    fn status(&self) -> ScreenState;
    /// Only the person at this device turns it on.
    fn enable(&self) -> Result<ScreenState, Code>;
    /// Opens the system viewer on a validated host and port.
    fn open_viewer(&self, host: &str, port: u16) -> Result<(), Code>;
}
