//! The macOS adapters, one file per intent. A step that moves an intent here replaces its stub
//! and turns on its flag in `capabilities`.

mod administrator;
mod applications;
pub mod child;
mod clipboard;
mod device_info;
mod discovery;
mod documents;
mod global_shortcut;
mod install;
mod jobs;
mod launcher_window;
mod link_priority;
pub mod local;
mod login_item;
mod web_page;
mod crash_reports;
mod meeting_audio;
mod meeting_screen;
pub mod meeting_window;
mod meetings;
mod notifier;
mod old_displays;
pub mod panel_window;
pub mod posix;
mod power;
mod presence;
mod processes;
mod screen;
mod screen_cover;
mod secrets;
mod session_activity;
mod activity_helper;
mod app_mirror;
mod settings;
mod ssh_server;
mod terminal;
pub mod tray_icon;
mod user_session;
mod verification;
mod whiteboard_host;

pub use applications::known_app;
pub use global_shortcut::launcher_shortcuts;
pub use install::installed_identifier;
#[cfg(test)]
pub use super::unix::symlink;

use super::{
    unix,Capabilities, SecretStore, System};
use std::sync::Arc;

pub const NAME: &str = "macos";
pub const SPEECH_MODELS: &[super::TranscriptionEngine] = &[super::TranscriptionEngine::Whisper, super::TranscriptionEngine::CohereNano];
pub const SPEAKER_ENGINE: super::SpeakerEngine = super::SpeakerEngine::FluidAudio;

pub fn system() -> System {
    let meeting_support = meetings::adapter();
    let meetings = meeting_support.support().is_supported();
    System {
        processes: processes::adapter(),
        jobs: jobs::adapter(),
        user_session: user_session::adapter(),
        terminal: terminal::adapter(),
        applications: applications(),
        documents: documents(),
        secrets: secrets(),
        ssh_server: ssh_server(),
        shell_host: shell_host(),
        screen: screen(),
        discovery: discovery(),
        device: device(),
        power: power::adapter(),
        presence: presence::adapter(),
        notifier: notifier::adapter(),
        clipboard: clipboard(),
        login_item: login_item::adapter(),
        web_page: web_page::adapter(),
        crash_reports: crash_reports::adapter(),
        settings: settings::adapter(),
        app_mirror: app_mirror::adapter(),
        link_priority: link_priority::adapter(),
        meeting_support,
        meeting_audio: meeting_audio::adapter(),
        meeting_screen: meeting_screen::adapter(),
        floating_window: meeting_window::adapter(),
        launcher_window: launcher_window::adapter(),
        global_shortcut: global_shortcut::adapter(),
        screen_cover: screen_cover::adapter(),
        transcriber: unix::transcriber::adapter(),
        speakers: unix::speakers::adapter(),
        language_model: unix::language_model::adapter(),
        model_servers: unix::model_servers::adapter(),
        verification: verification::adapter(),
        session_activity: session_activity::adapter(),
        install: super::unsupported::install(),
        whiteboard_host: whiteboard_host::adapter(),
        capabilities: Capabilities {
            processes: true,
            jobs: true,
            terminal: true,
            applications: true,
            remote_files: true,
            secrets: true,
            controlled: true,
            remote_login: true,
            screen_sharing: true,
            device_windows: true,
            link_priority: true,
            discovery: true,
            keep_awake: true,
            lid_sleep: true,
            notifications: true,
            clipboard: true,
            login_item: true,
            settings: true,
            meetings,
            whiteboard: true,
            launcher: true,
            buttons_over_page: true,
            glass: true,
            capture_signal: true,
            handwriting: true,
        },
    }
}

pub fn applications() -> Arc<dyn super::Applications> {
    applications::adapter()
}

pub fn ssh_server() -> Arc<dyn super::SshServer> {
    ssh_server::adapter()
}

pub fn screen() -> Arc<dyn super::ScreenSharing> {
    screen::adapter()
}

pub fn documents() -> Arc<dyn super::Documents> {
    documents::adapter()
}

/// No part of the app is this same program here.
pub fn run_part_if_requested() -> Option<i32> {
    None
}

/// AppKit needs nothing before its first window.
pub fn prepare_windows() {}

/// AppKit puts a dialog of the app over its other windows.
pub const DIALOGS_STAY_BEHIND: bool = false;

/// WebKit keeps a private page in memory with no more help.
pub fn memory_profile() -> Option<std::path::PathBuf> {
    None
}

/// WebKit starts its other processes again by itself.
pub fn watch_web_processes(
    builder: tauri::Builder<tauri::Wry>,
    page_ended: fn(&tauri::Webview),
    _: fn(&tauri::AppHandle),
) -> tauri::Builder<tauri::Wry> {
    builder.on_web_content_process_terminate(page_ended)
}

/// Whether installing an update ends this app at once, before `install` answers.
pub const UPDATE_ENDS_APP: bool = false;

pub fn clipboard() -> Arc<dyn super::Clipboard> {
    clipboard::adapter()
}

pub fn user_session() -> Arc<dyn super::UserSession> {
    user_session::adapter()
}

pub fn discovery() -> Arc<dyn super::Discovery> {
    discovery::adapter()
}

pub fn device() -> Arc<dyn super::DeviceInfo> {
    device_info::adapter()
}

/// A Mac runs its shells for other devices in the helper that sshd starts.
pub fn shell_host() -> Arc<dyn super::ShellHost> {
    super::unsupported::shell_host()
}

pub fn terminal() -> Arc<dyn super::Terminal> {
    terminal::adapter()
}

pub fn jobs() -> Arc<dyn super::Jobs> {
    jobs::adapter()
}

pub fn settings() -> Arc<dyn crate::platform::SystemSettings> {
    settings::adapter()
}

/// The secret store of this process, the one `System` holds.
pub fn secrets() -> Arc<dyn SecretStore> {
    secrets::adapter()
}

pub use secrets::UNLOCK_LINE;
#[cfg(test)]
pub use documents::mark_out_of_backup;

/// Whether this copy is a release (its identifier and a Developer ID signature).
pub fn released() -> bool {
    secrets::released()
}
