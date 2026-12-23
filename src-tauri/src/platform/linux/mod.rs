//! The Linux adapters, one file per intent. An intent that Linux has no adapter for answers `unsupported`, and its flag in
//! `capabilities` stays off, so the webview says so instead of offering it.

mod administrator;
mod app_mirror;
mod applications;
mod bus;
pub mod child;
mod clipboard;
mod device_info;
mod discovery;
mod documents;
mod entry;
mod global_shortcut;
mod input;
mod install;
mod launcher_window;
pub mod local;
mod login;
mod login_item;
mod main_thread;
mod meeting_audio;
pub mod meeting_window;
mod meeting_screen;
mod meetings;
mod notifier;
pub mod panel_window;
mod portal;
pub mod posix;
mod posted;
mod power;
mod presence;
mod processes;
mod remote_desktop;
mod screen;
mod screen_cover;
mod screencast;
mod secrets;
mod session_activity;
mod settings;
mod ssh_server;
mod terminal;
pub mod tray_icon;
mod verification;
mod web_page;
mod web_process;
mod whiteboard_host;
mod window;

#[cfg(test)]
pub use super::{unix::symlink, unsupported::mark_out_of_backup};

pub use applications::known_app;
pub use global_shortcut::launcher_shortcuts;
pub use web_process::watch as watch_web_processes;
pub use window::{memory_profile, prepare as prepare_windows, DIALOGS_STAY_BEHIND};

use super::{
    unix, unsupported, Applications, Capabilities, Clipboard, DeviceInfo, Discovery, Documents, Jobs, ScreenSharing, SecretStore, SshServer, System, SystemSettings, Terminal,
    UserSession,
};
use std::sync::Arc;

/// The identifier of this build, from the configuration it was built with (`build.rs`). A test build has its own.
const IDENTIFIER: &str = env!("LAZY_WORKER_IDENTIFIER");

pub const NAME: &str = "linux";
/// Many devices have no graphics card that can run Whisper, and Parakeet keeps up with a meeting without one.
pub const SPEECH_MODELS: &[super::TranscriptionEngine] = &[super::TranscriptionEngine::Parakeet, super::TranscriptionEngine::Whisper];
pub const SPEAKER_ENGINE: super::SpeakerEngine = super::SpeakerEngine::Speakrs;
pub const UNLOCK_LINE: Option<&str> = None;
/// Whether installing an update ends this app at once, before `install` answers.
pub const UPDATE_ENDS_APP: bool = false;

pub fn system() -> System {
    let meeting_support = meetings::adapter();
    let meetings = meeting_support.support().is_supported();
    System {
        processes: processes::adapter(),
        jobs: jobs(),
        user_session: user_session(),
        applications: applications(),
        documents: documents(),
        install: install::adapter(),
        device: device(),
        meeting_support,
        meeting_screen: meeting_screen::adapter(),
        meeting_audio: meeting_audio::adapter(),
        transcriber: unix::transcriber::adapter(),
        speakers: unix::speakers::adapter(),
        language_model: unix::language_model::adapter(),
        floating_window: meeting_window::adapter(),
        model_servers: unix::model_servers::adapter(),
        verification: verification::adapter(),
        terminal: terminal(),
        power: power::adapter(),
        presence: presence::adapter(),
        session_activity: session_activity::adapter(),
        notifier: notifier::adapter(),
        login_item: login_item::adapter(),
        app_mirror: app_mirror::adapter(),
        global_shortcut: global_shortcut::adapter(),
        launcher_window: launcher_window::adapter(),
        secrets: secrets(),
        clipboard: clipboard(),
        settings: settings(),
        web_page: web_page::adapter(),
        whiteboard_host: whiteboard_host::adapter(),
        screen_cover: screen_cover::adapter(),
        capabilities: Capabilities {
            processes: true,
            jobs: true,
            terminal: true,
            applications: true,
            secrets: true,
            keep_awake: true,
            lid_sleep: true,
            notifications: true,
            clipboard: true,
            login_item: true,
            settings: true,
            launcher: true,
            whiteboard: true,
            handwriting: true,
            discovery: true,
            controlled: true,
            remote_login: true,
            remote_files: true,
            screen_sharing: true,
            device_windows: true,
            capture_signal: true,
            meetings,
            ..Capabilities::none()
        },
        ..unsupported::system()
    }
}

/// Runs this process when it was started as a part of the app: one task of an administrator, or one end of a mirror.
pub fn run_part_if_requested() -> Option<i32> {
    administrator::run_if_requested().or_else(app_mirror::run_if_requested)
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

pub fn secrets() -> Arc<dyn SecretStore> {
    secrets::adapter()
}

pub fn clipboard() -> Arc<dyn Clipboard> {
    clipboard::adapter()
}

pub fn settings() -> Arc<dyn SystemSettings> {
    settings::adapter()
}

/// Linux runs its shells for other devices in the helper that sshd starts.
pub fn shell_host() -> Arc<dyn super::ShellHost> {
    unsupported::shell_host()
}

pub fn terminal() -> Arc<dyn Terminal> {
    terminal::adapter()
}

pub fn discovery() -> Arc<dyn Discovery> {
    discovery::adapter()
}

pub fn screen() -> Arc<dyn ScreenSharing> {
    screen::adapter()
}

pub fn ssh_server() -> Arc<dyn SshServer> {
    ssh_server::adapter()
}
