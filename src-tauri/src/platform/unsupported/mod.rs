//! The adapter of a system that has none. It compiles on every target. Every call answers
//! `UNSUPPORTED`, nothing, an empty list, or false. An adapter that is not done yet returns
//! the function of its intent here.

use super::*;
use std::{
    collections::HashSet,
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

pub const NAME: &str = "other";
pub const SPEECH_MODELS: &[super::TranscriptionEngine] = &[super::TranscriptionEngine::Whisper, super::TranscriptionEngine::CohereNano];
pub const SPEAKER_ENGINE: super::SpeakerEngine = super::SpeakerEngine::FluidAudio;

/// Answers for every intent.
pub struct Unsupported;

pub fn system() -> System {
    System {
        processes: processes(),
        jobs: jobs(),
        user_session: user_session(),
        terminal: terminal(),
        applications: applications(),
        documents: documents(),
        secrets: secrets(),
        ssh_server: ssh_server(),
        shell_host: shell_host(),
        screen: screen(),
        discovery: discovery(),
        device: device(),
        power: power(),
        presence: Arc::new(Unsupported),
        notifier: notifier(),
        clipboard: clipboard(),
        login_item: login_item(),
        web_page: Arc::new(Unsupported),
        crash_reports: Arc::new(Unsupported),
        settings: settings(),
        app_mirror: Arc::new(Unsupported),
        link_priority: Arc::new(Unsupported),
        meeting_support: meeting_support(),
        meeting_audio: meeting_audio(),
        meeting_screen: Arc::new(Unsupported),
        floating_window: Arc::new(Unsupported),
        launcher_window: Arc::new(Unsupported),
        global_shortcut: Arc::new(Unsupported),
        screen_cover: Arc::new(Unsupported),
        transcriber: transcriber(),
        speakers: Arc::new(Unsupported),
        language_model: language_model(),
        model_servers: Arc::new(Unsupported),
        verification: verification(),
        session_activity: session_activity(),
        install: install(),
        whiteboard_host: Arc::new(Unsupported),
        capabilities: Capabilities::none(),
    }
}

#[cfg(all(unix, test))]
#[allow(unused_imports)]
pub use super::unix::symlink;

/// No folder waits for a backup here.
#[cfg(test)]
pub fn mark_out_of_backup(_: &Path) {}

/// No part of the app is this same program here.
pub fn run_part_if_requested() -> Option<i32> {
    None
}

pub fn prepare_windows() {}

pub const DIALOGS_STAY_BEHIND: bool = false;

pub fn memory_profile() -> Option<PathBuf> {
    None
}

pub fn watch_web_processes(
    builder: tauri::Builder<tauri::Wry>,
    _: fn(&tauri::Webview),
    _: fn(&tauri::AppHandle),
) -> tauri::Builder<tauri::Wry> {
    builder
}

/// Whether installing an update ends this app at once, before `install` answers.
pub const UPDATE_ENDS_APP: bool = false;

pub fn processes() -> Arc<dyn Processes> {
    Arc::new(Unsupported)
}
pub fn jobs() -> Arc<dyn Jobs> {
    Arc::new(Unsupported)
}
pub fn user_session() -> Arc<dyn UserSession> {
    Arc::new(Unsupported)
}
pub fn terminal() -> Arc<dyn Terminal> {
    Arc::new(Unsupported)
}
pub fn applications() -> Arc<dyn Applications> {
    Arc::new(Unsupported)
}
/// A name for each app of a system without an adapter, which never has one.
pub fn known_app(app: KnownApp) -> &'static str {
    match app {
        KnownApp::ClaudeDesktop => "claude-desktop",
        KnownApp::CodexDesktop => "codex-desktop",
    }
}
pub fn documents() -> Arc<dyn Documents> {
    Arc::new(Unsupported)
}
pub fn secrets() -> Arc<dyn SecretStore> {
    Arc::new(Unsupported)
}
/// A system without an adapter has no installed copy.
pub fn installed_identifier() -> Option<String> {
    None
}
pub const UNLOCK_LINE: Option<&str> = None;
/// A system without an adapter has no signed releases.
pub fn released() -> bool {
    false
}
pub fn ssh_server() -> Arc<dyn SshServer> {
    Arc::new(Unsupported)
}
pub fn shell_host() -> Arc<dyn ShellHost> {
    Arc::new(Unsupported)
}
pub fn screen() -> Arc<dyn ScreenSharing> {
    Arc::new(Unsupported)
}
pub fn discovery() -> Arc<dyn Discovery> {
    Arc::new(Unsupported)
}
pub fn device() -> Arc<dyn DeviceInfo> {
    Arc::new(Unsupported)
}
pub fn power() -> Arc<dyn Power> {
    Arc::new(Unsupported)
}
pub fn notifier() -> Arc<dyn Notifier> {
    Arc::new(Unsupported)
}
/// What a system without an adapter adds to every child process: nothing.
pub mod child {
    pub fn prepare(_: &mut std::process::Command) {}
}
pub fn clipboard() -> Arc<dyn Clipboard> {
    Arc::new(Unsupported)
}
pub fn meeting_support() -> Arc<dyn MeetingSupport> {
    Arc::new(Unsupported)
}
pub fn meeting_audio() -> Arc<dyn MeetingAudio> {
    Arc::new(Unsupported)
}
pub fn language_model() -> Arc<dyn LanguageModel> {
    Arc::new(Unsupported)
}
pub fn transcriber() -> Arc<dyn Transcriber> {
    Arc::new(Unsupported)
}
pub fn verification() -> Arc<dyn UserVerification> {
    Arc::new(Unsupported)
}
pub fn session_activity() -> Arc<dyn SessionActivity> {
    Arc::new(Unsupported)
}
pub fn login_item() -> Arc<dyn LoginItem> {
    Arc::new(Unsupported)
}
pub fn settings() -> Arc<dyn SystemSettings> {
    Arc::new(Unsupported)
}
pub fn install() -> Arc<dyn Install> {
    Arc::new(Unsupported)
}

impl ShellHost for Unsupported {
    fn open(&self, _: u16, _: u16) -> Result<HostedShell, Code> {
        Err(UNSUPPORTED)
    }
}

impl Processes for Unsupported {
    fn list_own(&self) -> Vec<ProcessInfo> {
        Vec::new()
    }
    fn info(&self, _: ProcessId) -> Option<ProcessInfo> {
        None
    }
    fn owner(&self, _: ProcessId) -> Option<ProcessOwner> {
        None
    }
    fn program(&self, _: ProcessId) -> Option<PathBuf> {
        None
    }
    fn arguments(&self, _: ProcessId) -> Option<Vec<OsString>> {
        None
    }
    fn environment(&self, _: ProcessId, _: &str) -> Option<Vec<OsString>> {
        None
    }
    fn alive(&self, _: &ProcessIdentity) -> bool {
        false
    }
    fn exists(&self, _: ProcessId) -> bool {
        false
    }
    fn watch_exit(&self, _: ProcessId) -> Result<Box<dyn ExitWatch>, Code> {
        Err(UNSUPPORTED)
    }
    fn ssh_servers(&self, _: ProcessId) -> Vec<UserId> {
        Vec::new()
    }
    fn own_session(&self) -> Option<ProcessId> {
        None
    }
}

impl Jobs for Unsupported {
    fn start(&self, _: &Run) -> Result<Box<dyn Job>, Code> {
        Err(UNSUPPORTED)
    }
    fn become_client(&self, _: &Run) -> Code {
        UNSUPPORTED
    }
}

impl UserSession for Unsupported {
    fn home(&self) -> Option<PathBuf> {
        None
    }
    fn login_shell(&self) -> PathBuf {
        PathBuf::new()
    }
    fn shell_command(&self, _: &str, _: bool) -> Run {
        Run { program: PathBuf::new(), args: Vec::new(), env: Vec::new(), cwd: None, io: Io::Detached }
    }
    fn keeps(&self, _: &str) -> bool {
        false
    }
    fn command_path(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn find_command(&self, _: &str) -> Option<PathBuf> {
        None
    }
    fn render_line(&self, _: &Run) -> Result<String, Code> {
        Err(UNSUPPORTED)
    }
}

impl Terminal for Unsupported {
    fn open(&self, _: &str, _: &Run, _: Setup) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn open_line(&self, _: &str, _: &str) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
}

impl Applications for Unsupported {
    fn installed(&self, _: &AppId) -> bool {
        false
    }
    fn scan(&self) -> Result<Vec<InstalledApp>, Code> {
        Err(UNSUPPORTED)
    }
    fn running(&self) -> HashSet<AppId> {
        HashSet::new()
    }
    fn running_apps(&self) -> Vec<RunningApp> {
        Vec::new()
    }
    fn pid(&self, _: &AppId) -> Option<ProcessId> {
        None
    }
    fn open(&self, _: &Path) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn launch(&self, _: &AppLaunch) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn line(&self, _: &AppLaunch) -> Result<String, Code> {
        Err(UNSUPPORTED)
    }
    fn quit(&self, _: &AppId, _: ProcessId) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn icon_png(&self, _: &Path, _: u32) -> Result<Vec<u8>, Code> {
        Err(UNSUPPORTED)
    }
    fn watch_launches(
        &self,
        _: Vec<AppId>,
        _: std::sync::Arc<dyn Fn(AppId, ProcessId) + Send + Sync>,
    ) -> Result<Box<dyn Send + Sync>, Code> {
        Err(UNSUPPORTED)
    }
}

impl Documents for Unsupported {
    fn open(&self, _: &Path) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn reveal(&self, _: &Path) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn mark_from_elsewhere(&self, _: &Path) {}
    fn fast_copy(&self, _: &Path, _: &Path) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn compress_folder(&self, _: &Path, _: &Path) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn exclude_from_backup(&self, _: &Path) -> BackupExclusion {
        BackupExclusion::Unsupported
    }
}

/// A system without a secret store keeps no secret.
impl SecretStore for Unsupported {
    fn get(&self, _: SecretName) -> Result<Option<Secret>, Code> {
        Ok(None)
    }
    fn set(&self, _: SecretName, _: &[u8]) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn has(&self, _: SecretName) -> Result<bool, Code> {
        Ok(false)
    }
    fn delete(&self, _: SecretName) -> Result<(), Code> {
        Ok(())
    }
}

impl SshServer for Unsupported {
    fn status(&self) -> RemoteLoginFacts {
        RemoteLoginFacts::default()
    }
    fn enable(&self) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn disable(&self) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn names_accepted_key(&self) -> bool {
        false
    }
}

impl ScreenSharing for Unsupported {
    fn status(&self) -> ScreenState {
        ScreenState::default()
    }
    fn enable(&self) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn host(&self) -> Result<crate::platform::ScreenHost, Code> {
        Err(UNSUPPORTED)
    }
    fn open_viewer(&self, _: &crate::platform::SeenScreen<'_>) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
}

impl Discovery for Unsupported {
    fn browse(&self, _: ServiceKind, _: Duration) -> Result<Vec<Announced>, Code> {
        Err(UNSUPPORTED)
    }
    fn announce(&self, _: ServiceKind, _: &str, _: &[u8]) -> Option<Announcement> {
        None
    }
}

impl DeviceInfo for Unsupported {
    fn name(&self) -> Option<String> {
        None
    }
    fn kind(&self) -> DeviceKind {
        DeviceKind::Desktop
    }
    fn local_hostname(&self) -> Option<String> {
        None
    }
    fn interfaces(&self) -> Vec<Interface> {
        Vec::new()
    }
    fn languages(&self) -> Vec<String> {
        Vec::new()
    }
    fn current_user(&self) -> Option<String> {
        None
    }
    fn system_major(&self) -> Option<u32> {
        None
    }
}

impl Power for Unsupported {
    fn supports(&self) -> KeepAwake {
        KeepAwake::default()
    }
    fn hold(&self, _: &KeepAwake, _: Option<u32>) -> Result<Box<dyn AwakeHold>, Code> {
        Err(UNSUPPORTED)
    }
    fn on_charger(&self) -> Option<bool> {
        None
    }
    fn supports_lid(&self) -> bool {
        false
    }
    fn lid_sleep_disabled(&self) -> bool {
        false
    }
    fn set_lid_sleep_disabled(&self, _: bool) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn lid_authorized(&self) -> bool {
        false
    }
    fn authorize_lid(&self) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
}

impl Presence for Unsupported {
    fn supported(&self) -> bool {
        false
    }
    fn permission(&self) -> InputPermission {
        InputPermission::Unsupported
    }
    fn request_permission(&self) -> Result<(), Code> {
        Err("accessibilityRequestFailed")
    }
    fn start(&self, _: &KeepAwake) -> Result<Box<dyn PresenceSession>, Code> {
        Err(UNSUPPORTED)
    }
}

impl Notifier for Unsupported {
    fn install(&self, _: OnAnswer) {}
    fn permission(&self) -> Permission {
        Permission::Unknown
    }
    fn request(&self, _: Box<dyn Fn() + Send>) {}
    fn post(&self, _: &Notice) {}
    fn withdraw(&self, _: &str) {}
    fn play(&self, _: Sound) {}
}

impl Clipboard for Unsupported {
    fn write(&self, _: &str, _: bool) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn pasted_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn pasted_image_png(&self) -> Option<Vec<u8>> {
        None
    }
    fn write_image_png(&self, _: &[u8]) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
}

impl MeetingSupport for Unsupported {
    fn support(&self) -> Support {
        Support::Unsupported(Reason::System)
    }
}

impl FloatingWindow for Unsupported {
    fn float(&self, _: Native) -> Result<Look, Code> {
        Err(UNSUPPORTED)
    }

    fn present(&self, _: Native, _: bool) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }

    fn edit_notes(&self, _: Native, _: bool) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }

    fn reshape(&self, _: Native, _: crate::platform::meeting_window::Frame, _: Box<dyn FnOnce() + Send>) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }

    fn dragging(&self) -> bool {
        false
    }

    fn restore(&self, _: Native) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
}

impl LauncherWindow for Unsupported {
    fn dress(&self, _: Native) -> Result<Look, Code> {
        Err(UNSUPPORTED)
    }

    fn show(&self, _: Native, _: f64, _: f64) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }

    fn resize(&self, _: Native, _: f64) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }

    fn hide(&self, _: Native, _: bool) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }

    fn restore(&self, _: Native) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
}

pub fn launcher_shortcuts() -> [Shortcut; 4] {
    ["space", "k", "j", "l"].map(|key| Shortcut { enabled: true, alt: true, cmd: false, ctrl: false, shift: true, key: key.into() })
}

impl GlobalShortcut for Unsupported {
    fn check_conflict(&self, _: &Shortcut) -> Option<ShortcutConflict> {
        None
    }
    fn register(&self, _: crate::platform::Purpose, _: &Shortcut, _: Box<dyn Fn() + Send + Sync>) -> Result<Box<dyn ShortcutRegistration>, Code> {
        Err(UNSUPPORTED)
    }
}

impl ScreenCover for Unsupported {
    fn watch(&self, _: CoverReport) -> Result<Box<dyn Watching>, Code> {
        Err(UNSUPPORTED)
    }
}

impl MeetingAudio for Unsupported {
    fn open(&self) -> Result<Box<dyn AudioSession>, Code> {
        Err(UNSUPPORTED)
    }
}

impl MeetingScreen for Unsupported {
    fn open(&self, _: Option<crate::platform::meeting_screen::ScreenModels>) -> Result<Box<dyn ScreenSession>, Code> {
        Err(UNSUPPORTED)
    }
}

impl Speakers for Unsupported {
    fn open(&self, _: SpeakerModels) -> Result<Box<dyn Diarizing>, Code> {
        Err(UNSUPPORTED)
    }
}

impl Transcriber for Unsupported {
    fn open(&self, _: ModelFiles) -> Result<Box<dyn Listening>, Code> {
        Err(UNSUPPORTED)
    }
}

impl LoginItem for Unsupported {
    fn enabled(&self) -> Result<bool, Code> {
        Ok(false)
    }
    fn set(&self, _: bool) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
}

impl WebPage for Unsupported {
    fn open(&self, _: &str) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
}

impl CrashReports for Unsupported {
    fn since(&self, _: u64) -> Vec<Crash> {
        Vec::new()
    }
}

impl AppMirror for Unsupported {
    fn status(&self) -> MirrorStatus {
        MirrorStatus::default()
    }

    fn request(&self, _: MirrorPermission) -> MirrorStatus {
        MirrorStatus::default()
    }

    fn share(&self, _: &str, _: &std::path::Path, _: MirrorSize, _: bool) -> Result<MirrorSession, Code> {
        Err(MIRROR_UNSUPPORTED)
    }

    fn show(&self, _: &str, _: MirrorWords) -> Result<MirrorSession, Code> {
        Err(MIRROR_UNSUPPORTED)
    }

    fn runs_commands(&self, _: &str) -> bool {
        false
    }

    fn badges(&self) -> std::collections::HashMap<String, String> {
        Default::default()
    }
}

impl LinkPriority for Unsupported {
    fn ready(&self) -> bool {
        false
    }

    fn authorize(&self) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }

    fn hold(&self) -> Result<Box<dyn Send>, Code> {
        Err(UNSUPPORTED)
    }
}

impl SystemSettings for Unsupported {
    fn open(&self, _: Pane) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
}

impl Install for Unsupported {}

/// The local channel facts of a system without an adapter: no peer is ever named, so the domain
/// refuses every connection.
pub mod local {
    use super::super::{LocalStream, Peer};

    pub fn peer(_: &LocalStream) -> Option<Peer> {
        None
    }
}

/// The native window of a system without an adapter: none, so the closure never runs.
pub mod meeting_window {
    use super::super::{meeting_window::Native, Code, UNSUPPORTED};

    pub fn with_native(_: &tauri::WebviewWindow, _: impl FnOnce(Native) + Send + 'static) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
}

/// The panel of a system without an adapter: a plain window with the title bar of the system.
pub mod panel_window {
    use crate::platform::panel_window::WindowButtons;
    use tauri::{utils::config::WindowEffectsConfig, WebviewWindow};

    pub fn material() -> WindowEffectsConfig {
        WindowEffectsConfig::default()
    }

    pub fn measure_buttons(_: &WebviewWindow) -> Option<WindowButtons> {
        None
    }

    pub fn prepare(_: &WebviewWindow) {}

    pub fn keeps_size(_: &WebviewWindow) -> bool {
        true
    }

    pub fn show_with_focus(window: &WebviewWindow) -> tauri::Result<()> {
        window.show()?;
        window.set_focus()
    }

    pub fn show_without_focus(window: &WebviewWindow) -> tauri::Result<()> {
        window.show()
    }
}

/// The tray icon of a system without an adapter: the glyph as it is, with no badge.
pub mod tray_icon {
    use crate::platform::tray_icon::{windup, Badges};
    use tauri::{image::Image, tray::TrayIcon};

    pub const CLICK_OPENS_PANEL: bool = false;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Bar;

    pub fn bar() -> Bar {
        Bar
    }

    pub fn draw(tray: &TrayIcon, _: Badges, _: Bar) -> tauri::Result<()> {
        let (rgba, width, height) = windup()?;
        tray.set_icon(Some(Image::new_owned(rgba, width, height)))
    }

    pub fn set_visible(tray: &TrayIcon, visible: bool) -> tauri::Result<()> {
        tray.set_visible(visible)
    }
}

impl UserVerification for Unsupported {
    fn verify(&self, _: &str) -> Result<(), Code> {
        Err(VERIFY_UNAVAILABLE)
    }
}

impl SessionActivity for Unsupported {
    fn screen_locked(&self) -> bool {
        false
    }
    fn idle_seconds(&self) -> u64 {
        0
    }
}

impl LanguageModel for Unsupported {
    fn open_embedding(&self, _: std::fs::File) -> Result<Box<dyn crate::platform::Embedding>, Code> {
        Err(UNSUPPORTED)
    }
}

impl crate::platform::ModelServers for Unsupported {
    fn start(&self, _: crate::platform::ModelServer, _: u16) -> Result<Box<dyn crate::platform::StartedServer>, Code> {
        Err(crate::platform::SERVER_NOT_INSTALLED)
    }
}

impl WhiteboardHost for Unsupported {
    fn displays(&self) -> Vec<DisplayGeometry> {
        Vec::new()
    }
    fn pointer_location(&self) -> Option<PointerPosition> {
        None
    }
    fn remember_previous_app(&self) {}
    fn restore_previous_app(&self) {}
    fn forget_previous_app(&self) {}
    fn dress_overlay(&self, _: Native) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn configure_overlay(&self, _: Native, _: Frame, _: OverlayInputMode) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn dress_controls(&self, _: Native) -> Result<Look, Code> {
        Err(UNSUPPORTED)
    }
    fn configure_controls(&self, _: Native, _: Frame, _: bool) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn dress_board(&self, _: Native) -> Result<Look, Code> {
        Err(UNSUPPORTED)
    }
    fn configure_board(&self, _: Native, _: Frame, _: bool, _: bool) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn restore(&self, _: Native) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn watch(&self, _: Box<dyn Fn(HostEvent) + Send + Sync>) -> Result<Box<dyn HostWatch>, Code> {
        Err(UNSUPPORTED)
    }
    fn share_png(&self, _: &tauri::AppHandle, _: Vec<u8>) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }

    fn capture_rect_png(&self, _: Frame) -> Result<Vec<u8>, Code> {
        Err(UNSUPPORTED)
    }
}
