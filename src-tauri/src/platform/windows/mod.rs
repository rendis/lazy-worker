//! The Windows adapters, one file per intent. An intent that Windows has no adapter for answers `unsupported`, and its
//! flag in `capabilities` stays off, so the webview says so instead of offering it.

pub mod applications;
pub mod child;
mod clipboard;
pub mod console;
pub mod device_info;
mod documents;
mod discovery;
mod echo;
pub mod files;
mod frames;
mod global_shortcut;
pub mod identity;
pub mod jobs;
mod launcher_window;
pub mod login_item;
pub mod meeting_audio;
pub mod meeting_window;
pub mod memory_stream;
mod notifier;
pub mod panel_window;
pub mod power;
pub mod presence;
pub mod processes;
mod quiet_windows;
pub mod registry;
pub mod screen_cover;
mod secrets;
pub mod secure;
pub mod session_activity;
mod settings;
mod shell;
mod shell_host;
pub mod ssh_tools;
pub mod stream;
pub mod terminal;
pub mod tray_icon;
pub mod user_session;
mod verification;
mod web_page;
mod web_process;
mod whiteboard_host;

pub use applications::known_app;
pub use global_shortcut::launcher_shortcuts;
pub use secrets::released;

#[cfg(test)]
pub use files::symlink;
pub use super::unsupported::{run_part_if_requested, prepare_windows, memory_profile, DIALOGS_STAY_BEHIND, screen, ssh_server};

use super::{unsupported, Applications, Capabilities, Clipboard, DeviceInfo, Discovery, Jobs, SecretStore, ShellHost, System, SystemSettings, Terminal, UserSession};
use std::sync::Arc;

/// The identifier of this build, from the configuration it was built with (`build.rs`). A test build has its own.
pub const IDENTIFIER: &str = env!("LAZY_WORKER_IDENTIFIER");

pub const NAME: &str = "windows";
pub const SPEAKER_ENGINE: super::SpeakerEngine = super::SpeakerEngine::FluidAudio;
/// Secrets are files that the sign-in of the person already opens (DPAPI), also in a session without a desktop.
pub const UNLOCK_LINE: Option<&str> = None;

pub fn installed_identifier() -> Option<String> {
    Some(IDENTIFIER.to_owned())
}

pub fn system() -> System {
    System {
        processes: processes::adapter(),
        jobs: jobs(),
        user_session: user_session(),
        terminal: terminal(),
        shell_host: shell_host(),
        device: device(),
        discovery: discovery(),
        power: power::adapter(),
        presence: presence::adapter(),
        session_activity: session_activity::adapter(),
        notifier: notifier::adapter(),
        screen_cover: screen_cover::adapter(),
        login_item: login_item::adapter(),
        global_shortcut: global_shortcut::adapter(),
        launcher_window: launcher_window::adapter(),
        meeting_audio: meeting_audio::adapter(),
        floating_window: meeting_window::adapter(),
        verification: verification::adapter(),
        whiteboard_host: whiteboard_host::adapter(),
        secrets: secrets(),
        clipboard: clipboard(),
        documents: documents(),
        settings: settings(),
        web_page: web_page::adapter(),
        applications: applications(),
        capabilities: Capabilities {
            processes: true,
            jobs: true,
            terminal: true,
            secrets: true,
            keep_awake: true,
            notifications: true,
            clipboard: true,
            controlled: true,
            discovery: true,
            login_item: true,
            settings: true,
            launcher: true,
            whiteboard: true,
            ..Capabilities::none()
        },
        ..unsupported::system()
    }
}

pub fn jobs() -> Arc<dyn Jobs> {
    jobs::adapter()
}

pub fn secrets() -> Arc<dyn SecretStore> {
    secrets::adapter()
}

pub fn applications() -> Arc<dyn Applications> {
    applications::adapter()
}

pub fn documents() -> Arc<dyn super::Documents> {
    documents::adapter()
}

/// No folder waits for a backup here.
#[cfg(test)]
pub fn mark_out_of_backup(_: &std::path::Path) {}

pub use web_process::watch as watch_web_processes;

/// Whether installing an update ends this app at once, before `install` answers.
pub const UPDATE_ENDS_APP: bool = true;

pub fn clipboard() -> Arc<dyn Clipboard> {
    clipboard::adapter()
}

pub fn settings() -> Arc<dyn SystemSettings> {
    settings::adapter()
}

pub fn user_session() -> Arc<dyn UserSession> {
    user_session::adapter()
}

pub fn device() -> Arc<dyn DeviceInfo> {
    device_info::adapter()
}

pub fn discovery() -> Arc<dyn Discovery> {
    discovery::adapter()
}

pub fn shell_host() -> Arc<dyn ShellHost> {
    shell_host::adapter()
}

pub fn terminal() -> Arc<dyn Terminal> {
    terminal::adapter()
}

/// Windows has no small limit of open files for a process.
pub fn raise_open_files() {}

/// The local channel facts of Windows.
pub mod local {
    pub use super::stream::peer;
}

/// The channel paths and users of Windows.
pub mod channel {
    pub use super::stream::{end_tcp, into_async, wait_readable, AsyncLocalStream, LocalListener, LocalStream};
    use super::identity::{this_user_sid, SYSTEM_SID};
    use crate::platform::{local::CHANNEL_PATH_TOO_LONG, Code, UserId};
    use std::path::{Path, PathBuf};

    /// The longest path of a Unix socket: `sockaddr_un` holds 108 bytes with its end mark.
    pub const CHANNEL_PATH_MAX: usize = 107;

    /// The user this process runs as.
    pub fn this_user() -> UserId {
        UserId::new(this_user_sid())
    }

    /// The user the services of the system run as.
    pub fn system_user() -> UserId {
        UserId::new(SYSTEM_SID)
    }

    pub fn channel_path(dir: &Path, name: &str) -> Result<PathBuf, Code> {
        let path = dir.join(name);
        // The socket takes the path in UTF-8.
        match path.to_str() {
            Some(text) if text.len() <= CHANNEL_PATH_MAX => Ok(path),
            _ => Err(CHANNEL_PATH_TOO_LONG),
        }
    }
}
