//! The Linux adapters, one file per intent. An intent that Linux has no adapter for answers `unsupported`, and its flag in
//! `capabilities` stays off, so the webview says so instead of offering it.

mod applications;
mod bus;
pub mod child;
mod device_info;
mod documents;
pub mod local;
mod login;
mod main_thread;
mod meeting_audio;
pub mod posix;
mod processes;

pub use super::unsupported::{
    clipboard, discovery, launcher_shortcuts, meeting_window, panel_window, screen, secrets, settings,
    ssh_server, terminal, tray_icon, watch_web_processes,
};
#[cfg(test)]
pub use super::{unix::symlink, unsupported::mark_out_of_backup};

pub use applications::known_app;

use super::{unix, unsupported, Applications, Capabilities, DeviceInfo, Documents, Jobs, System, UserSession};
use std::sync::Arc;

/// The identifier of this build, from the configuration it was built with (`build.rs`). A test build has its own.
const IDENTIFIER: &str = env!("LAZY_WORKER_IDENTIFIER");

pub const NAME: &str = "linux";
pub const UNLOCK_LINE: Option<&str> = None;
/// Whether installing an update ends this app at once, before `install` answers.
pub const UPDATE_ENDS_APP: bool = false;

pub fn system() -> System {
    System {
        processes: processes::adapter(),
        jobs: jobs(),
        user_session: user_session(),
        applications: applications(),
        documents: documents(),
        device: device(),
        meeting_audio: meeting_audio::adapter(),
        capabilities: Capabilities { processes: true, jobs: true, applications: true, ..Capabilities::none() },
        ..unsupported::system()
    }
}

pub fn installed_identifier() -> Option<String> {
    Some(IDENTIFIER.to_owned())
}

/// Whether this copy is a release: it has the identifier of the release and was not built to debug.
pub fn released() -> bool {
    IDENTIFIER == "com.rendis.lazyworker" && !cfg!(debug_assertions)
}

pub fn jobs() -> Arc<dyn Jobs> {
    Arc::new(unix::jobs::Groups)
}

pub fn user_session() -> Arc<dyn UserSession> {
    Arc::new(unix::user_session::Session::of_this_user())
}

pub fn applications() -> Arc<dyn Applications> {
    applications::adapter()
}

pub fn documents() -> Arc<dyn Documents> {
    documents::adapter()
}

pub fn device() -> Arc<dyn DeviceInfo> {
    device_info::adapter()
}
