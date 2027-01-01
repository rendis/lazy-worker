//! Every system concern, behind one trait per intent.
//!
//! - `<intent>.rs` states the intent in domain terms. No signature names an OpenSSH flag or a
//!   macOS name, and no file here uses a type from the rest of the crate.
//! - `macos/`, `linux/` and `windows/` hold the adapters of each system, `unix/` the POSIX code that macOS and Linux share,
//!   and `unsupported/` answers for an intent that a system has no adapter for.
//! - The local channel facts (`peer`, `this_user`, `channel_path`) are plain functions, not trait
//!   objects: they sit on every connection, and tests use real sockets.
//! - `fake/` holds one test fake per trait. Domain tests take `fake::system()`.
//! - This file is the only place that picks an adapter with `cfg(target_os)`.
//!
//! `System` carries one adapter per intent. `main.rs` builds it once and keeps it in the app
//! state. A domain type takes the field it needs, never the whole `System`.

// The fields are wired step by step (see the platform adapters plan). Until then nothing reads them.
#![allow(dead_code)]

mod applications;
mod clipboard;
mod device_info;
mod discovery;
mod documents;
mod duplex;
pub mod echo;
mod global_shortcut;
mod install;
mod jobs;
#[cfg(not(target_os = "macos"))]
mod launch_watch;
mod launcher_window;
mod link_priority;
pub mod login_item;
pub mod web_page;
mod crash_reports;
mod meeting_audio;
pub mod meeting_screen;
mod meeting_window;
mod meetings;
mod notifier;
pub mod panel_window;
mod power;
mod presence;
pub mod private;
mod processes;
mod screen;
mod screen_cover;
mod secrets;
mod session_activity;
mod app_mirror;
mod settings;
mod shell_host;
mod ssh_server;
mod terminal;
pub mod tray_icon;
mod language_model;
mod model_servers;
mod speakers;
mod transcriber;
mod user_session;
mod verification;
mod whiteboard_host;
#[cfg(not(target_os = "macos"))]
mod tray_glyph;
#[cfg(not(target_os = "macos"))]
mod zip;

mod local;

#[cfg(test)]
pub mod fake;
mod unsupported;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use macos::voice_windows;
#[cfg(target_os = "macos")]
use macos as imp;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(windows)]
use windows as imp;

// POSIX code that the Unix adapters share, and the channel facts every Unix answers alike.
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix::local as channel;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::channel;
#[cfg(unix)]
use unix::secure as channel_secure;
#[cfg(windows)]
use windows::secure as channel_secure;
#[cfg(unix)]
use unix::files;
#[cfg(windows)]
use windows::files;
/// Where the OpenSSH programs are and how they are called.
#[cfg(unix)]
pub use unix::ssh_tools;
#[cfg(windows)]
pub use windows::ssh_tools;
/// Lets this process hold as many open files as the links need.
#[cfg(unix)]
pub use unix::open_files::raise_open_files;
#[cfg(windows)]
pub use windows::raise_open_files;
/// The console of a program that this app runs in a terminal.
#[cfg(unix)]
pub use unix::console;
#[cfg(windows)]
pub use windows::console;
/// The arguments that give one line to the shell of `UserSession::login_shell`.
#[cfg(unix)]
pub use unix::user_session::line_arguments;
#[cfg(windows)]
pub use windows::user_session::line_arguments;

/// Local channels: a Unix socket at a path of this device, on every system. `into_async` hands one to the async
/// runtime.
pub use channel::{into_async, AsyncLocalStream, LocalListener, LocalStream};
/// Ends a TCP stream both ways from any thread. Use it in place of `shutdown(Both)`, which leaves a read of another
/// thread waiting on Windows.
pub use channel::end_tcp;
pub use channel::{channel_path, system_user, this_user};
/// One end of a local stream whose reads always see the end of the other side; see `duplex`.
pub use duplex::{end as end_local, Duplex};
/// A terminal of our own with a program inside it. Only a system that other devices control has it.
#[cfg(unix)]
pub use unix::pty;
/// The exit code of a process that a hangup ended, for the tests of a remote shell.
#[cfg(all(unix, test))]
pub use unix::signals::HANGUP_EXIT;
/// Whether a process with this id runs. Only the tests ask it, for the folders of test processes that ended.
#[cfg(test)]
pub fn process_exists(pid: i32) -> bool {
    u32::try_from(pid).is_ok_and(|pid| system().processes.exists(ProcessId(pid)))
}
/// Makes a link at `link` that points to `target`, for the tests of whatever must not follow one.
#[cfg(test)]
pub use imp::symlink;
pub use imp::SPEAKER_ENGINE;

/// Track review needs the Core ML diarizer.
pub const OVERLAP_REVIEW: bool = cfg!(target_os = "macos");
/// The longest path `channel_path` accepts, for the tests of its callers.
#[cfg(test)]
pub use channel::CHANNEL_PATH_MAX;
/// The user and the process at the other end of a local channel, as the kernel says.
pub use imp::local::peer;
/// What each child process gets from the system it starts on (`spawn::command`).
pub use imp::child;
/// Runs a closure with the native window and web view of a Tauri window, on the thread that owns windows.
pub use imp::meeting_window::with_native;
pub use local::Peer;

pub use applications::{AppId, AppLaunch, Applications, InstalledApp, KnownApp, RunningApp};
pub use clipboard::Clipboard;
#[allow(unused_imports)]
pub use device_info::{safe_current_user, safe_user, DeviceInfo, DeviceKind, Interface};
pub use discovery::{Announced, Announcement, Discovery, ServiceKind, DISCOVERY_FAILED, MAX_ANNOUNCED};
pub use documents::{BackupExclusion, Documents};
pub use global_shortcut::{
    launcher_shortcuts, GlobalShortcut, Purpose, Shortcut, ShortcutConflict, ShortcutRegistration, SHORTCUT_IN_USE,
    SHORTCUT_UNAVAILABLE,
};
pub use install::{Install, NewVersion};
pub use jobs::{Io, Job, Jobs, Run};
pub use launcher_window::LauncherWindow;
pub use link_priority::{LinkPriority, LINK_PRIORITY_CANCELED};
pub use login_item::LoginItem;
pub use web_page::WebPage;
pub use crash_reports::{Crash, PROGRAM, CrashReports, Frame as CrashFrame};
pub use meeting_audio::{AudioProcess, AudioSession, Channel, Command, Event, InputDevice, MeetingAudio, Message, MicrophoneAccess, Route, Source, SAMPLE_RATE};
pub use meeting_screen::{MeetingScreen, ScreenSession};
pub use meeting_window::{FloatingWindow, Frame, Look, Native};
pub use meetings::{MeetingSupport, Reason, Support};
pub use notifier::{Answer, Button, Notice, Notifier, OnAnswer, Permission, Sound};
pub use power::{AwakeHold, KeepAwake, Power};
pub use presence::{InputPermission, Presence, PresenceSession};
pub use processes::{ExitWatch, ProcessIdentity, ProcessInfo, ProcessOwner, Processes};
pub use screen::{ScreenHost, ScreenSharing, ScreenState, SeenScreen};
pub use screen_cover::{Cover, Report as CoverReport, ScreenCover, Watching};
pub use secrets::{Secret, SecretName, SecretStore};
pub use session_activity::SessionActivity;
pub use app_mirror::{valid_bundle_id, AppMirror, MirrorEnd, MirrorPermission, MirrorProcess, MirrorSession, MirrorSize, MirrorStatus, MirrorWords, MIRROR_FAILED, MIRROR_IN_USE, MIRROR_LOCKED, MIRROR_NEEDS_SHELL, MIRROR_NOT_ALLOWED, MIRROR_UNSUPPORTED};
pub use settings::{Pane, SystemSettings};
pub use shell_host::{HostedShell, ShellHost};
#[cfg(any(windows, test))]
pub use shell_host::ShellControl;
pub use ssh_server::{RemoteLoginFacts, SshServer};
pub use terminal::{Setup, Terminal};
pub use language_model::{Embedding, LanguageModel};
pub use model_servers::{ModelServer, ModelServers, StartedServer, SERVER_NOT_INSTALLED};
#[allow(unused_imports)]
pub use speakers::{Diarizing, Match, SpeakerEngine, SpeakerModels, Speakers, Turn};
#[allow(unused_imports)]
pub use transcriber::{Heard, Language, Listening, ModelFiles, Phrase, SpeechFiles, Transcriber, TRANSCRIPTION_MODEL, Voice};
pub use user_session::UserSession;
pub use verification::{UserVerification, VERIFY_DENIED, VERIFY_UNAVAILABLE};
pub use whiteboard_host::{
    DisplayGeometry, HostEvent, HostWatch, OverlayInputMode, PointerPosition, WhiteboardHost,
};
// Files that only this user reads, and what the vault of Meetings needs to keep a secret off the disk and out of swap.
#[cfg(test)]
pub use channel_secure::{core_dump_limit, mode as file_mode, open_to_everyone};
pub use channel_secure::{append_private, check_private, create_private_dir, disable_core_dumps, in_program, lock_memory, make_private, open_private, read_at, sync, sync_dir, write_at};

/// What the domain asks about files and folders that the standard library does not say on every system.
pub use private::ensure_private_dir;
pub use files::{check_ours, create_shared_dir, free_space, is_link_refusal, is_our_channel, is_privacy_denial, is_trusted_entry, open_no_follow, open_sole_private, owned_by_us, rename_new, same_entry, same_path, config_root, short_private_dir};

use serde::Serialize;
use std::sync::Arc;

/// A message key of the webview (`src/i18n/messages.ts`). Adapters map system errors to these codes and
/// never pass on an errno or the text a program printed.
pub type Code = &'static str;

/// The answer of every intent that this system has no adapter for.
pub const UNSUPPORTED: Code = "unsupported";

/// A process of this system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcessId(pub u32);

/// A user of this system. It is opaque: a uid on Unix and a SID on Windows. Only compare it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UserId(String);

impl UserId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

/// What Lazy Worker can do on this system. The webview reads it before it draws (`Facts`), so a view says what a system
/// lacks instead of offering it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub processes: bool,
    pub jobs: bool,
    pub terminal: bool,
    /// Lists and opens the applications of this device for another one.
    pub applications: bool,
    /// Files of a paired device, and the ones this device shares.
    /// The files of another device, and those of this one for it.
    pub remote_files: bool,
    pub secrets: bool,
    /// Another device can control this one, whichever of the two dials.
    pub controlled: bool,
    /// The system has an SSH server that another device dials. Without one, this device dials its controllers
    /// (`remote::control_link`).
    pub remote_login: bool,
    /// The screen of a paired device, and this one for others.
    pub screen_sharing: bool,
    /// The panel and the applications of a paired device, each in a window here.
    pub device_windows: bool,
    /// What shares the radio of the network can wait while an application of another device is used.
    pub link_priority: bool,
    pub discovery: bool,
    pub keep_awake: bool,
    pub lid_sleep: bool,
    pub notifications: bool,
    pub clipboard: bool,
    pub login_item: bool,
    pub settings: bool,
    pub meetings: bool,
    pub whiteboard: bool,
    pub launcher: bool,
    /// The app is told where the system drew the window buttons, over the page itself.
    pub buttons_over_page: bool,
    /// The page draws over a material of the system that shows what is behind the window.
    pub glass: bool,
    /// The system tells when another app captures the screen, so what cannot be left out of a capture hides meanwhile.
    pub capture_signal: bool,
    /// The text of handwriting in Boards.
    pub handwriting: bool,
}

impl Capabilities {
    /// A system that can do none of it.
    pub fn none() -> Self {
        Self::default()
    }
}

/// What the page knows of the system before it draws.
#[derive(Serialize)]
pub struct Facts {
    /// The name that the words of the page go by.
    pub name: &'static str,
    pub can: Capabilities,
    /// What a hold of Keep awake can mean here.
    pub awake: KeepAwake,
}

/// One adapter per intent, built once by `system()`. Tests replace one field:
/// `System { terminal: Arc::new(fake::Terminal::default()), ..fake::system() }`.
#[derive(Clone)]
pub struct System {
    pub processes: Arc<dyn Processes>,
    pub jobs: Arc<dyn Jobs>,
    pub user_session: Arc<dyn UserSession>,
    pub terminal: Arc<dyn Terminal>,
    pub applications: Arc<dyn Applications>,
    pub documents: Arc<dyn Documents>,
    pub secrets: Arc<dyn SecretStore>,
    pub ssh_server: Arc<dyn SshServer>,
    pub shell_host: Arc<dyn ShellHost>,
    pub screen: Arc<dyn ScreenSharing>,
    pub discovery: Arc<dyn Discovery>,
    pub device: Arc<dyn DeviceInfo>,
    pub power: Arc<dyn Power>,
    pub presence: Arc<dyn Presence>,
    pub notifier: Arc<dyn Notifier>,
    pub clipboard: Arc<dyn Clipboard>,
    pub login_item: Arc<dyn LoginItem>,
    pub web_page: Arc<dyn WebPage>,
    pub crash_reports: Arc<dyn CrashReports>,
    pub settings: Arc<dyn SystemSettings>,
    pub app_mirror: Arc<dyn AppMirror>,
    pub link_priority: Arc<dyn LinkPriority>,
    pub meeting_support: Arc<dyn MeetingSupport>,
    pub meeting_audio: Arc<dyn MeetingAudio>,
    pub meeting_screen: Arc<dyn MeetingScreen>,
    pub floating_window: Arc<dyn FloatingWindow>,
    pub launcher_window: Arc<dyn LauncherWindow>,
    pub global_shortcut: Arc<dyn GlobalShortcut>,
    pub screen_cover: Arc<dyn ScreenCover>,
    pub transcriber: Arc<dyn Transcriber>,
    pub speakers: Arc<dyn Speakers>,
    pub language_model: Arc<dyn LanguageModel>,
    pub model_servers: Arc<dyn ModelServers>,
    pub verification: Arc<dyn UserVerification>,
    pub session_activity: Arc<dyn SessionActivity>,
    pub install: Arc<dyn Install>,
    pub whiteboard_host: Arc<dyn WhiteboardHost>,
    pub capabilities: Capabilities,
}

impl System {
    pub fn facts(&self) -> Facts {
        Facts { name: imp::NAME, can: self.capabilities, awake: self.power.supports() }
    }
}

/// The adapters of the system this build runs on.
pub fn system() -> System {
    imp::system()
}

/// The secret store of this system, the same one `System` holds, for code that keeps a store of its own process (the
/// passphrase of the device key).
pub fn secrets() -> Arc<dyn SecretStore> {
    imp::secrets()
}

pub use imp::UPDATE_ENDS_APP;

/// The program of this process, as it was when it started: an update may replace the file while the app runs.
pub fn own_program() -> std::io::Result<std::path::PathBuf> {
    static PROGRAM: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    if let Some(program) = PROGRAM.get() {
        return Ok(program.clone());
    }
    let program = std::env::current_exe()?;
    Ok(PROGRAM.get_or_init(|| program).clone())
}

/// Runs this process when the app started it as a part of itself, and gives its exit code.
pub fn run_part_if_requested() -> Option<i32> {
    imp::run_part_if_requested()
}

/// What the windows need before the first one is made.
pub fn prepare_windows() {
    imp::prepare_windows();
}

type WindowBuilder<'a> = tauri::WebviewWindowBuilder<'a, tauri::Wry, tauri::AppHandle>;

/// Keeps nothing of the page of this window on the disk: no storage, no cookies, no cache.
pub fn private_page(builder: WindowBuilder<'_>) -> WindowBuilder<'_> {
    match imp::memory_profile() {
        Some(folder) => builder.data_directory(folder),
        None => builder.incognito(true),
    }
}

/// Keeps a dialog for files over the window that asked for it, where the desktop would leave it behind.
pub fn over_its_window(app: &tauri::AppHandle, dialog: tauri_plugin_dialog::FileDialogBuilder<tauri::Wry>) -> tauri_plugin_dialog::FileDialogBuilder<tauri::Wry> {
    use tauri::Manager;
    let asked = imp::DIALOGS_STAY_BEHIND.then(|| app.webview_windows().into_values().find(|window| window.is_focused().unwrap_or(false)));
    match asked.flatten() {
        Some(window) => dialog.set_parent(&window),
        None => dialog,
    }
}

/// Tells when the process behind the page of a window ended, and when the one that every page needs did: then no window
/// of the app draws again.
pub fn watch_web_processes(
    builder: tauri::Builder<tauri::Wry>,
    page_ended: fn(&tauri::Webview),
    engine_ended: fn(&tauri::AppHandle),
) -> tauri::Builder<tauri::Wry> {
    imp::watch_web_processes(builder, page_ended, engine_ended)
}

/// The files of this system, the same adapter `System` holds, for code that works on them outside a request.
pub fn documents() -> Arc<dyn Documents> {
    imp::documents()
}

/// The clipboard of this system, the same adapter `System` holds, for code that copies outside a request.
pub fn clipboard() -> Arc<dyn Clipboard> {
    imp::clipboard()
}

/// The applications of this system, the same adapter `System` holds, for code that opens one outside a request.
pub fn applications() -> Arc<dyn Applications> {
    imp::applications()
}

/// The SSH server of this device, the same adapter `System` holds, for code that runs outside a request.
pub fn ssh_server() -> Arc<dyn SshServer> {
    imp::ssh_server()
}

/// The screen sharing of this system, the same adapter `System` holds, for code that runs outside a request.
pub fn screen() -> Arc<dyn ScreenSharing> {
    imp::screen()
}

/// How this system names a desktop app that a built-in client opens, installed or not.
pub fn known_app(app: KnownApp) -> &'static str {
    imp::known_app(app)
}

/// The session of the person, the same adapter `System` holds, for code that runs outside the app or before it.
pub fn user_session() -> Arc<dyn UserSession> {
    imp::user_session()
}

/// The jobs of this system, the same adapter `System` holds, for code that runs outside the app or before it.
pub fn jobs() -> Arc<dyn Jobs> {
    imp::jobs()
}

/// The facts about this device, from the same adapter that `System` holds.
pub fn device() -> Arc<dyn DeviceInfo> {
    imp::device()
}

/// The search of the local network, the same adapter `System` holds, for code that runs outside a request.
pub fn discovery() -> Arc<dyn Discovery> {
    imp::discovery()
}

/// The terminal sessions of this system, the same adapter `System` holds, for code that runs outside the app.
pub fn terminal() -> Arc<dyn Terminal> {
    imp::terminal()
}

/// The shells for other devices on this system, the same adapter `System` holds, for the server of the control link.
pub fn shell_host() -> Arc<dyn ShellHost> {
    imp::shell_host()
}

/// Words that a shell reads as syntax unless they are quoted, for the tests of whatever writes a line.
#[cfg(test)]
pub const SHELL_TRICKS: [&str; 8] = [
    "echo hi",
    "echo 'it''s'",
    "echo \"$HOME\" `id` $(id)",
    "a\nb\n'c'\n",
    "'",
    "''",
    "printf '%s' \"a\\\"b\" ; echo $? && ls | wc",
    "é ü ñ 日本 \\ \t",
];

/// A session with a shell and a home that a test owns.
#[cfg(test)]
pub use imp::mark_out_of_backup;

#[cfg(all(unix, test))]
pub use unix::user_session::Session as TestSession;
/// Our settings of the SSH server, for the tests that start one.
#[cfg(test)]
pub use ssh_server::settings_text as ssh_server_settings;

/// What a line for any terminal runs before a program that keeps its sign-in in the secret store of the system, where a
/// session may start with that store locked. It asks the person only then, and the line goes on without it.
pub fn unlock_line() -> Option<&'static str> {
    imp::UNLOCK_LINE
}

/// The system settings of this system, the same adapter `System` holds, for code that opens a pane outside a request.
pub fn settings() -> Arc<dyn SystemSettings> {
    imp::settings()
}

/// The identifier of the installed copy this program is of, or nothing when it is of none, such as a test.
pub fn installed_identifier() -> Option<String> {
    imp::installed_identifier()
}

/// Whether this copy is a release. A local build or Lazy Worker Dev is not, and only such a copy keeps diagnostics.
pub fn released() -> bool {
    imp::released()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unsupported_system_can_do_nothing() {
        let system = unsupported::system();
        assert_eq!(system.capabilities, Capabilities::none());
        assert_eq!(system.secrets.get(SecretName { service: "s", account: "a" }).ok(), Some(None));
        assert_eq!(system.clipboard.write("text", true), Err(UNSUPPORTED));
        assert_eq!(system.web_page.open("https://example.com/"), Err(UNSUPPORTED));
        assert!(system.processes.list_own().is_empty());
        assert_eq!(system.power.on_charger(), None);
    }

    #[test]
    fn the_system_of_this_build_is_built_once_and_cloned() {
        let system = system();
        let copy = system.clone();
        assert!(Arc::ptr_eq(&system.secrets, &copy.secrets));
    }
}
