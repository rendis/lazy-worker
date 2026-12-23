//! Seeing and controlling the screen of a device: its service, or our own where the system has none, and the viewer.

use super::{Code, Duplex};
use serde::Serialize;
use std::net::SocketAddr;

/// The state of the screen of a device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenState {
    /// True while other devices can open it.
    pub on: bool,
    /// Whether the system lets this user in. Nothing when it could not be read.
    pub user_allowed: Option<bool>,
    /// The switch is ours (`ScreenSharing::disable`), and not in the settings of the system.
    pub ours: bool,
}

/// What answers a device that opens the screen (RFB).
pub enum ScreenHost {
    /// The service of the system, on the loopback. It asks for the account of the person.
    Service(SocketAddr),
    /// Ours, which listens nowhere: it speaks on the stream of the link. Some viewers refuse a screen without a password,
    /// so it has one, which goes to the other device over the link and is never shown.
    Own { password: String, serve: Box<dyn FnOnce(Duplex) + Send> },
}

/// The screen of another device, for the viewer here.
pub struct SeenScreen<'a> {
    /// What the person calls the device.
    pub name: &'a str,
    /// The account there, which a screen of the system asks for.
    pub user: &'a str,
    /// What the screen gave, if it is one of ours.
    pub password: Option<&'a str>,
    pub port: u16,
}

pub trait ScreenSharing: Send + Sync {
    /// It can start a process, so call it off the main thread.
    fn status(&self) -> ScreenState;
    /// Turns it on for this user. Only the person at this device can allow it. A service may need a moment more to listen.
    fn enable(&self) -> Result<(), Code>;
    /// Turns it off, and ends the screens that are open. A system that keeps the switch in its settings does not have it.
    fn disable(&self) -> Result<(), Code> {
        Err(super::UNSUPPORTED)
    }
    /// What answers one more connection to the screen.
    fn host(&self) -> Result<ScreenHost, Code>;
    /// Opens the viewer of the system on a screen that listens on the loopback here.
    fn open_viewer(&self, seen: &SeenScreen<'_>) -> Result<(), Code>;
}
