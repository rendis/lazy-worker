//! The screen sharing service of the system, and its viewer.

use super::Code;
use serde::Serialize;

/// Where the service listens on a device (RFB). Only the relay of a stream reaches it, on the loopback.
pub const SCREEN_PORT: u16 = 5900;

/// The state of the service on a device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenState {
    /// True while the service listens for connections.
    pub on: bool,
    /// Whether the system lets this user in. Nothing when it could not be read.
    pub user_allowed: Option<bool>,
}

pub trait ScreenSharing: Send + Sync {
    /// It can start a process, so call it off the main thread.
    fn status(&self) -> ScreenState;
    /// Turns the service on for this user. Only the person at this device can allow it. The service may need a moment
    /// more to listen.
    fn enable(&self) -> Result<(), Code>;
    /// Opens the viewer of the system on a screen that listens on the loopback here, as `user` of the other device.
    fn open_viewer(&self, user: &str, port: u16) -> Result<(), Code>;
}
