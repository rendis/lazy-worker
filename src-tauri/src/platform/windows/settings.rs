//! The Windows adapter of `SystemSettings`: the Settings app at a fixed `ms-settings:` address for each pane. The
//! address is never built from input. A pane of a permission that Windows does not have answers `unsupported`.

use crate::platform::{Code, Pane, SystemSettings, UNSUPPORTED};
use std::sync::Arc;

const FAILED: Code = "privacySettingsFailed";

pub fn adapter() -> Arc<dyn SystemSettings> {
    Arc::new(Open)
}

struct Open;

/// The address of a pane, from Microsoft's list of `ms-settings:` addresses.
fn address(pane: Pane) -> Option<&'static str> {
    match pane {
        Pane::Notifications => Some("ms-settings:notifications"),
        Pane::Microphone => Some("ms-settings:privacy-microphone"),
        Pane::RemoteLogin
        | Pane::ScreenSharing
        | Pane::FullDiskAccess
        | Pane::Accessibility
        | Pane::ScreenRecording
        | Pane::LocalNetwork
        | Pane::SystemAudio => None,
    }
}

impl SystemSettings for Open {
    fn open(&self, pane: Pane) -> Result<(), Code> {
        super::shell::open(address(pane).ok_or(UNSUPPORTED)?).then_some(()).ok_or(FAILED)
    }
}
