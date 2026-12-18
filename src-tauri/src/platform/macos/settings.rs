//! The macOS adapter of `SystemSettings`: System Settings through `/usr/bin/open`, at a fixed address for each pane.
//! The address is never built from input, so a request cannot open anything else.

use crate::platform::{Code, Pane, SystemSettings};
use std::{process::Stdio, sync::Arc};

const FAILED: Code = "privacySettingsFailed";

pub fn adapter() -> Arc<dyn SystemSettings> {
    Arc::new(Open)
}

struct Open;

/// The address of a pane. macOS has no public list of anchors; one it does not know still opens the app.
fn address(pane: Pane) -> &'static str {
    match pane {
        Pane::RemoteLogin => "x-apple.systempreferences:com.apple.preferences.sharing?Services_RemoteLogin",
        Pane::ScreenSharing => "x-apple.systempreferences:com.apple.preferences.sharing?Services_ScreenSharing",
        Pane::FullDiskAccess => "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles",
        Pane::Notifications => "x-apple.systempreferences:com.apple.preference.notifications",
        Pane::Accessibility => "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
        Pane::Microphone => "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
        Pane::ScreenRecording => "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
        Pane::LocalNetwork => "x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork",
    }
}

impl SystemSettings for Open {
    fn open(&self, pane: Pane) -> Result<(), Code> {
        let opened = crate::spawn::command("/usr/bin/open").arg(address(pane)).stdin(Stdio::null()).status().is_ok_and(|status| status.success());
        if opened { Ok(()) } else { Err(FAILED) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pane_has_a_fixed_system_settings_address() {
        for pane in [Pane::RemoteLogin, Pane::ScreenSharing, Pane::FullDiskAccess, Pane::Notifications, Pane::Accessibility, Pane::Microphone, Pane::ScreenRecording, Pane::LocalNetwork] {
            assert!(address(pane).starts_with("x-apple.systempreferences:com.apple.preference"));
        }
        assert!(address(Pane::Microphone).ends_with("Privacy_Microphone") && address(Pane::ScreenRecording).ends_with("Privacy_ScreenCapture"));
    }
}
