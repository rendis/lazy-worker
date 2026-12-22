//! The macOS adapter of `SystemSettings`: System Settings through `/usr/bin/open`, at a fixed address for each pane.
//! The address is never built from input, so a request cannot open anything else.
//!
//! A pane where the person turns on a permission of this app also gets the guide beside System Settings: a floating
//! panel of the activity helper (`native/SettingsGuide.swift`) that says what to turn on and, where the list takes
//! apps, shows Lazy Worker to drag into it. One guide at a time: a new one ends the one before.

use crate::platform::{Code, Pane, SystemSettings};
use std::{
    process::{Child, Stdio},
    sync::{Arc, Mutex},
};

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
        Pane::SystemAudio => "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture",
    }
}

/// The guide of a pane, as the helper knows it, for the panes where the person turns on a permission of this app.
fn guide(pane: Pane) -> Option<&'static str> {
    match pane {
        Pane::Accessibility => Some("accessibility"),
        Pane::ScreenRecording => Some("screen"),
        Pane::FullDiskAccess => Some("fullDisk"),
        Pane::Microphone => Some("microphone"),
        Pane::Notifications => Some("notifications"),
        Pane::SystemAudio => Some("systemAudio"),
        Pane::RemoteLogin | Pane::ScreenSharing | Pane::LocalNetwork => None,
    }
}

/// The guide on screen now, ended when another one starts.
static GUIDE: Mutex<Option<Child>> = Mutex::new(None);

/// Shows the guide of a pane beside System Settings. A guide that cannot start leaves the pane open as it is.
fn show_guide(kind: &'static str) {
    let spanish = crate::preferences::speaks_spanish(crate::preferences::language_now());
    let Ok(mut current) = GUIDE.lock() else { return };
    if let Some(mut child) = current.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let started = crate::activity::helper_command().and_then(|mut command| {
        command
            .args(["--settings-guide", kind, if spanish { "es" } else { "en" }])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    });
    if let Ok(child) = started {
        *current = Some(child);
    }
}

/// The Notifications pane at one app. It holds the bundle identifier and nothing else.
fn notifications_at(identifier: &str) -> Option<String> {
    let valid = !identifier.is_empty()
        && identifier.len() <= 255
        && identifier
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'));
    valid.then(|| format!("{}?id={identifier}", address(Pane::Notifications)))
}

impl SystemSettings for Open {
    fn open(&self, pane: Pane) -> Result<(), Code> {
        let at_app = (pane == Pane::Notifications).then(|| super::installed_identifier().and_then(|id| notifications_at(&id))).flatten();
        let address = at_app.unwrap_or_else(|| address(pane).to_owned());
        let opened = crate::spawn::command("/usr/bin/open").arg(address).stdin(Stdio::null()).status().is_ok_and(|status| status.success());
        if !opened {
            return Err(FAILED);
        }
        if let Some(kind) = guide(pane) {
            show_guide(kind);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pane_has_a_fixed_system_settings_address() {
        for pane in [Pane::RemoteLogin, Pane::ScreenSharing, Pane::FullDiskAccess, Pane::Notifications, Pane::Accessibility, Pane::Microphone, Pane::ScreenRecording, Pane::LocalNetwork, Pane::SystemAudio] {
            assert!(address(pane).starts_with("x-apple.systempreferences:com.apple.preference"));
        }
        assert!(address(Pane::Microphone).ends_with("Privacy_Microphone") && address(Pane::ScreenRecording).ends_with("Privacy_ScreenCapture"));
    }

    #[test]
    fn the_notifications_address_holds_only_a_bundle_identifier() {
        assert_eq!(
            notifications_at("com.rendis.lazyworker").as_deref(),
            Some("x-apple.systempreferences:com.apple.preference.notifications?id=com.rendis.lazyworker")
        );
        assert!(notifications_at("").is_none());
        assert!(notifications_at("com.x&y=1").is_none());
        assert!(notifications_at("com x").is_none());
    }

    #[test]
    fn only_the_permissions_of_this_app_get_a_guide() {
        assert_eq!(guide(Pane::Accessibility), Some("accessibility"));
        assert_eq!(guide(Pane::SystemAudio), Some("systemAudio"));
        assert_eq!(guide(Pane::RemoteLogin), None);
        assert_eq!(guide(Pane::LocalNetwork), None);
    }
}
