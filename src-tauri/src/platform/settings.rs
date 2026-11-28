//! Opening the system settings at the place where a permission or a service lives.

use super::Code;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    RemoteLogin,
    ScreenSharing,
    FullDiskAccess,
    Notifications,
    Accessibility,
}

pub trait SystemSettings: Send + Sync {
    fn open(&self, pane: Pane) -> Result<(), Code>;
}
