//! The Linux adapter of `SystemSettings`: the Settings app of GNOME at a fixed panel for each pane. A pane of a permission
//! that the desktop does not have answers `unsupported`.

use super::child::launch;
use crate::platform::{Code, Pane, SystemSettings, UNSUPPORTED};
use std::sync::Arc;

const FAILED: Code = "privacySettingsFailed";

pub fn adapter() -> Arc<dyn SystemSettings> {
    Arc::new(Panels)
}

struct Panels;

fn panel(pane: Pane) -> Option<&'static [&'static str]> {
    match pane {
        Pane::RemoteLogin => Some(&["system", "remote-login"]),
        Pane::ScreenSharing => Some(&["system", "remote-desktop"]),
        Pane::Notifications => Some(&["notifications"]),
        Pane::Microphone => Some(&["sound"]),
        Pane::FullDiskAccess | Pane::Accessibility | Pane::ScreenRecording | Pane::LocalNetwork | Pane::SystemAudio => None,
    }
}

impl SystemSettings for Panels {
    fn open(&self, pane: Pane) -> Result<(), Code> {
        launch(crate::spawn::command("gnome-control-center").args(panel(pane).ok_or(UNSUPPORTED)?)).map_err(|_| FAILED)
    }
}
