//! The adapter of a system that has none. It compiles on every target. Every call answers
//! `UNSUPPORTED`, nothing, an empty list, or false. An adapter that is not done yet returns
//! the function of its intent here.

use super::*;
use std::{
    collections::HashSet,
    ffi::OsString,
    net::IpAddr,
    path::{Path, PathBuf},
    time::Duration,
};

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
        screen: screen(),
        discovery: discovery(),
        device: device(),
        power: power(),
        notifier: notifier(),
        clipboard: clipboard(),
        login_item: login_item(),
        web_page: Arc::new(Unsupported),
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
pub fn documents() -> Arc<dyn Documents> {
    Arc::new(Unsupported)
}
pub fn secrets() -> Arc<dyn SecretStore> {
    Arc::new(Unsupported)
}
/// A system without an adapter has no signed releases.
pub fn released() -> bool {
    false
}
pub fn ssh_server() -> Arc<dyn SshServer> {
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
    fn own_session(&self) -> Option<ProcessId> {
        None
    }
}

impl Jobs for Unsupported {
    fn start(&self, _: &Run) -> Result<Box<dyn Job>, Code> {
        Err(UNSUPPORTED)
    }
    fn become_client(&self, _: &Run, _: &mut dyn FnMut(ProcessIdentity)) -> Code {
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
    fn base_environment(&self) -> &'static [&'static str] {
        &[]
    }
    fn command_path(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn render_line(&self, _: &Run) -> Result<String, Code> {
        Err(UNSUPPORTED)
    }
}

impl Terminal for Unsupported {
    fn open(&self, _: &str, _: &Run) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
}

impl Applications for Unsupported {
    fn known(&self, _: KnownApp) -> Option<AppId> {
        None
    }
    fn scan(&self) -> Vec<InstalledApp> {
        Vec::new()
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
    fn startup_places(&self, _: &Path) -> Vec<PathBuf> {
        Vec::new()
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
    fn enable(&self) -> Result<RemoteLoginFacts, Code> {
        Err(UNSUPPORTED)
    }
    fn allow_password_login(&self) -> Result<RemoteLoginFacts, Code> {
        Err(UNSUPPORTED)
    }
    fn keys_file(&self) -> Result<PathBuf, Code> {
        Err(UNSUPPORTED)
    }
    fn keys_file_trusted(&self, _: &Path) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    fn helper_command(&self, _: &Path, _: &[&str]) -> Result<String, Code> {
        Err(UNSUPPORTED)
    }
}

impl ScreenSharing for Unsupported {
    fn status(&self) -> ScreenState {
        ScreenState::default()
    }
    fn enable(&self) -> Result<ScreenState, Code> {
        Err(UNSUPPORTED)
    }
    fn open_viewer(&self, _: &str, _: u16) -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
}

impl Discovery for Unsupported {
    fn browse(&self, _: ServiceKind, _: Duration) -> Result<Vec<Announced>, Code> {
        Err(UNSUPPORTED)
    }
    fn announce_pairing(&self, _: &str, _: &[u8]) -> Option<Announcement> {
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
    fn own_addresses(&self) -> Vec<IpAddr> {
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
    fn hold(&self, _: &KeepAwake, _: Option<u64>) -> Result<Box<dyn AwakeHold>, Code> {
        Err(UNSUPPORTED)
    }
    fn on_charger(&self) -> bool {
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

impl Notifier for Unsupported {
    fn install(&self, _: OnClick) {}
    fn permission(&self) -> Permission {
        Permission::Unknown
    }
    fn request(&self, _: Box<dyn FnOnce() + Send>) {}
    fn post(&self, _: &Notice) {}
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

impl GlobalShortcut for Unsupported {
    fn check_conflict(&self, _: &Shortcut) -> Option<ShortcutConflict> {
        None
    }
    fn register(&self, _: &Shortcut, _: Box<dyn Fn() + Send + Sync>) -> Result<Box<dyn ShortcutRegistration>, Code> {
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

impl AppMirror for Unsupported {
    fn status(&self) -> MirrorStatus {
        MirrorStatus::default()
    }

    fn request(&self, _: MirrorPermission) -> MirrorStatus {
        MirrorStatus::default()
    }

    fn share(&self, _: &str, _: &std::path::Path, _: MirrorSize) -> Result<MirrorSession, Code> {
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

impl Install for Unsupported {
    fn own_program(&self) -> Option<PathBuf> {
        None
    }
    fn identifier(&self) -> String {
        String::new()
    }
    fn install_root(&self) -> Option<PathBuf> {
        None
    }
}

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

/// The channel paths and users of a system without local channels.
pub mod channel {
    use super::super::{Code, UserId, UNSUPPORTED};
    use std::path::{Path, PathBuf};

    pub const CHANNEL_PATH_MAX: usize = 0;

    pub fn this_user() -> UserId {
        UserId::new("")
    }

    pub fn system_user() -> UserId {
        UserId::new("system")
    }

    pub fn channel_path(_: &Path, _: &str) -> Result<PathBuf, Code> {
        Err(UNSUPPORTED)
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

/// The file and memory calls of a system without an adapter: no private file opens, nothing locks.
pub mod secure {
    use super::super::{Code, UNSUPPORTED};
    use std::{fs::File, io, path::Path};

    fn unsupported() -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, "unsupported")
    }

    pub fn create_private_dir(_: &Path) -> io::Result<()> {
        Err(unsupported())
    }
    pub fn make_private(_: &Path) -> io::Result<()> {
        Err(unsupported())
    }
    pub fn check_private(_: &Path) -> Result<(), super::super::private::Fault> {
        Err(super::super::private::Fault::Io)
    }
    pub fn append_private(_: &Path) -> io::Result<File> {
        Err(unsupported())
    }
    #[cfg(test)]
    pub fn open_to_everyone(_: &Path) -> io::Result<()> {
        Err(unsupported())
    }
    pub fn open_private(_: &Path, _: bool) -> io::Result<File> {
        Err(unsupported())
    }
    pub fn read_at(_: &File, _: &mut [u8], _: u64) -> io::Result<()> {
        Err(unsupported())
    }
    pub fn write_at(_: &File, _: &[u8], _: u64) -> io::Result<()> {
        Err(unsupported())
    }
    pub fn sync(_: &File, _: bool) -> io::Result<()> {
        Err(unsupported())
    }
    pub fn lock_memory(_: *const u8, _: usize) -> bool {
        false
    }
    pub fn disable_core_dumps() -> Result<(), Code> {
        Err(UNSUPPORTED)
    }
    pub fn core_dump_limit() -> (u64, u64) {
        (u64::MAX, u64::MAX)
    }
    #[cfg(test)]
    pub fn mode(_: &std::path::Path) -> std::io::Result<u32> {
        Err(std::io::ErrorKind::Unsupported.into())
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
