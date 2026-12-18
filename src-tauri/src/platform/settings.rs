//! Opening the system settings at the place where a permission or a service lives.

use super::Code;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    RemoteLogin,
    ScreenSharing,
    FullDiskAccess,
    Notifications,
    Accessibility,
    /// Where the person allows this program to use the microphone.
    Microphone,
    /// Where the person allows this program to record the screen (and read the windows of other programs).
    ScreenRecording,
    /// Where the person allows this program to find the devices of the local network.
    LocalNetwork,
}

pub trait SystemSettings: Send + Sync {
    fn open(&self, pane: Pane) -> Result<(), Code>;
}
