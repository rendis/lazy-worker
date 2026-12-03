//! The one command the webview can call, and the barriers in front of every operation.
//!
//! Every request declares its access in `Request::access`. The origin of a request comes from
//! the label of the window that sent it, never from data in the request.

use crate::{
    activity, apps, caffeinate,
    caffeinate::CaffeinateSettings,
    capabilities::{Capability, Granted, Level},
    devices,
    devices::{FilesMode, FilesScope},
    lid,
    lid::LidMode,
    meetings,
    run_for::{RunFor, RunMode},
    inbox,
    preferences::{
        ActivityAwake, Language, NotificationMode, NotificationSettings, Preferences,
        Schedule, SoundName, Theme,
    },
    proxy,
    proxy::{ProxyApp, Role},
    Controller, FirstRun, ToolId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager, WebviewWindow};

#[cfg(unix)]
use crate::providers::ProviderServer;
/// Providers exist only where the gateway runs. Elsewhere their requests parse and answer `unsupported`.
#[cfg(not(unix))]
type ProviderServer = Value;
#[cfg(unix)]
use crate::remote::{controlled::Share as HubShare, hub_channels::HubShares};
/// Sharing between a hub and its devices runs over SSH, which only Unix has here.
#[cfg(not(unix))]
type HubShare = Value;
#[cfg(not(unix))]
type HubShares = Value;

/// What a request needs from its origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Access {
    /// What a module lets a device do here, as its level grants it (`capabilities`).
    Capability(Capability),
    /// Reads the Screen Sharing state, so the device can open this screen.
    Screen,
    /// Settings that store a command, an address list, or a permission, and system prompts.
    LocalOnly,
    /// Needs only that the caller is a paired device. It reads nothing that a device did not already
    /// agree to share, and it changes nothing.
    Paired,
    /// Reaches the files that the person at this device shared with the caller. A request that
    /// `write`s also needs the grant to allow writing.
    Files { write: bool },
}

/// The version of the request set that two devices speak. A window that controls a device
/// whose number differs offers to update it.
pub const PROTOCOL: u32 = 1;

/// What a remote device may do. Nothing by default.
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(not(unix), allow(dead_code))]
pub struct Permissions {
    /// The capabilities that the level of the device grants now.
    pub granted: Granted,
    /// Whether the device may see the Screen Sharing state and open the screen.
    pub screen: bool,
    /// What the files grant of the device allows right now, or nothing while it has none.
    pub files: Option<FilesMode>,
    /// The device that sent the request. A request that belongs to one device, such as a run, uses it.
    pub peer: Option<PeerId>,
}

/// The id of a paired device: 32 lowercase hexadecimal characters, kept by value so an origin stays `Copy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(unix), allow(dead_code))]
pub struct PeerId([u8; 32]);

#[cfg_attr(not(unix), allow(dead_code))]
impl PeerId {
    pub fn parse(text: &str) -> Option<Self> {
        let bytes: [u8; 32] = text.as_bytes().try_into().ok()?;
        bytes
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            .then_some(Self(bytes))
    }

    pub fn as_str(&self) -> &str {
        // The bytes were checked to be ASCII hexadecimal.
        std::str::from_utf8(&self.0).unwrap_or_default()
    }
}

/// Where a request comes from.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(unix), allow(dead_code))] // Only the socket server builds a remote origin.
pub enum Origin {
    Local,
    Remote(Permissions),
}

impl Origin {
    /// The id of the device that sent the request, when a device did.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn peer(&self) -> Option<&str> {
        match self {
            Self::Local => None,
            Self::Remote(permissions) => permissions.peer.as_ref().map(PeerId::as_str),
        }
    }

    /// Decides the origin from the label of the calling window. Only `main` is local.
    fn of_window(label: &str) -> Result<Self, &'static str> {
        match label {
            "main" => Ok(Self::Local),
            _ => Err("notPermitted"),
        }
    }

    /// Checks the access a request needs. Local is always permitted.
    fn permits(self, access: Access) -> Result<(), &'static str> {
        let Self::Remote(permissions) = self else {
            return Ok(());
        };
        match access {
            // The server looked the peer up before it came here, so any remote origin is paired.
            Access::Paired => Ok(()),
            Access::Capability(capability) if permissions.granted.allows(capability) => Ok(()),
            Access::Screen if permissions.screen => Ok(()),
            Access::Files { write } => match permissions.files {
                Some(FilesMode::ReadWrite) => Ok(()),
                Some(FilesMode::Read) if !write => Ok(()),
                _ => Err("notPermitted"),
            },
            Access::LocalOnly => Err("localOnly"),
            Access::Capability(_) | Access::Screen => Err("notPermitted"),
        }
    }

    /// Decides whether a lid change opens the administrator prompt.
    /// A remote origin never opens it: the one-time permission is given at the Mac.
    fn lid_prompt(self, changes_system: bool, authorized: bool) -> Result<bool, &'static str> {
        match self {
            Self::Local => Ok(changes_system),
            Self::Remote(_) if !changes_system || authorized => Ok(false),
            Self::Remote(_) => Err("lidNeedsLocalPermission"),
        }
    }
}

/// A permission of Meetings that has a place in System Settings.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MeetingPermission {
    Microphone,
    ScreenRecording,
}

#[derive(Deserialize)]
#[serde(
    tag = "command",
    content = "args",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
// The variant names are the command names on the wire (`requestActivityAccessibility`), which the webview sends.
#[allow(clippy::enum_variant_names)]
pub enum Request {
    GetPreferences,
    GetFirstRun,
    GetSystemLanguage,
    /// What this app shows its viewer in: the language and the theme.
    GetViewer,
    /// Who answers, what the caller may do here, and the version.
    GetSession,
    GetStatuses,
    GetLidStatus,
    GetLoginLaunch,
    GetUpdateStatus,
    GetActivityAccessibility,
    GetProxyNetwork,
    GetProxyPeers,
    GetProxyLog,
    GetDevices,
    GetRemoteLog,
    DiscoverDevices,
    DetectProxyApps,
    ListCaffeinateProcesses,
    CheckForUpdate,
    RestartToUpdate,
    SetLanguage { language: Language },
    SetTheme { theme: Theme },
    /// How long Activity runs. Process mode takes a PID: another device cannot list the programs here, as in Caffeinate.
    SetActivityRun { run: RunFor },
    SetActivityAwake { awake: ActivityAwake },
    SetSchedule { schedule: Schedule },
    SetQuickStart { tool: ToolId, include: bool },
    SetStartToolsOnLaunch { enabled: bool },
    SetHideWhileSharing { enabled: bool },
    SetSeenVersion { version: Option<String> },
    SetPinnedTools { tools: Vec<ToolId> },
    SaveCaffeinateSettings { settings: CaffeinateSettings },
    SetProxyRole { role: Role },
    SetProxyPort { port: u16 },
    /// Whether a device with Control may turn this Mac's Pass-through and provider servers on or off.
    SetRemotePower { allowed: bool },
    SetToolActive { tool: ToolId, active: bool },
    SetLoginLaunch { enabled: bool },
    SetLidMode { mode: LidMode },
    LaunchProxyApp { id: String },
    /// The clients whose launch from before a restart of the app lost its way out.
    GetLostLaunches,
    /// How many connections the Pass-through links carry now, and how many one carries.
    GetLinkStreams,
    /// Quits a desktop app whose listener could not come back after a restart, and opens it again.
    /// The person clicked Reopen and confirmed it.
    ReopenProxyApp { id: String },
    SaveProxyApps { apps: Vec<ProxyApp> },
    RequestActivityAccessibility,
    /// Sets the level of a device that controls this one, and whether it may open the screen. Only
    /// the person here sets it. A capability that it takes away ends what used it.
    SetPeerPermissions { id: String, level: Level, screen: bool },
    RemovePeer { id: String },
    OpenPairing { level: Level, screen: bool },
    /// Changes what the device that pairs next may do, while the pairing window is open.
    SetPairingPermissions { level: Level, screen: bool },
    ClosePairing,
    PairDevice { user: String, host: String, port: Option<u16>, code: String },
    ForgetDevice { id: String },
    /// Sent by a device that controls this one when the person there removes this device: this
    /// device takes the key of the sender out, as Remove does here. It names no device: the sender
    /// is the only one it removes, so it only ever takes access away.
    LeaveDevice,
    /// Brings back a device that was forgotten while it was out of reach, before it got the request.
    UndoForgetDevice { id: String },
    /// Stops asking a device forgotten out of reach to take this Mac's key out. The person removes it there.
    DropForgetDevice { id: String },
    CutAllAccess,
    /// Turns Remote Login off. Our protection file stays for the next time it is on.
    DisableRemoteAccess,
    EnableRemoteAccess,
    OpenSharingSettings,
    /// Whether Screen Sharing is on, and whether it lets this user in. A paired device with Control reads it.
    GetScreenSharing,
    /// Turns on Screen Sharing with one administrator prompt. Only the person at this device does it.
    EnableScreenSharing,
    OpenScreenSharingSettings,
    /// Opens Privacy & Security at Full Disk Access, so the person can allow Lazy Worker to read protected folders. Only the person at this device does it.
    OpenFullDiskAccess,
    /// Opens the screen of a device that this one controls, in Screen Sharing. Same rule as `OpenShell`.
    OpenScreen { id: String },
    /// The installed applications of this device, and which are open.
    ListApplications,
    /// The icon of an application of that list, as base64 text of one PNG.
    GetAppIcon { bundle_id: String },
    /// Opens an application of that list.
    OpenApplication { bundle_id: String },
    /// The actions of this device. A remote origin gets them without their commands.
    ListActions,
    /// Writing an action is for the person at this device only.
    CreateAction { name: String, description: Option<String>, command: String, timeout_seconds: Option<u32> },
    /// A missing `description` leaves it as it is. An empty one clears it.
    UpdateAction { id: String, name: String, description: Option<String>, command: String, timeout_seconds: Option<u32> },
    DeleteAction { id: String },
    /// Starts an action and returns the id of the run.
    RunAction { id: String },
    GetActionRun { run_id: String },
    StopActionRun { run_id: String },
    /// `schedule` is `{"kind": "once", "at"}`, `{"kind": "daily", "time"}` or `{"kind": "weekly", "day", "time"}`.
    ScheduleAction { id: String, schedule: Value, notify_on_failure: bool },
    ClearSchedule { id: String },
    /// The path of the cached icon of an application on a device that this one controls. It fetches the icon first when it is not cached.
    GetCachedIcon { id: String, bundle_id: String, version: String },
    /// Saves the applications that the Devices view shows first for a device that this one controls.
    SetPinnedApps { id: String, bundle_ids: Vec<String> },
    /// What the device that asks may reach in the files of this device: whether files are shared, and which folders.
    GetFileShare,
    /// The entries of a folder of a shared folder. `path` is relative to the root named by `root`.
    ListFiles { root: String, path: String },
    StatFile { root: String, path: String },
    /// Up to 512 KiB of a file, from `offset`. The answer is base64 text.
    ReadFileChunk { root: String, path: String, offset: u64, length: u32 },
    /// Starts an upload of `size` bytes into the folder `path`, under `name`, and answers its id.
    BeginUpload { root: String, path: String, name: String, size: u64 },
    /// The next chunk of an upload. `offset` must be the bytes written so far, and `data` is base64 text.
    WriteFileChunk { upload_id: String, offset: u64, data: String },
    FinishUpload { upload_id: String },
    CancelUpload { upload_id: String },
    MakeFolder { root: String, path: String, name: String },
    DeleteEntry { root: String, path: String, recursive: bool },
    /// Gives an entry of a shared folder a new name in the same folder. It never replaces an entry.
    RenameEntry { root: String, path: String, name: String },
    /// Lets a device that controls this one reach files here, for `minutes` (1 to 1440) or until it is turned off.
    /// Only the person at this device may grant it, and pairing never does.
    GrantFiles { id: String, scope: FilesScope, folders: Vec<String>, mode: FilesMode, minutes: Option<u32> },
    RevokeFiles { id: String },
    /// Native pickers of this device, for the transfers and the share window. They exist only between the main window and the person at it.
    PickFiles,
    PickFolder,
    PickSaveFile { name: String },
    /// Queues files of this device to send to a shared folder of a device that this one controls.
    QueueUpload { id: String, root: String, path: String, files: Vec<String> },
    /// Queues files of a shared folder of that device to save here. One path goes to the file `destination`, several into the folder `destination`.
    QueueDownload { id: String, root: String, paths: Vec<String>, destination: String },
    /// Saves one file of a device that this one controls into a private folder of this app, then opens it with its default application. Changes stay on this device.
    OpenRemoteFile { id: String, root: String, path: String },
    GetTransfers,
    StopTransfer { id: u64 },
    ClearTransfers,
    /// Opens the window that controls a paired device.
    OpenRemoteWindow { id: String },
    /// Grants a full shell to a device that controls this one, for `minutes` (1 to 1440) or until it is turned off.
    /// Only the person at this device may grant it, and pairing never does.
    GrantShell { id: String, minutes: Option<u32> },
    RevokeShell { id: String },
    /// Hides a note that `~/.ssh/authorized_keys` changed during a shell.
    DismissKeysWarning { id: u64 },
    /// Opens a shell on a device that this one controls, in Terminal. It exists only between the main window and this device.
    OpenShell { id: String },
    /// The single-line ssh command of that shell, to copy and paste in any terminal. Same rule as `OpenShell`.
    /// With `copy`, the app writes the line to the pasteboard itself and answers nothing.
    ShellCommand { id: String, #[serde(default)] copy: bool },
    /// Runs the command text of an action form in Terminal, the way an action runs, before it is saved.
    /// Only the person at this device sends it, from the main window.
    TestActionCommand { command: String },
    /// The line that runs that command in any terminal, to copy. Same rule as `TestActionCommand`.
    /// With `copy`, the app writes the line to the pasteboard itself and answers nothing.
    ActionCommandLine { command: String, #[serde(default)] copy: bool },
    /// Puts text on the pasteboard of the person at this window. The webview cannot after an awaited call.
    CopyText { text: String },
    /// The page of the window that sends it has painted, so that window may show. It names no
    /// window: the one that sent it is the only one it shows.
    WindowReady,
    /// Checks now whether a device that this one controls answers, and answers whether it does.
    CheckDevice { id: String },
    /// The address of this Mac on its tailnet, so the device that controls it can reach it when
    /// the two are not on one network. Nothing when this Mac is on no tailnet.
    GetTailnetAddress,
    /// Whether the network of a device that this one controls inspects encrypted traffic: a TLS
    /// handshake through its Pass-through, checked against the trust store of this Mac. It sends no
    /// request. The answer is kept for the session, and `again` runs the check anew.
    CheckPassThrough {
        device: String,
        #[serde(default)]
        again: bool,
    },
    /// Sends one of a few requests to a paired device, for the Devices view.
    RemoteCall { id: String, request: Value },
    /// What this Mac, as the hub, shares with a device it controls: its Pass-through and provider
    /// servers. Only the person here sets it, and turning a service off ends its link at once.
    SetHubShare { id: String, share: HubShare },
    /// What the device that controls this one shares with it now, as data. Only that device sends
    /// it, over its own dispatch to this one. Nothing in it runs here.
    SetHubShares { shares: HubShares },
    /// What each device that controls this one shares with it, for the route list here.
    GetHubShares,
    /// Whether the network of the hub `hub` inspects encrypted traffic, through a stream on the link
    /// of its Pass-through, checked against the trust store of this Mac. It sends no request.
    CheckHubPassThrough {
        hub: String,
        #[serde(default)]
        again: bool,
    },
    /// The providers the app knows, to start a provider server from.
    GetProviderTemplates,
    /// The provider servers with their state. A remote origin gets the id, name, template, icon, port,
    /// whether it runs, and whether it has a key. Never an address, a header, a variable, or a key.
    GetProviderServers,
    /// A free port for a new provider server.
    SuggestProviderPort,
    /// Creates a provider server (empty `id`) or changes one. It never carries a key.
    SaveProviderServer { server: ProviderServer },
    /// Deletes a provider server with its key.
    DeleteProviderServer { id: String },
    /// Stores the key of a provider server in the Keychain. No request ever answers a key.
    SetProviderKey { id: String, key: String },
    HasProviderKey { id: String },
    DeleteProviderKey { id: String },
    /// Asks the provider for its models, with `key` when the user just typed one, else with the saved key
    /// and the saved addresses.
    TestProvider { server: ProviderServer, key: Option<String> },
    /// Starts or stops the gateway of a provider server on its saved port.
    SetProviderActive { id: String, active: bool },
    GetProviderLog,
    /// Opens the proxy client `id` (its Code form, or a command of the user's own) with the provider
    /// server of its saved route, through a gateway and a token of its own.
    LaunchWithProvider {
        id: String,
        #[serde(default)]
        model: Option<String>,
    },
    /// Every provider server here, whether the Pass-through of this device runs, and whether the
    /// asking device has Control, which lets it use them and gives their model names. Never an
    /// address, a header, a variable, or a key.
    GetSharedProviders,
    /// The models of a provider server here, as its provider lists them with the key of this Mac, for
    /// each side. Names only, kept for the session. A server that is off lists nothing.
    ListProviderModels { id: String },
    /// The line that the saved route of the proxy client `id` runs, with `•••` for any key and
    /// `<port>` for a port that each launch gets.
    PreviewProxyCommand { id: String },
    /// Copies that line for any terminal of this Mac. A route that needs a key gets a session of its
    /// own: a listener and a key, which only the pasteboard gets, marked concealed. The answer shows
    /// the line with the key masked and names the session for `RevokeProxyCopy`.
    CopyProxyCommand { id: String },
    /// The copied lines whose key lives now.
    GetProxyCopies,
    RevokeProxyCopy { id: String },
    /// The notifications of the bell, newest first.
    ListNotifications,
    /// Removes the named notifications from the bell.
    DismissNotifications { ids: Vec<String> },
    /// Removes the notifications that point to a place the person opened, of one kind or of all.
    DismissNotificationRoute { route: String, kind: Option<inbox::Kind> },
    ClearNotifications,
    /// Adds a problem that the panel showed. Only errors and notes come from the webview.
    RecordNotification {
        kind: WebNotificationKind,
        key: String,
        #[serde(default)]
        params: std::collections::BTreeMap<String, String>,
        route: Option<String>,
    },
    SetNotificationPreferences { mode: NotificationMode, sound: bool, sound_name: SoundName },
    PlayNotificationSound { sound_name: SoundName },
    /// Whether macOS lets this app show banners: `notDetermined`, `denied`, `authorized`, or `unknown`.
    GetNotificationPermission,
    /// Asks macOS again. It shows its prompt only while the person has not answered.
    RequestNotificationPermission,
    /// Opens the Notifications pane of System Settings at this app.
    OpenNotificationSettings,

    // The mailbox, as a device that controls this one asks it. They run here, for that device.
    /// A text from the caller.
    MailboxPut { id: String, text: String },
    /// A secret from the caller, such as a key. It stays in memory only, and an older version refuses the request.
    MailboxPutSecret { id: String, text: String },
    /// The caller begins to send a file of `size` bytes, and gets its upload id.
    MailboxBegin { id: String, name: String, size: u64 },
    /// The next chunk of that file. `offset` must be the bytes written so far, and `data` is base64 text.
    MailboxWrite { upload_id: String, offset: u64, data: String },
    MailboxFinish { upload_id: String },
    MailboxAbort { upload_id: String },
    /// What waits in the outbox for the caller. Never a secret, so an older version never stores one.
    MailboxPoll,
    /// The secrets that wait in the outbox for the caller, with their text.
    MailboxPollSecrets,
    /// A chunk of a file of that outbox.
    MailboxRead { id: String, offset: u64 },
    /// The caller has these items now.
    MailboxAck { ids: Vec<String> },
    // The mailbox, as the person at this device uses it.
    MailboxList { party: MailboxParty },
    MailboxSummary,
    /// Asks a device that this one controls for its outbox now.
    MailboxCheck { party: MailboxParty },
    /// With `secret`, the text is kept in memory only and expires after 10 minutes.
    MailboxSendText {
        party: MailboxParty,
        text: String,
        #[serde(default)]
        secret: bool,
    },
    /// Puts a secret that arrived on the pasteboard of the person here. The webview never reads it.
    MailboxCopySecret { party: MailboxParty, id: String },
    /// Sends files and folders that the person chose here. A folder is compressed first.
    MailboxSendPaths { party: MailboxParty, paths: Vec<String> },
    MailboxCancel { party: MailboxParty, id: String },
    MailboxRetry { party: MailboxParty, id: String },
    MailboxRemove { party: MailboxParty, id: String },
    MailboxClear { party: MailboxParty },
    MailboxMarkRead { party: MailboxParty },
    MailboxReveal { party: MailboxParty, id: String },
    MailboxOpen { party: MailboxParty, id: String },
    /// Where files that arrive are saved. Nothing goes back to the default folder.
    MailboxSetFolder { folder: Option<String> },
    // Meetings (`src-tauri/src/meetings`). Recording, settings, the vault, and every change are Local-only: only the
    // person at this device starts a recording, and a device with `Capability::Meetings` only reads what is saved.
    GetMeetingsState,
    StartMeetingRecording,
    StopMeetingRecording,
    PauseMeetingRecording { paused: bool },
    MarkMeetingMoment,
    /// What the live views open with: the recording, its lines and summary so far, the marks, the notes, and the window.
    GetMeetingLive,
    /// The floating window: the mode and the size that its page chose.
    SetMeetingWindow { mode: Option<meetings::settings::FloatingMode>, size: Option<meetings::floating::Size> },
    ShowMeetingWindow,
    HideMeetingWindow,
    /// "Abrir": the panel comes forward and opens the meeting.
    OpenMeetingInApp { id: String },
    /// Opens the page where the person types the code of a plan's sign-in, in the default browser. Only the fixed addresses of the engine code open, never one from the request.
    OpenMeetingPlanPage { plan: meetings::settings::Plan },
    /// Opens the official install page of a built-in client in the default browser. The request names the client; the address is fixed in the app.
    OpenProxyInstallPage { client: String },
    /// Puts text that the person selected in a meeting view on the pasteboard, concealed so clipboard managers keep it out of their history. The webview sends it from its `copy` event, which would otherwise write rich text to the general pasteboard.
    CopyMeetingText { text: String },
    /// Opens System Settings where the person allows Lazy Worker to record system audio. It changes nothing.
    OpenMeetingAudioSettings,
    /// Opens System Settings where the person allows the microphone or the screen recording. Only these two, at fixed places.
    OpenMeetingPrivacySettings { permission: MeetingPermission },
    /// The answer to the prompt that detection shows: record this meeting, or not now.
    AnswerMeetingPrompt { record: bool },
    SaveMeetingsSettings { settings: meetings::Settings },
    /// Saves the profile (engine, model and effort) of a job: `role` is `format` or `summary`.
    SetMeetingEngine { role: meetings::settings::Role, profile: meetings::settings::Profile },
    /// Checks that the engine of a job answers before a meeting needs it.
    TestMeetingEngine { role: meetings::settings::Role },
    /// The models that a plan (`plan`) or a provider server (`server`) lists for the account, with the efforts each takes.
    ListMeetingModels { plan: Option<meetings::settings::Plan>, server: Option<String> },
    /// "Regenerar resumen": the final summary of a finished meeting again, with the saved Resumen profile where a field is
    /// left out. The summary that the person edited stays.
    RegenerateMeetingSummary { id: String, engine: Option<meetings::settings::Engine>, model: Option<String>, effort: Option<meetings::settings::Effort> },
    /// Starts the sign-in of a plan (a device code, or GitHub's), and answers the code that the person types.
    StartMeetingPlanSignIn { plan: meetings::settings::Plan },
    CancelMeetingPlanSignIn,
    /// The window of the sign-in has focus again: the person may have finished, so ask the service now.
    PollMeetingPlanSignIn,
    SignOutMeetingPlan { plan: meetings::settings::Plan },
    /// "Actualizar resumen": updates the running summary of a meeting that runs, or writes the final one again.
    UpdateMeetingSummary { id: String },
    DownloadMeetingModel { model: meetings::model::ModelKind },
    /// Stops a model download and keeps its unfinished file; Download goes on from there.
    PauseMeetingModel { model: meetings::model::ModelKind },
    /// Stops a model download and deletes its unfinished file.
    CancelMeetingModel { model: meetings::model::ModelKind },
    /// Deletes a downloaded model to free its space.
    DeleteMeetingModel { model: meetings::model::ModelKind },
    UnlockMeetings,
    LockMeetings,
    CreateMeetingRecoveryPhrase,
    /// Opens a vault whose Keychain key is gone, with the 24 words of its recovery phrase.
    RecoverMeetings { phrase: String },
    ListMeetings { filter: meetings::model::Filter },
    GetMeeting { id: String },
    SearchMeetings { query: String, filter: meetings::model::Filter },
    UpdateMeeting { id: String, change: meetings::model::Change },
    DeleteMeeting { id: String },
    /// Deletes the transcript and the pictures of a meeting and keeps its summary.
    KeepOnlyMeetingSummary { id: String },
    /// Replaces the user's tree of folders. A folder that goes takes its meetings back to Recientes.
    SaveMeetingFolders { folders: Vec<meetings::model::Folder> },
    /// Puts a meeting as text on the pasteboard, marked so that clipboard managers keep it out of their history.
    CopyMeeting { id: String, language: meetings::export::Language },
    /// Writes a meeting as a Markdown file in a place that the person chooses in the system's save dialog.
    ExportMeeting { id: String, language: meetings::export::Language },
    ListMeetingVoices,
    RenameMeetingVoice { id: String, name: String },
    DeleteMeetingVoice { id: String },
    /// "Tu voz": whether this device keeps the voiceprint of the person, the reading of a short text to the microphone that
    /// makes it, and its removal. Every one is Local-only: a voiceprint never leaves. `Open` opens the window's microphone
    /// on the input that the person chose (never the system's default: `None` is refused) and again to change it; the microphone stays open
    /// until `Close`. `Start` begins the reading, `Finish` ends it early, `Cancel` drops it, and `Watch` is the progress.
    GetMyMeetingVoice,
    /// The inputs that can record, listed without opening one.
    ListMyMeetingVoiceInputs,
    OpenMyMeetingVoice { device: Option<String> },
    /// Asks the system for the microphone, as the first use of Meetings does. Waits for the person's answer.
    AskMeetingMicrophone,
    StartMyMeetingVoice,
    FinishMyMeetingVoice,
    CloseMyMeetingVoice,
    WatchMyMeetingVoice,
    CancelMyMeetingVoice,
    DeleteMyMeetingVoice,
    /// "Palabras de tus reuniones": the list of words that help the model write what it hears, kept in the vault.
    GetMeetingGlossary,
    SaveMeetingGlossary { words: Vec<String> },
    /// Names a voice of one meeting. The same name on two voices makes them one.
    NameMeetingSpeaker { meeting: String, voice: String, name: String },
    /// "No" to the name that the meeting window showed for a voice: that name is not proposed again for it.
    RejectMeetingName { meeting: String, voice: String },
}

/// The other side of a mailbox conversation: a device that this one controls, or a device that controls this one.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MailboxParty {
    Device(String),
    Peer(String),
}

/// The kinds of notification that the webview may add.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WebNotificationKind {
    Error,
    Info,
}

impl Request {
    /// The access this request needs. There is no default arm: a new request must declare its access.
    fn access(&self, preferences: &Preferences) -> Access {
        match self {
            Self::GetPreferences
            | Self::GetFirstRun
            | Self::GetSystemLanguage
            | Self::GetStatuses
            | Self::GetLoginLaunch
            | Self::GetUpdateStatus
            | Self::CheckForUpdate
            | Self::RestartToUpdate
            | Self::SetLanguage { .. }
            | Self::SetTheme { .. }
            | Self::SetHideWhileSharing { .. }
            | Self::SetSeenVersion { .. }
            | Self::SetPinnedTools { .. }
            | Self::SetLoginLaunch { enabled: false } => Access::Capability(Capability::Tools),
            Self::GetLidStatus
            | Self::GetActivityAccessibility
            | Self::SetActivityRun { .. }
            | Self::SetActivityAwake { .. }
            | Self::SetSchedule { .. }
            | Self::SaveCaffeinateSettings { .. }
            | Self::SetLidMode { mode: LidMode::Sleep } => Access::Capability(Capability::Awake),
            Self::GetProxyNetwork | Self::DetectProxyApps => Access::Capability(Capability::PassThrough),
            Self::GetProviderTemplates
            | Self::GetProviderServers
            // A gateway listens on loopback only and spends nothing by itself: a launch or a granted stream does.
            | Self::SetProviderActive { .. }
            // Providers lets a device use these servers, so it may see what they offer. Names only.
            | Self::ListProviderModels { .. } => Access::Capability(Capability::Providers),
            // A Mac kept awake with its lid closed can overheat in a bag, and a login item starts the
            // app for every later session. Only the person here turns either on.
            Self::SetLoginLaunch { enabled: true } | Self::SetLidMode { .. } => Access::LocalOnly,
            // The programs a person runs are theirs to see. Another device keeps the Mac awake by time.
            Self::ListCaffeinateProcesses => Access::LocalOnly,
            // Turning it on arms the next launch to open the proxy clients, which run commands. Only the person here does that.
            Self::SetStartToolsOnLaunch { enabled: true } => Access::LocalOnly,
            Self::SetStartToolsOnLaunch { enabled: false } => Access::Capability(Capability::Tools),
            // Including the proxy arms Quick start and the next launch to open the proxy clients, which run commands.
            // Only the person here does that.
            Self::SetQuickStart {
                tool: ToolId::Proxy,
                include: true,
            } => Access::LocalOnly,
            // Detection can start a recording on its own, so only the person here arms it for Quick start.
            Self::SetQuickStart {
                tool: ToolId::Meetings,
                include: true,
            } => Access::LocalOnly,
            Self::SetQuickStart { .. } => Access::Capability(Capability::Tools),
            // The list says what each server is, never where it sends or its key, and gives model names only
            // to a device with Providers. Pairing is enough to ask.
            Self::GetSession | Self::GetFileShare | Self::GetSharedProviders => Access::Paired,
            // The controller reaches this Mac over SSH already. It learns one more address of it.
            Self::GetTailnetAddress => Access::Paired,
            // A device may always end its own access here, and nothing else.
            Self::LeaveDevice => Access::Paired,
            // Screen Sharing is macOS's own, so this only decides whether the device may see its state.
            Self::GetScreenSharing => Access::Screen,
            Self::ListFiles { .. } | Self::StatFile { .. } | Self::ReadFileChunk { .. } => {
                Access::Files { write: false }
            }
            Self::BeginUpload { .. }
            | Self::WriteFileChunk { .. }
            | Self::FinishUpload { .. }
            | Self::CancelUpload { .. }
            | Self::MakeFolder { .. }
            | Self::DeleteEntry { .. }
            | Self::RenameEntry { .. } => Access::Files { write: true },
            Self::ListActions
            | Self::RunAction { .. }
            | Self::GetActionRun { .. }
            | Self::StopActionRun { .. }
            | Self::ScheduleAction { .. }
            | Self::ClearSchedule { .. } => Access::Capability(Capability::Actions),
            // An action holds a command. Only the device that holds it writes it.
            Self::CreateAction { .. } | Self::UpdateAction { .. } | Self::DeleteAction { .. } => {
                Access::LocalOnly
            }
            Self::ListApplications | Self::GetAppIcon { .. } | Self::OpenApplication { .. } => {
                Access::Capability(Capability::Applications)
            }
            // The Pass-through listens on loopback only, and only a device with Pass-through reaches it, over SSH.
            // It turns it on or off like every other tool, and the change is a security event here.
            Self::SetToolActive { tool: ToolId::Proxy, .. } => Access::Capability(Capability::PassThrough),
            Self::SetToolActive { tool: ToolId::Activity | ToolId::Caffeinate, .. } => Access::Capability(Capability::Awake),
            // Detection listens for a meeting app and may ask to record. Only the person here turns it on or off.
            Self::SetToolActive { tool: ToolId::Meetings, .. } => Access::LocalOnly,
            // A device with Meetings reads what is saved: titles, summaries, transcripts. Never a live transcript.
            Self::ListMeetings { .. } | Self::GetMeeting { .. } | Self::SearchMeetings { .. } => {
                Access::Capability(Capability::Meetings)
            }
            // Only the device that controls this one, which Hub names. The handler refuses the person here.
            Self::SetHubShares { .. } => Access::Capability(Capability::Hub),
            // Leaving through the Pass-through of another device uses this device's capability there.
            Self::LaunchProxyApp { id }
                if preferences
                    .proxy
                    .apps
                    .iter()
                    .any(|app| app.id == *id && matches!(app.route, proxy::Route::DevicePlan { .. } | proxy::Route::HubPassThrough { .. })) =>
            {
                Access::LocalOnly
            }
            // The apps a person runs here are theirs to see, and quitting one is theirs to decide.
            Self::GetLostLaunches | Self::ReopenProxyApp { .. } | Self::GetLinkStreams => Access::LocalOnly,
            Self::LaunchProxyApp { id } => {
                let own_command = preferences
                    .proxy
                    .apps
                    .iter()
                    .any(|app| app.id == *id && app.command.is_some());
                if own_command {
                    Access::Capability(Capability::Actions)
                } else {
                    Access::Capability(Capability::PassThrough)
                }
            }
            Self::GetDevices
            | Self::GetRemoteLog
            | Self::DiscoverDevices
            | Self::SetPeerPermissions { .. }
            | Self::RemovePeer { .. }
            | Self::OpenPairing { .. }
            | Self::ClosePairing
            | Self::SetPairingPermissions { .. }
            | Self::PairDevice { .. }
            | Self::ForgetDevice { .. }
            | Self::UndoForgetDevice { .. }
            | Self::DropForgetDevice { .. }
            | Self::CutAllAccess
            | Self::DisableRemoteAccess
            | Self::EnableRemoteAccess
            | Self::OpenSharingSettings
            | Self::EnableScreenSharing
            | Self::OpenScreenSharingSettings
            | Self::OpenFullDiskAccess
            | Self::OpenScreen { .. }
            | Self::SaveProxyApps { .. }
            | Self::SetProxyRole { .. }
            | Self::SetProxyPort { .. }
            | Self::SetRemotePower { .. }
            | Self::GetProxyPeers
            | Self::GetProxyLog
            | Self::GetViewer
            | Self::GetCachedIcon { .. }
            | Self::SetPinnedApps { .. }
            | Self::OpenRemoteWindow { .. }
            | Self::RemoteCall { .. }
            // A shell can run any command as the user. Only the person at this device turns it on.
            | Self::GrantShell { .. }
            | Self::RevokeShell { .. }
            | Self::DismissKeysWarning { .. }
            | Self::OpenShell { .. }
            | Self::ShellCommand { .. }
            | Self::TestActionCommand { .. }
            | Self::ActionCommandLine { .. }
            | Self::CopyText { .. }
            | Self::CopyMeetingText { .. }
            // It shows a window of this Mac. No device may do that.
            | Self::WindowReady
            | Self::CheckDevice { .. }
            // It uses this Mac's Control on that device and the trust store of this Mac.
            | Self::CheckPassThrough { .. }
            // The hub decides alone what it shares, and only the person at a device reads and checks what reaches it.
            | Self::SetHubShare { .. }
            | Self::GetHubShares
            | Self::CheckHubPassThrough { .. }
            // Files that a device reaches are the person's to share, and so are the transfers that start here.
            | Self::GrantFiles { .. }
            | Self::RevokeFiles { .. }
            | Self::PickFiles
            | Self::PickFolder
            | Self::PickSaveFile { .. }
            | Self::QueueUpload { .. }
            | Self::QueueDownload { .. }
            | Self::OpenRemoteFile { .. }
            | Self::GetTransfers
            | Self::StopTransfer { .. }
            | Self::ClearTransfers
            // A provider server stores where a key goes, and a launch spends this device's key.
            | Self::SuggestProviderPort
            | Self::SaveProviderServer { .. }
            | Self::DeleteProviderServer { .. }
            | Self::SetProviderKey { .. }
            | Self::HasProviderKey { .. }
            | Self::DeleteProviderKey { .. }
            | Self::TestProvider { .. }
            | Self::GetProviderLog
            | Self::LaunchWithProvider { .. }
            // A copied line holds a key that spends this device's routes, and the sign-in is the person's own.
            | Self::PreviewProxyCommand { .. }
            | Self::CopyProxyCommand { .. }
            | Self::GetProxyCopies
            | Self::RevokeProxyCopy { .. }
            // The bell belongs to the person at this device.
            | Self::ListNotifications
            | Self::DismissNotifications { .. }
            | Self::DismissNotificationRoute { .. }
            | Self::ClearNotifications
            | Self::RecordNotification { .. }
            | Self::SetNotificationPreferences { .. }
            | Self::PlayNotificationSound { .. }
            | Self::GetNotificationPermission
            | Self::RequestNotificationPermission
            | Self::OpenNotificationSettings
            | Self::MailboxList { .. }
            | Self::MailboxSummary
            | Self::MailboxCheck { .. }
            | Self::MailboxSendText { .. }
            | Self::MailboxSendPaths { .. }
            | Self::MailboxCancel { .. }
            | Self::MailboxRetry { .. }
            | Self::MailboxRemove { .. }
            | Self::MailboxClear { .. }
            | Self::MailboxMarkRead { .. }
            | Self::MailboxReveal { .. }
            | Self::MailboxOpen { .. }
            | Self::MailboxSetFolder { .. }
            | Self::MailboxCopySecret { .. }
            | Self::GetMeetingsState
            | Self::StartMeetingRecording
            | Self::StopMeetingRecording
            | Self::PauseMeetingRecording { .. }
            | Self::MarkMeetingMoment
            | Self::GetMeetingLive
            | Self::SetMeetingWindow { .. }
            | Self::ShowMeetingWindow
            | Self::HideMeetingWindow
            | Self::OpenMeetingInApp { .. }
            | Self::OpenMeetingPlanPage { .. }
            | Self::OpenProxyInstallPage { .. }
            | Self::OpenMeetingAudioSettings
            | Self::OpenMeetingPrivacySettings { .. }
            | Self::AnswerMeetingPrompt { .. }
            | Self::SaveMeetingsSettings { .. }
            | Self::SetMeetingEngine { .. }
            | Self::TestMeetingEngine { .. }
            | Self::StartMeetingPlanSignIn { .. }
            | Self::CancelMeetingPlanSignIn
            | Self::PollMeetingPlanSignIn
            | Self::SignOutMeetingPlan { .. }
            | Self::UpdateMeetingSummary { .. }
            | Self::RegenerateMeetingSummary { .. }
            | Self::ListMeetingModels { .. }
            | Self::DownloadMeetingModel { .. }
            | Self::PauseMeetingModel { .. }
            | Self::CancelMeetingModel { .. }
            | Self::DeleteMeetingModel { .. }
            | Self::UnlockMeetings
            | Self::LockMeetings
            | Self::CreateMeetingRecoveryPhrase
            | Self::RecoverMeetings { .. }
            | Self::UpdateMeeting { .. }
            | Self::DeleteMeeting { .. }
            | Self::KeepOnlyMeetingSummary { .. }
            | Self::SaveMeetingFolders { .. }
            | Self::CopyMeeting { .. }
            | Self::ExportMeeting { .. }
            | Self::ListMeetingVoices
            | Self::RenameMeetingVoice { .. }
            | Self::DeleteMeetingVoice { .. }
            | Self::GetMyMeetingVoice
            | Self::ListMyMeetingVoiceInputs
            | Self::OpenMyMeetingVoice { .. }
            | Self::AskMeetingMicrophone
            | Self::StartMyMeetingVoice
            | Self::FinishMyMeetingVoice
            | Self::CloseMyMeetingVoice
            | Self::WatchMyMeetingVoice
            | Self::CancelMyMeetingVoice
            | Self::DeleteMyMeetingVoice
            | Self::GetMeetingGlossary
            | Self::SaveMeetingGlossary { .. }
            | Self::NameMeetingSpeaker { .. }
            | Self::RejectMeetingName { .. }
            | Self::RequestActivityAccessibility => Access::LocalOnly,
            Self::MailboxPut { .. }
            | Self::MailboxPutSecret { .. }
            | Self::MailboxPollSecrets
            | Self::MailboxBegin { .. }
            | Self::MailboxWrite { .. }
            | Self::MailboxFinish { .. }
            | Self::MailboxAbort { .. }
            | Self::MailboxPoll
            | Self::MailboxRead { .. }
            | Self::MailboxAck { .. } => Access::Capability(Capability::Mailbox),

        }
    }
}

impl Request {
    /// True for a request that only reads state. A remote read that works is not logged.
    /// There is no default arm: a new request must say whether it reads.
    pub fn is_read(&self) -> bool {
        match self {
            Self::GetPreferences
            | Self::GetFirstRun
            | Self::GetSystemLanguage
            | Self::GetViewer
            | Self::GetSession
            | Self::GetStatuses
            | Self::GetScreenSharing
            | Self::GetLidStatus
            | Self::GetLoginLaunch
            | Self::GetUpdateStatus
            | Self::GetActivityAccessibility
            | Self::GetProxyNetwork
            | Self::GetProxyPeers
            | Self::GetProxyLog
            | Self::GetDevices
            | Self::GetRemoteLog
            | Self::DiscoverDevices
            | Self::DetectProxyApps
            | Self::ListCaffeinateProcesses
            | Self::ListApplications
            | Self::GetAppIcon { .. }
            | Self::GetCachedIcon { .. }
            | Self::ListActions
            | Self::GetActionRun { .. }
            | Self::GetFileShare
            | Self::ListFiles { .. }
            | Self::StatFile { .. }
            | Self::ReadFileChunk { .. }
            | Self::GetTransfers
            | Self::GetProviderTemplates
            | Self::GetProviderServers
            | Self::SuggestProviderPort
            | Self::HasProviderKey { .. }
            | Self::GetProviderLog
            | Self::GetSharedProviders
            | Self::GetTailnetAddress
            | Self::ListProviderModels { .. }
            | Self::CheckPassThrough { .. }
            | Self::GetHubShares
            | Self::CheckHubPassThrough { .. }
            | Self::PreviewProxyCommand { .. }
            | Self::GetProxyCopies
            | Self::GetLostLaunches
            | Self::GetLinkStreams
            | Self::ListNotifications
            | Self::GetNotificationPermission => true,
            Self::SetHubShare { .. } | Self::SetHubShares { .. } => false,
            Self::CheckForUpdate
            | Self::RestartToUpdate
            | Self::SetLanguage { .. }
            | Self::SetTheme { .. }
            | Self::SetActivityRun { .. }
            | Self::SetActivityAwake { .. }
            | Self::SetSchedule { .. }
            | Self::SetQuickStart { .. }
            | Self::SetStartToolsOnLaunch { .. }
            | Self::SetHideWhileSharing { .. }
            | Self::SetSeenVersion { .. }
            | Self::SetPinnedTools { .. }
            | Self::SaveCaffeinateSettings { .. }
            | Self::SetProxyRole { .. }
            | Self::SetProxyPort { .. }
            | Self::SetRemotePower { .. }
            | Self::SetToolActive { .. }
            | Self::SetLoginLaunch { .. }
            | Self::SetLidMode { .. }
            | Self::LaunchProxyApp { .. }
            | Self::ReopenProxyApp { .. }
            | Self::SaveProxyApps { .. }
            | Self::RequestActivityAccessibility
            | Self::SetPeerPermissions { .. }
            | Self::RemovePeer { .. }
            | Self::OpenPairing { .. }
            | Self::ClosePairing
            | Self::SetPairingPermissions { .. }
            | Self::PairDevice { .. }
            | Self::ForgetDevice { .. }
            | Self::UndoForgetDevice { .. }
            | Self::DropForgetDevice { .. }
            | Self::LeaveDevice
            | Self::CutAllAccess
            | Self::DisableRemoteAccess
            | Self::EnableRemoteAccess
            | Self::OpenSharingSettings
            | Self::EnableScreenSharing
            | Self::OpenScreenSharingSettings
            | Self::OpenFullDiskAccess
            | Self::OpenScreen { .. }
            | Self::OpenApplication { .. }
            | Self::CreateAction { .. }
            | Self::UpdateAction { .. }
            | Self::DeleteAction { .. }
            | Self::RunAction { .. }
            | Self::StopActionRun { .. }
            | Self::ScheduleAction { .. }
            | Self::ClearSchedule { .. }
            | Self::SetPinnedApps { .. }
            | Self::OpenRemoteWindow { .. }
            | Self::GrantShell { .. }
            | Self::RevokeShell { .. }
            | Self::DismissKeysWarning { .. }
            | Self::OpenShell { .. }
            | Self::ShellCommand { .. }
            | Self::TestActionCommand { .. }
            | Self::ActionCommandLine { .. }
            | Self::CopyText { .. }
            | Self::CopyMeetingText { .. }
            | Self::CheckDevice { .. }
            | Self::BeginUpload { .. }
            | Self::WriteFileChunk { .. }
            | Self::FinishUpload { .. }
            | Self::CancelUpload { .. }
            | Self::MakeFolder { .. }
            | Self::DeleteEntry { .. }
            | Self::RenameEntry { .. }
            | Self::GrantFiles { .. }
            | Self::RevokeFiles { .. }
            | Self::PickFiles
            | Self::PickFolder
            | Self::PickSaveFile { .. }
            | Self::QueueUpload { .. }
            | Self::QueueDownload { .. }
            | Self::OpenRemoteFile { .. }
            | Self::StopTransfer { .. }
            | Self::ClearTransfers
            | Self::RemoteCall { .. }
            | Self::SaveProviderServer { .. }
            | Self::DeleteProviderServer { .. }
            | Self::SetProviderKey { .. }
            | Self::DeleteProviderKey { .. }
            | Self::TestProvider { .. }
            | Self::SetProviderActive { .. }
            | Self::LaunchWithProvider { .. }
            | Self::CopyProxyCommand { .. }
            | Self::RevokeProxyCopy { .. }
            | Self::DismissNotifications { .. }
            | Self::DismissNotificationRoute { .. }
            | Self::ClearNotifications
            | Self::RecordNotification { .. }
            | Self::SetNotificationPreferences { .. }
            | Self::PlayNotificationSound { .. }
            | Self::RequestNotificationPermission
            | Self::OpenNotificationSettings
            | Self::MailboxPut { .. }
            | Self::MailboxPutSecret { .. }
            | Self::MailboxCopySecret { .. }
            | Self::MailboxBegin { .. }
            | Self::MailboxWrite { .. }
            | Self::MailboxFinish { .. }
            | Self::MailboxAbort { .. }
            | Self::MailboxAck { .. }
            | Self::MailboxCheck { .. }
            | Self::MailboxSendText { .. }
            | Self::MailboxSendPaths { .. }
            | Self::MailboxCancel { .. }
            | Self::MailboxRetry { .. }
            | Self::MailboxRemove { .. }
            | Self::MailboxClear { .. }
            | Self::MailboxMarkRead { .. }
            | Self::MailboxReveal { .. }
            | Self::MailboxOpen { .. }
            | Self::MailboxSetFolder { .. }
            | Self::StartMeetingRecording
            | Self::StopMeetingRecording
            | Self::PauseMeetingRecording { .. }
            | Self::MarkMeetingMoment
            | Self::GetMeetingLive
            | Self::SetMeetingWindow { .. }
            | Self::ShowMeetingWindow
            | Self::HideMeetingWindow
            | Self::OpenMeetingInApp { .. }
            | Self::OpenMeetingPlanPage { .. }
            | Self::OpenProxyInstallPage { .. }
            | Self::OpenMeetingAudioSettings
            | Self::OpenMeetingPrivacySettings { .. }
            | Self::AnswerMeetingPrompt { .. }
            | Self::SaveMeetingsSettings { .. }
            | Self::SetMeetingEngine { .. }
            | Self::TestMeetingEngine { .. }
            | Self::StartMeetingPlanSignIn { .. }
            | Self::CancelMeetingPlanSignIn
            | Self::PollMeetingPlanSignIn
            | Self::SignOutMeetingPlan { .. }
            | Self::UpdateMeetingSummary { .. }
            | Self::RegenerateMeetingSummary { .. }
            | Self::ListMeetingModels { .. }
            | Self::DownloadMeetingModel { .. }
            | Self::PauseMeetingModel { .. }
            | Self::CancelMeetingModel { .. }
            | Self::DeleteMeetingModel { .. }
            | Self::UnlockMeetings
            | Self::LockMeetings
            | Self::CreateMeetingRecoveryPhrase
            | Self::RecoverMeetings { .. }
            | Self::UpdateMeeting { .. }
            | Self::DeleteMeeting { .. }
            | Self::KeepOnlyMeetingSummary { .. }
            | Self::SaveMeetingFolders { .. }
            | Self::CopyMeeting { .. }
            | Self::ExportMeeting { .. }
            | Self::RenameMeetingVoice { .. }
            | Self::DeleteMeetingVoice { .. }
            | Self::OpenMyMeetingVoice { .. }
            | Self::AskMeetingMicrophone
            | Self::StartMyMeetingVoice
            | Self::FinishMyMeetingVoice
            | Self::CloseMyMeetingVoice
            | Self::CancelMyMeetingVoice
            | Self::DeleteMyMeetingVoice
            | Self::SaveMeetingGlossary { .. }
            | Self::NameMeetingSpeaker { .. }
            | Self::RejectMeetingName { .. }
            // A device that reads a meeting reads its content, so the log keeps a line for each read.
            | Self::ListMeetings { .. }
            | Self::GetMeeting { .. }
            | Self::SearchMeetings { .. }
            | Self::WindowReady => false,
            Self::MailboxPoll
            | Self::MailboxPollSecrets
            | Self::MailboxRead { .. }
            | Self::MailboxList { .. }
            | Self::GetMeetingsState
            | Self::ListMeetingVoices
            | Self::GetMyMeetingVoice
            | Self::ListMyMeetingVoiceInputs
            | Self::WatchMyMeetingVoice
            | Self::GetMeetingGlossary
            | Self::MailboxSummary => true,
        }
    }

    /// True for a chunk of a file, of which a transfer sends hundreds. A chunk that works is not logged.
    pub fn is_file_chunk(&self) -> bool {
        matches!(
            self,
            Self::ReadFileChunk { .. } | Self::WriteFileChunk { .. } | Self::MailboxRead { .. } | Self::MailboxWrite { .. }
        )
    }

    /// True for a request that is about the person at this window, not about a device. It always
    /// runs on this device, also from a window that controls another one. There is no default
    /// arm: a new request must say where it runs.
    pub fn runs_on_viewer(&self) -> bool {
        match self {
            Self::GetSystemLanguage | Self::GetViewer | Self::CopyText { .. } | Self::CopyMeetingText { .. } | Self::WindowReady => true,
            Self::SetHubShare { .. } | Self::SetHubShares { .. } | Self::GetHubShares | Self::CheckHubPassThrough { .. } => false,
            Self::GetPreferences
            | Self::GetFirstRun
            | Self::GetSession
            | Self::GetStatuses
            | Self::GetLidStatus
            | Self::GetLoginLaunch
            | Self::GetUpdateStatus
            | Self::GetActivityAccessibility
            | Self::GetProxyNetwork
            | Self::GetProxyPeers
            | Self::GetProxyLog
            | Self::GetDevices
            | Self::GetRemoteLog
            | Self::DiscoverDevices
            | Self::DetectProxyApps
            | Self::ListCaffeinateProcesses
            | Self::ListApplications
            | Self::GetAppIcon { .. }
            | Self::GetCachedIcon { .. }
            | Self::ListActions
            | Self::GetActionRun { .. }
            | Self::CheckForUpdate
            | Self::RestartToUpdate
            | Self::SetLanguage { .. }
            | Self::SetTheme { .. }
            | Self::SetActivityRun { .. }
            | Self::SetActivityAwake { .. }
            | Self::SetSchedule { .. }
            | Self::SetQuickStart { .. }
            | Self::SetStartToolsOnLaunch { .. }
            | Self::SetHideWhileSharing { .. }
            | Self::SetSeenVersion { .. }
            | Self::SetPinnedTools { .. }
            | Self::SaveCaffeinateSettings { .. }
            | Self::SetProxyRole { .. }
            | Self::SetProxyPort { .. }
            | Self::SetRemotePower { .. }
            | Self::SetToolActive { .. }
            | Self::SetLoginLaunch { .. }
            | Self::SetLidMode { .. }
            | Self::LaunchProxyApp { .. }
            | Self::GetLostLaunches
            | Self::GetLinkStreams
            | Self::ReopenProxyApp { .. }
            | Self::SaveProxyApps { .. }
            | Self::RequestActivityAccessibility
            | Self::SetPeerPermissions { .. }
            | Self::RemovePeer { .. }
            | Self::OpenPairing { .. }
            | Self::ClosePairing
            | Self::SetPairingPermissions { .. }
            | Self::PairDevice { .. }
            | Self::ForgetDevice { .. }
            | Self::UndoForgetDevice { .. }
            | Self::DropForgetDevice { .. }
            | Self::LeaveDevice
            | Self::CutAllAccess
            | Self::DisableRemoteAccess
            | Self::EnableRemoteAccess
            | Self::OpenSharingSettings
            | Self::GetScreenSharing
            | Self::EnableScreenSharing
            | Self::OpenScreenSharingSettings
            | Self::OpenFullDiskAccess
            | Self::OpenScreen { .. }
            | Self::OpenApplication { .. }
            | Self::CreateAction { .. }
            | Self::UpdateAction { .. }
            | Self::DeleteAction { .. }
            | Self::RunAction { .. }
            | Self::StopActionRun { .. }
            | Self::ScheduleAction { .. }
            | Self::ClearSchedule { .. }
            | Self::SetPinnedApps { .. }
            | Self::OpenRemoteWindow { .. }
            | Self::GrantShell { .. }
            | Self::RevokeShell { .. }
            | Self::DismissKeysWarning { .. }
            | Self::OpenShell { .. }
            | Self::ShellCommand { .. }
            | Self::TestActionCommand { .. }
            | Self::ActionCommandLine { .. }
            | Self::CheckDevice { .. }
            | Self::CheckPassThrough { .. }
            | Self::GetFileShare
            | Self::ListFiles { .. }
            | Self::StatFile { .. }
            | Self::ReadFileChunk { .. }
            | Self::BeginUpload { .. }
            | Self::WriteFileChunk { .. }
            | Self::FinishUpload { .. }
            | Self::CancelUpload { .. }
            | Self::MakeFolder { .. }
            | Self::DeleteEntry { .. }
            | Self::RenameEntry { .. }
            | Self::GrantFiles { .. }
            | Self::RevokeFiles { .. }
            | Self::PickFiles
            | Self::PickFolder
            | Self::PickSaveFile { .. }
            | Self::QueueUpload { .. }
            | Self::QueueDownload { .. }
            | Self::OpenRemoteFile { .. }
            | Self::GetTransfers
            | Self::StopTransfer { .. }
            | Self::ClearTransfers
            | Self::RemoteCall { .. }
            | Self::GetProviderTemplates
            | Self::GetProviderServers
            | Self::SuggestProviderPort
            | Self::SaveProviderServer { .. }
            | Self::DeleteProviderServer { .. }
            | Self::SetProviderKey { .. }
            | Self::HasProviderKey { .. }
            | Self::DeleteProviderKey { .. }
            | Self::TestProvider { .. }
            | Self::SetProviderActive { .. }
            | Self::GetProviderLog
            | Self::LaunchWithProvider { .. }
            | Self::GetSharedProviders
            | Self::GetTailnetAddress
            | Self::ListProviderModels { .. }
            | Self::PreviewProxyCommand { .. }
            | Self::CopyProxyCommand { .. }
            | Self::GetProxyCopies
            | Self::RevokeProxyCopy { .. }
            // The bell is hidden in a window that controls a device, and a device never reads another's bell.
            | Self::ListNotifications
            | Self::DismissNotifications { .. }
            | Self::DismissNotificationRoute { .. }
            | Self::ClearNotifications
            | Self::RecordNotification { .. }
            | Self::SetNotificationPreferences { .. }
            | Self::PlayNotificationSound { .. }
            | Self::GetNotificationPermission
            | Self::RequestNotificationPermission
            | Self::OpenNotificationSettings
            // The mailbox of this device, or of a device that this one controls, as the person here uses it.
            | Self::MailboxPut { .. }
            | Self::MailboxPutSecret { .. }
            | Self::MailboxPollSecrets
            | Self::MailboxCopySecret { .. }
            | Self::MailboxBegin { .. }
            | Self::MailboxWrite { .. }
            | Self::MailboxFinish { .. }
            | Self::MailboxAbort { .. }
            | Self::MailboxPoll
            | Self::MailboxRead { .. }
            | Self::MailboxAck { .. }
            | Self::MailboxList { .. }
            | Self::MailboxSummary
            | Self::MailboxCheck { .. }
            | Self::MailboxSendText { .. }
            | Self::MailboxSendPaths { .. }
            | Self::MailboxCancel { .. }
            | Self::MailboxRetry { .. }
            | Self::MailboxRemove { .. }
            | Self::MailboxClear { .. }
            | Self::MailboxMarkRead { .. }
            | Self::MailboxReveal { .. }
            | Self::MailboxOpen { .. }
            | Self::MailboxSetFolder { .. }
            // Meetings belong to the device of the window: a window that controls a device shows that device's.
            | Self::GetMeetingsState
            | Self::StartMeetingRecording
            | Self::StopMeetingRecording
            | Self::PauseMeetingRecording { .. }
            | Self::MarkMeetingMoment
            | Self::GetMeetingLive
            | Self::SetMeetingWindow { .. }
            | Self::ShowMeetingWindow
            | Self::HideMeetingWindow
            | Self::OpenMeetingInApp { .. }
            | Self::OpenMeetingPlanPage { .. }
            | Self::OpenProxyInstallPage { .. }
            | Self::OpenMeetingAudioSettings
            | Self::OpenMeetingPrivacySettings { .. }
            | Self::AnswerMeetingPrompt { .. }
            | Self::SaveMeetingsSettings { .. }
            | Self::SetMeetingEngine { .. }
            | Self::TestMeetingEngine { .. }
            | Self::StartMeetingPlanSignIn { .. }
            | Self::CancelMeetingPlanSignIn
            | Self::PollMeetingPlanSignIn
            | Self::SignOutMeetingPlan { .. }
            | Self::UpdateMeetingSummary { .. }
            | Self::RegenerateMeetingSummary { .. }
            | Self::ListMeetingModels { .. }
            | Self::DownloadMeetingModel { .. }
            | Self::PauseMeetingModel { .. }
            | Self::CancelMeetingModel { .. }
            | Self::DeleteMeetingModel { .. }
            | Self::UnlockMeetings
            | Self::LockMeetings
            | Self::CreateMeetingRecoveryPhrase
            | Self::RecoverMeetings { .. }
            | Self::ListMeetings { .. }
            | Self::GetMeeting { .. }
            | Self::SearchMeetings { .. }
            | Self::UpdateMeeting { .. }
            | Self::DeleteMeeting { .. }
            | Self::KeepOnlyMeetingSummary { .. }
            | Self::SaveMeetingFolders { .. }
            | Self::CopyMeeting { .. }
            | Self::ExportMeeting { .. }
            | Self::ListMeetingVoices
            | Self::RenameMeetingVoice { .. }
            | Self::DeleteMeetingVoice { .. }
            | Self::GetMyMeetingVoice
            | Self::ListMyMeetingVoiceInputs
            | Self::OpenMyMeetingVoice { .. }
            | Self::AskMeetingMicrophone
            | Self::StartMyMeetingVoice
            | Self::FinishMyMeetingVoice
            | Self::CloseMyMeetingVoice
            | Self::WatchMyMeetingVoice
            | Self::CancelMyMeetingVoice
            | Self::DeleteMyMeetingVoice
            | Self::GetMeetingGlossary
            | Self::SaveMeetingGlossary { .. }
            | Self::NameMeetingSpeaker { .. }
            | Self::RejectMeetingName { .. } => false,
        }
    }

    /// True for a request that exists only between the main window and a device that it controls.
    /// A window that controls a device never sends one.
    fn is_controller_side(&self) -> bool {
        matches!(
            self,
            Self::OpenRemoteWindow { .. }
                | Self::RemoteCall { .. }
                | Self::GetCachedIcon { .. }
                | Self::SetPinnedApps { .. }
                | Self::OpenShell { .. }
                | Self::OpenScreen { .. }
                | Self::ShellCommand { .. }
                | Self::TestActionCommand { .. }
                | Self::ActionCommandLine { .. }
                | Self::CheckDevice { .. }
                | Self::CheckPassThrough { .. }
                | Self::SetHubShare { .. }
                | Self::GetHubShares
                | Self::CheckHubPassThrough { .. }
                | Self::PickFiles
                | Self::PickFolder
                | Self::PickSaveFile { .. }
                | Self::QueueUpload { .. }
                | Self::QueueDownload { .. }
                | Self::OpenRemoteFile { .. }
                | Self::GetTransfers
                | Self::StopTransfer { .. }
                | Self::ClearTransfers
                // A window that controls a device has no mailbox. The app itself sends the device's part.
                | Self::MailboxPut { .. }
                | Self::MailboxPutSecret { .. }
                | Self::MailboxPollSecrets
                | Self::MailboxCopySecret { .. }
                | Self::MailboxBegin { .. }
                | Self::MailboxWrite { .. }
                | Self::MailboxFinish { .. }
                | Self::MailboxAbort { .. }
                | Self::MailboxPoll
                | Self::MailboxRead { .. }
                | Self::MailboxAck { .. }
                | Self::MailboxList { .. }
                | Self::MailboxSummary
                | Self::MailboxCheck { .. }
                | Self::MailboxSendText { .. }
                | Self::MailboxSendPaths { .. }
                | Self::MailboxCancel { .. }
                | Self::MailboxRetry { .. }
                | Self::MailboxRemove { .. }
                | Self::MailboxClear { .. }
                | Self::MailboxMarkRead { .. }
                | Self::MailboxReveal { .. }
                | Self::MailboxOpen { .. }
                | Self::MailboxSetFolder { .. }
        )
    }

    /// True for a request that turns the Pass-through or a provider server of this Mac on or off.
    /// `SetRemotePower` decides whether a device may send one.
    fn turns_a_server(&self) -> bool {
        matches!(self, Self::SetProviderActive { .. } | Self::SetToolActive { tool: ToolId::Proxy, .. })
    }

    /// True for a call to another device that may wait for the person there: a provider server
    /// reads its key, and the Keychain may ask first. It gets `PROMPT_TIMEOUT` in `remote::client`.
    fn may_wait_for_person(&self) -> bool {
        matches!(self, Self::SetProviderActive { .. } | Self::ListProviderModels { .. })
    }

    /// The requests that the Devices view may send to a device through `RemoteCall`.
    fn may_be_called_remotely(&self) -> bool {
        matches!(
            self,
            Self::GetStatuses
                | Self::GetScreenSharing
                | Self::SetToolActive { .. }
                | Self::GetSession
                | Self::ListApplications
                | Self::GetAppIcon { .. }
                | Self::OpenApplication { .. }
                | Self::ListActions
                | Self::RunAction { .. }
                | Self::GetActionRun { .. }
                | Self::StopActionRun { .. }
                | Self::ScheduleAction { .. }
                | Self::ClearSchedule { .. }
                | Self::GetFileShare
                | Self::ListFiles { .. }
                | Self::StatFile { .. }
                | Self::MakeFolder { .. }
                | Self::DeleteEntry { .. }
                | Self::RenameEntry { .. }
                | Self::GetSharedProviders
                | Self::SetProviderActive { .. }
                | Self::ListProviderModels { .. }
                | Self::ListMeetings { .. }
                | Self::GetMeeting { .. }
                | Self::SearchMeetings { .. }
        )
    }
}

/// Where the window that sent a request is: this device's own panel, or a window that controls a device.
#[derive(Debug, PartialEq)]
enum Route {
    Local,
    /// The floating window of a recording: this device's own, with the rights of the person here, but only for the
    /// few requests that its controls need.
    Floating,
    Device(String),
}

impl Route {
    /// Decides by the label of the window, and by nothing that the request holds. A device label
    /// is `remote-` and a device id, and the id must be one that this device controls.
    fn of_window(label: &str, controls: impl Fn(&str) -> bool) -> Result<Self, &'static str> {
        if Origin::of_window(label).is_ok() {
            return Ok(Self::Local);
        }
        if label == meetings::floating::LABEL {
            return Ok(Self::Floating);
        }
        match label.strip_prefix("remote-") {
            Some(id) if is_device_id(id) && controls(id) => Ok(Self::Device(id.to_owned())),
            _ => Err("notPermitted"),
        }
    }
}

/// 32 lowercase hexadecimal characters.
fn is_device_id(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// What happens to a request from a window.
#[derive(Debug, PartialEq)]
enum Plan {
    /// It runs on this device, with the rights of the person here.
    Here,
    /// It goes to the device with this id, which checks it as for any paired device.
    Forward(String),
    Refuse,
}

/// What the floating window may ask: to start up, read the recording and its text, and run its own controls.
fn floating_may(request: &Request) -> bool {
    matches!(
        request,
        Request::WindowReady
            | Request::GetMeetingsState
            | Request::GetMeetingLive
            | Request::MarkMeetingMoment
            | Request::PauseMeetingRecording { .. }
            | Request::StopMeetingRecording
            | Request::UpdateMeetingSummary { .. }
            | Request::RegenerateMeetingSummary { .. }
            | Request::ListMeetingModels { .. }
            | Request::SetMeetingWindow { .. }
            | Request::HideMeetingWindow
            | Request::OpenMeetingInApp { .. }
            | Request::OpenMeetingAudioSettings
            | Request::OpenMeetingPrivacySettings { .. }
    )
}

fn plan(route: &Route, request: &Request) -> Plan {
    match route {
        Route::Local => Plan::Here,
        Route::Floating if floating_may(request) => Plan::Here,
        Route::Floating => Plan::Refuse,
        Route::Device(_) if request.is_controller_side() => Plan::Refuse,
        Route::Device(_) if request.runs_on_viewer() => Plan::Here,
        Route::Device(id) => Plan::Forward(id.clone()),
    }
}

/// Opens the install page of a built-in client, or refuses a name that is not one.
fn open_install_page(page: &dyn crate::platform::WebPage, client: &str) -> Result<Value, &'static str> {
    let built_in = proxy::BuiltIn::of(client).ok_or("badRequest")?;
    page.open(built_in.install_page())?;
    Ok(Value::Null)
}

#[tauri::command]
pub async fn dispatch(window: WebviewWindow, request: Value) -> Result<Value, &'static str> {
    let app = window.app_handle();
    let route = Route::of_window(window.label(), |id| controls(app, id))?;
    let parsed: Request =
        serde_json::from_value(request.clone()).map_err(|_| "badRequest")?;
    match plan(&route, &parsed) {
        // It needs the window that sent it, which only this call knows.
        Plan::Here if matches!(parsed, Request::WindowReady) => {
            // Queued on the main thread before the window shows, so the title bar is in place on its first frame.
            #[cfg(target_os = "macos")]
            crate::panel::send_window_buttons(&window, None);
            crate::reveal::ready(app, window.label());
            #[cfg(unix)]
            if window.label() == "main" {
                warm_provider_keys(app);
            }
            Ok(Value::Null)
        }
        Plan::Here => handle(app, Origin::Local, parsed).await,
        Plan::Forward(id) => forward(app, &id, request, parsed.may_wait_for_person()).await,
        Plan::Refuse => Err("notPermitted"),
    }
}

/// Once the panel is up, reads each saved provider key once, so a Keychain prompt shows while the
/// person is at this Mac and not when another device turns a server on. See `Providers::warm_up`.
#[cfg(unix)]
fn warm_provider_keys(app: &AppHandle) {
    let Some(controller) = app.try_state::<Controller>() else { return };
    let Ok(tools) = controller.lock() else { return };
    let (providers, servers) = (tools.providers.clone(), tools.activity.preferences().providers);
    drop(tools);
    std::thread::spawn(move || {
        // The panel paints first, so a prompt comes over a window the person sees.
        std::thread::sleep(std::time::Duration::from_secs(1));
        providers.warm_up(&servers);
    });
}

/// True when this device controls the device with this id.
fn controls(app: &AppHandle, id: &str) -> bool {
    #[cfg(unix)]
    return app
        .try_state::<crate::remote::service::Service>()
        .is_some_and(|service| service.device(id).is_some());
    #[cfg(not(unix))]
    {
        let _ = (app, id);
        false
    }
}

/// The answer for a line that the webview shows or copies. With `copy` the app puts it on the
/// pasteboard and the webview gets nothing back.
#[cfg(unix)]
fn answer_line(line: String, copy: bool) -> Result<Value, &'static str> {
    if copy {
        crate::clipboard::write(&line).map(|()| Value::Null)
    } else {
        Ok(Value::String(line))
    }
}

/// Sends a request to a device that this one controls and returns its answer as it came. `person`
/// gives a longer wait to a request that may wait for the person there. It waits on a blocking
/// thread, never on the UI thread.
async fn forward(app: &AppHandle, id: &str, request: Value, person: bool) -> Result<Value, &'static str> {
    #[cfg(unix)]
    {
        use crate::remote::client::{PROMPT_TIMEOUT, REQUEST_TIMEOUT};
        let wait = if person { PROMPT_TIMEOUT } else { REQUEST_TIMEOUT };
        let (app, id) = (app.clone(), id.to_owned());
        return tauri::async_runtime::spawn_blocking(move || {
            app.state::<crate::remote::service::Service>()
                .forward_within(&id, &request, wait)
        })
        .await
        .map_err(|_| "workerUnavailable")?;
    }
    #[cfg(not(unix))]
    {
        let _ = (app, id, request, person);
        Err("unsupported")
    }
}

/// Checks that the origin may send the request.
pub fn authorize(
    origin: Origin,
    request: &Request,
    preferences: &Preferences,
) -> Result<(), &'static str> {
    origin.permits(request.access(preferences))?;
    // A device with Control turns the servers of this Mac on or off only while the person here allows it.
    if matches!(origin, Origin::Remote(_)) && request.turns_a_server() && !preferences.proxy.remote_power {
        return Err("remotePowerOff");
    }
    Ok(())
}

/// Runs one request for an origin. The webview and every remote device share this path.
pub async fn handle(
    app: &AppHandle,
    origin: Origin,
    request: Request,
) -> Result<Value, &'static str> {
    let controller = app.state::<Controller>();
    let preferences = controller
        .lock()
        .map_err(|_| "workerUnavailable")?
        .activity
        .preferences();
    authorize(origin, &request, &preferences)?;
    run(request, origin, app, &controller).await
}

/// The preferences as one origin may read them. Every proxy app says whether it has its own command
/// (`custom`). A remote origin never gets the command text, because it can hold a secret.
fn preferences_view(preferences: &Preferences, origin: Origin) -> Result<Value, &'static str> {
    let mut value = json(preferences)?;
    let apps = value
        .pointer_mut("/proxy/apps")
        .and_then(Value::as_array_mut)
        .ok_or("workerUnavailable")?;
    for app in apps {
        let Some(app) = app.as_object_mut() else {
            continue;
        };
        let custom = app.get("command").is_some_and(|command| !command.is_null());
        app.insert("custom".into(), Value::Bool(custom));
        if matches!(origin, Origin::Remote(_)) {
            app.insert("command".into(), Value::Null);
        }
    }
    // The settings of Meetings name an engine and a way out. Only the person here reads them.
    if let (Origin::Remote(_), Some(settings)) = (origin, value.get_mut("meetings")) {
        *settings = json(meetings::Settings::default())?;
    }
    // A provider server names where its key goes and holds headers. Another device reads what it is only.
    if let (Origin::Remote(_), Some(servers)) = (origin, value.get_mut("providers").and_then(Value::as_array_mut)) {
        for server in servers {
            let public: serde_json::Map<String, Value> = ["id", "name", "template", "icon", "port"]
                .into_iter()
                .filter_map(|field| Some((field.to_owned(), server.get(field)?.clone())))
                .collect();
            *server = Value::Object(public);
        }
    }
    Ok(value)
}

fn json<T: Serialize>(value: T) -> Result<Value, &'static str> {
    serde_json::to_value(value).map_err(|_| "workerUnavailable")
}

/// Saves one change to the preferences. Server-owned fields stay as they are, because only the changed field is written.
fn update(
    app: &AppHandle,
    controller: &Controller,
    change: impl FnOnce(&mut Preferences),
) -> Result<Value, &'static str> {
    let mut tools = controller.lock().map_err(|_| "saveFailed")?;
    let mut preferences = tools.activity.preferences();
    let hide_while_sharing = preferences.hide_while_sharing;
    change(&mut preferences);
    preferences.proxy.sanitize();
    #[cfg(unix)]
    {
        crate::providers::sanitize(&mut preferences.providers);
        let providers = &preferences.providers;
        preferences.proxy.keep_providers(|id| providers.iter().any(|server| server.id == id));
    }
    let proxy = preferences.proxy.clone();
    let presentation_changed = preferences.hide_while_sharing != hide_while_sharing;
    tools.activity.save_preferences(preferences)?;
    tools.proxy.apply_settings(&proxy);
    drop(tools);
    #[cfg(target_os = "macos")]
    if presentation_changed {
        crate::presentation::refresh(app);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, presentation_changed);
    Ok(Value::Null)
}

async fn run(
    request: Request,
    origin: Origin,
    app: &AppHandle,
    controller: &Controller,
) -> Result<Value, &'static str> {
    let locked = |code: &'static str| controller.lock().map_err(move |_| code);
    match request {
        Request::GetPreferences => {
            let preferences = locked("workerUnavailable")?.activity.preferences();
            preferences_view(&preferences, origin)
        }
        Request::GetFirstRun => json(app.state::<FirstRun>().0),
        Request::GetSystemLanguage => {
            #[cfg(target_os = "macos")]
            return json(Some(crate::preferences::system_language()));
            #[cfg(not(target_os = "macos"))]
            json(None::<Language>)
        }
        Request::GetViewer => {
            let preferences = locked("workerUnavailable")?.activity.preferences();
            json(serde_json::json!({
                "language": preferences.language,
                "theme": preferences.theme,
            }))
        }
        Request::GetSession => {
            #[cfg(unix)]
            return session(app, origin).await;
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::GetFileShare => {
            #[cfg(unix)]
            return Ok(origin.peer().map_or_else(
                || serde_json::json!({ "on": false }),
                |peer| app.state::<crate::remote::service::Service>().files_share(peer),
            ));
            #[cfg(not(unix))]
            Err("unsupported")
        }
        request @ (Request::ListFiles { .. }
        | Request::StatFile { .. }
        | Request::ReadFileChunk { .. }
        | Request::BeginUpload { .. }
        | Request::WriteFileChunk { .. }
        | Request::FinishUpload { .. }
        | Request::CancelUpload { .. }
        | Request::MakeFolder { .. }
        | Request::DeleteEntry { .. }
        | Request::RenameEntry { .. }) => {
            #[cfg(unix)]
            {
                // Only a paired device has files here. The grant is read again now, so a grant that ended
                // or lost its write mode a moment ago refuses this request too.
                let peer = origin.peer().ok_or("notPermitted")?.to_owned();
                let app = app.clone();
                return tauri::async_runtime::spawn_blocking(move || {
                    app.state::<crate::remote::service::Service>()
                        .files_for(&peer)?
                        .run(request)
                })
                .await
                .map_err(|_| "workerUnavailable")?;
            }
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
        Request::GrantFiles { id, scope, folders, mode, minutes } => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || {
                    let service = app.state::<crate::remote::service::Service>();
                    let view = service.grant_files(&id, scope, &folders, mode, minutes)?;
                    // macOS asks about Desktop, Documents, and the like on the first read, so the
                    // person at this device answers now instead of when the other device browses.
                    let privacy = service.files_privacy(&view);
                    let mut value = json(view)?;
                    value["privacy"] = json(privacy)?;
                    Ok(value)
                }
            })
            .await
            .map_err(|_| "workerUnavailable")?;
            #[cfg(not(unix))]
            {
                let _ = (id, scope, folders, mode, minutes);
                Err("unsupported")
            }
        }
        Request::RevokeFiles { id } => {
            #[cfg(unix)]
            return app
                .state::<crate::remote::service::Service>()
                .revoke_files(&id)
                .map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::PickFiles => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || crate::remote::pick::files(&app)
                })
                .await
                .map_err(|_| "workerUnavailable")??,
            );
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::PickFolder => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || crate::remote::pick::folder(&app)
                })
                .await
                .map_err(|_| "workerUnavailable")??,
            );
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::PickSaveFile { name } => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || crate::remote::pick::save(&app, &name)
                })
                .await
                .map_err(|_| "workerUnavailable")??,
            );
            #[cfg(not(unix))]
            {
                let _ = name;
                Err("unsupported")
            }
        }
        Request::QueueUpload { id, root, path, files } => {
            #[cfg(unix)]
            {
                app.state::<crate::remote::service::Service>()
                    .device(&id)
                    .ok_or("notPermitted")?;
                app
                    .state::<crate::remote::transfers::Transfers>()
                    .queue_uploads(&id, &root, &path, &files)
                    .map(|()| Value::Null)
            }
            #[cfg(not(unix))]
            {
                let _ = (id, root, path, files);
                Err("unsupported")
            }
        }
        Request::QueueDownload { id, root, paths, destination } => {
            #[cfg(unix)]
            {
                app.state::<crate::remote::service::Service>()
                    .device(&id)
                    .ok_or("notPermitted")?;
                app
                    .state::<crate::remote::transfers::Transfers>()
                    .queue_downloads(&id, &root, &paths, &destination)
                    .map(|()| Value::Null)
            }
            #[cfg(not(unix))]
            {
                let _ = (id, root, paths, destination);
                Err("unsupported")
            }
        }
        Request::OpenRemoteFile { id, root, path } => {
            #[cfg(unix)]
            {
                app.state::<crate::remote::service::Service>()
                    .device(&id)
                    .ok_or("notPermitted")?;
                let base = app.path().app_config_dir().map_err(|_| "remoteIo")?;
                let folder = crate::remote::transfers::open_folder(&base)?;
                app
                    .state::<crate::remote::transfers::Transfers>()
                    .queue_open(&id, &root, &path, &folder)
                    .map(|()| Value::Null)
            }
            #[cfg(not(unix))]
            {
                let _ = (id, root, path);
                Err("unsupported")
            }
        }
        Request::GetTransfers => {
            #[cfg(unix)]
            return Ok(app.state::<crate::remote::transfers::Transfers>().list());
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::StopTransfer { id } => {
            #[cfg(unix)]
            {
                app.state::<crate::remote::transfers::Transfers>().stop(id);
                Ok(Value::Null)
            }
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::ClearTransfers => {
            #[cfg(unix)]
            {
                app.state::<crate::remote::transfers::Transfers>().clear();
                Ok(Value::Null)
            }
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::OpenRemoteWindow { id } => {
            #[cfg(unix)]
            return crate::remote::window::open(app, &id).map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::GrantShell { id, minutes } => {
            #[cfg(unix)]
            return json(app.state::<crate::remote::service::Service>().grant_shell(&id, minutes)?);
            #[cfg(not(unix))]
            {
                let _ = (id, minutes);
                Err("unsupported")
            }
        }
        Request::RevokeShell { id } => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().revoke_shell(&id)
            })
            .await
            .map_err(|_| "workerUnavailable")?
            .map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::DismissKeysWarning { id } => {
            #[cfg(unix)]
            return app
                .state::<crate::remote::service::Service>()
                .dismiss_warning(id)
                .map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::GetScreenSharing => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::screen::status)
                    .await
                    .map_err(|_| "workerUnavailable")?,
            );
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::EnableScreenSharing => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::screen::enable)
                    .await
                    .map_err(|_| "screenChangeFailed")??,
            );
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::OpenFullDiskAccess => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking(crate::remote::files::open_full_disk_access)
                .await
                .map_err(|_| "privacySettingsFailed")?
                .map(|()| Value::Null);
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::OpenScreenSharingSettings => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking(crate::remote::screen::open_settings)
                .await
                .map_err(|_| "sharingSettingsFailed")?
                .map(|()| Value::Null);
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::OpenScreen { id } => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().open_screen(&id)
            })
            .await
            .map_err(|_| "screenOpenFailed")?
            .map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::OpenShell { id } => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().open_shell(&id)
            })
            .await
            .map_err(|_| "terminalFailed")?
            .map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::ShellCommand { id, copy } => {
            #[cfg(unix)]
            return {
                let line = tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || app.state::<crate::remote::service::Service>().shell_command(&id)
                })
                .await
                .map_err(|_| "terminalFailed")??;
                answer_line(line, copy)
            };
            #[cfg(not(unix))]
            {
                let _ = (id, copy);
                Err("unsupported")
            }
        }
        Request::TestActionCommand { command } => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().test_action(&command)
            })
            .await
            .map_err(|_| "terminalFailed")?
            .map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = command;
                Err("unsupported")
            }
        }
        Request::ActionCommandLine { command, copy } => {
            #[cfg(unix)]
            return crate::remote::shell::action_line(&crate::actions::login_shell(), &command)
                .and_then(|line| answer_line(line, copy));
            #[cfg(not(unix))]
            {
                let _ = (command, copy);
                Err("unsupported")
            }
        }
        Request::CopyText { text } => crate::clipboard::write(&text).map(|()| Value::Null),
        // `dispatch` answers it for the window that sent it. Here there is no window, and a device is refused before.
        Request::WindowReady => Err("notPermitted"),
        Request::ListNotifications => json(app.state::<inbox::Inbox>().list()),
        Request::DismissNotifications { ids } => {
            inbox::validate_ids(&ids)?;
            if app.state::<inbox::Inbox>().dismiss(&ids)? {
                inbox::changed(app);
            }
            Ok(Value::Null)
        }
        Request::DismissNotificationRoute { route, kind } => {
            inbox::validate_route(&route)?;
            inbox::dismiss_route(app, &route, kind);
            Ok(Value::Null)
        }
        Request::ClearNotifications => {
            if app.state::<inbox::Inbox>().clear()? {
                inbox::changed(app);
            }
            Ok(Value::Null)
        }
        Request::RecordNotification { kind, key, params, route } => {
            let entry = inbox::validate(inbox::NewEntry {
                kind: match kind {
                    WebNotificationKind::Error => inbox::Kind::Error,
                    WebNotificationKind::Info => inbox::Kind::Info,
                },
                key,
                params,
                route,
                // A problem that a view shows stays while the view shows it, and that view takes it away.
                live: matches!(kind, WebNotificationKind::Error),
            })?;
            // The panel already shows it, so it neither sounds nor shows a banner.
            inbox::record(app, entry, inbox::Alert::No, inbox::Repeat::Allow);
            Ok(Value::Null)
        }
        Request::SetNotificationPreferences { mode, sound, sound_name } => update(app, controller, |p| {
            p.notifications = NotificationSettings { mode, sound, sound_name };
        }),
        request @ (Request::MailboxPut { .. }
        | Request::MailboxPutSecret { .. }
        | Request::MailboxPollSecrets
        | Request::MailboxCopySecret { .. }
        | Request::MailboxBegin { .. }
        | Request::MailboxWrite { .. }
        | Request::MailboxFinish { .. }
        | Request::MailboxAbort { .. }
        | Request::MailboxPoll
        | Request::MailboxRead { .. }
        | Request::MailboxAck { .. }
        | Request::MailboxList { .. }
        | Request::MailboxSummary
        | Request::MailboxCheck { .. }
        | Request::MailboxSendText { .. }
        | Request::MailboxSendPaths { .. }
        | Request::MailboxCancel { .. }
        | Request::MailboxRetry { .. }
        | Request::MailboxRemove { .. }
        | Request::MailboxClear { .. }
        | Request::MailboxMarkRead { .. }
        | Request::MailboxReveal { .. }
        | Request::MailboxOpen { .. }
        | Request::MailboxSetFolder { .. }) => {
            #[cfg(unix)]
            {
                let app = app.clone();
                return tauri::async_runtime::spawn_blocking(move || crate::remote::mailbox::run(&app, origin, request))
                    .await
                    .map_err(|_| "workerUnavailable")?;
            }
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
        Request::GetNotificationPermission => {
            #[cfg(target_os = "macos")]
            return tauri::async_runtime::spawn_blocking(crate::notifications::permission)
                .await
                .map(|status| Value::String(status.into()))
                .map_err(|_| "workerUnavailable");
            #[cfg(not(target_os = "macos"))]
            Ok(Value::String("unknown".into()))
        }
        Request::RequestNotificationPermission => {
            #[cfg(target_os = "macos")]
            {
                crate::notifications::request_permission(app);
                Ok(Value::Null)
            }
            #[cfg(not(target_os = "macos"))]
            Err("unsupported")
        }
        Request::OpenNotificationSettings => {
            #[cfg(target_os = "macos")]
            return crate::notifications::open_settings(&app.config().identifier).map(|()| Value::Null);
            #[cfg(not(target_os = "macos"))]
            Err("unsupported")
        }
        Request::PlayNotificationSound { sound_name } => {
            #[cfg(target_os = "macos")]
            {
                crate::notifications::play(app, sound_name);
                Ok(Value::Null)
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = sound_name;
                Err("unsupported")
            }
        }
        Request::GetTailnetAddress => {
            #[cfg(unix)]
            return json(crate::remote::authorized_keys::tailnet_address(&crate::proxy::own_interfaces()).map(|address| address.to_string()));
            #[cfg(not(unix))]
            json(None::<String>)
        }
        Request::CheckDevice { id } => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().check_device(&id)
            })
            .await
            .map_err(|_| "workerUnavailable")?
            .map(Value::Bool);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::RemoteCall { id, request } => {
            let parsed: Request =
                serde_json::from_value(request.clone()).map_err(|_| "badRequest")?;
            if !parsed.may_be_called_remotely() {
                return Err("notPermitted");
            }
            forward(app, &id, request, parsed.may_wait_for_person()).await
        }
        Request::ListApplications => json(
            tauri::async_runtime::spawn_blocking(apps::list)
                .await
                .map_err(|_| "workerUnavailable")??,
        ),
        Request::GetAppIcon { bundle_id } => json(serde_json::json!({
            "png": tauri::async_runtime::spawn_blocking(move || apps::icon_base64(&bundle_id))
                .await
                .map_err(|_| "appIconFailed")??,
        })),
        Request::OpenApplication { bundle_id } => {
            tauri::async_runtime::spawn_blocking(move || apps::open(&bundle_id))
                .await
                .map_err(|_| "appOpenFailed")?
                .map(|()| Value::Null)
        }
        request @ (Request::ListActions
        | Request::CreateAction { .. }
        | Request::UpdateAction { .. }
        | Request::DeleteAction { .. }
        | Request::RunAction { .. }
        | Request::GetActionRun { .. }
        | Request::StopActionRun { .. }
        | Request::ScheduleAction { .. }
        | Request::ClearSchedule { .. }) => {
            #[cfg(unix)]
            return crate::actions::handle(app, origin, request);
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
        Request::GetCachedIcon { id, bundle_id, version } => {
            #[cfg(unix)]
            {
                let app = app.clone();
                let path = tauri::async_runtime::spawn_blocking(move || {
                    app.state::<crate::remote::service::Service>()
                        .cached_icon(&id, &bundle_id, &version)
                })
                .await
                .map_err(|_| "workerUnavailable")??;
                json(serde_json::json!({ "path": path }))
            }
            #[cfg(not(unix))]
            {
                let _ = (id, bundle_id, version);
                Err("unsupported")
            }
        }
        Request::SetHubShare { id, share } => {
            #[cfg(unix)]
            {
                let app = app.clone();
                return tauri::async_runtime::spawn_blocking(move || {
                    app.state::<crate::remote::service::Service>().set_hub_share(&id, &share).map(|()| Value::Null)
                })
                .await
                .map_err(|_| "workerUnavailable")?;
            }
            #[cfg(not(unix))]
            {
                let _ = (id, share);
                Err("unsupported")
            }
        }
        Request::SetHubShares { shares } => {
            #[cfg(unix)]
            {
                // Only the device that controls this one sends it, never the person here.
                let hub = origin.peer().ok_or("notPermitted")?.to_owned();
                let service = app.state::<crate::remote::service::Service>();
                let outcome = service.set_hub_shares(&hub, shares);
                let entry = crate::remote::log::Entry::new(Some(&hub), None, "hubSharesSet", outcome.as_ref().err().copied().unwrap_or("ok"));
                service.record(entry);
                if outcome.is_ok() {
                    // The route lists show the group of the hub at once, with no refresh.
                    let _ = tauri::Emitter::emit_to(app, "main", crate::remote::hub_channels::CHANGED_EVENT, ());
                }
                outcome.map(|_| Value::Null)
            }
            #[cfg(not(unix))]
            {
                let _ = shares;
                Err("unsupported")
            }
        }
        Request::GetHubShares => {
            #[cfg(unix)]
            {
                use crate::remote::stream::Service as Shared;
                let service = app.state::<crate::remote::service::Service>();
                let list: Vec<Value> = service
                    .hub_shares()
                    .into_iter()
                    .map(|(hub, name, shares)| {
                        // Whether the hub serves each service now, so the list can say "not ready".
                        let ready: serde_json::Map<String, Value> = std::iter::once(Shared::PassThrough)
                            .filter(|_| shares.pass_through)
                            .chain(shares.providers.iter().map(|server| Shared::Provider(server.id.clone())))
                            // A service the hub bridges from another device it controls, by its name `via:<device>:<service>`.
                            .chain(shares.bridged.iter().flat_map(|bridged| {
                                let device = bridged.device.clone();
                                std::iter::once(Shared::bridged(&device, Shared::PassThrough))
                                    .filter(|_| bridged.pass_through)
                                    .chain(bridged.providers.iter().map(move |server| Shared::bridged(&device, Shared::Provider(server.id.clone()))))
                                    .collect::<Vec<_>>()
                            }))
                            .map(|shared| (shared.argument(), Value::Bool(service.hub_ready(&hub, &shared))))
                            .collect();
                        serde_json::json!({ "hub": hub, "name": name, "shares": shares, "ready": ready })
                    })
                    .collect();
                Ok(Value::Array(list))
            }
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::CheckHubPassThrough { hub, again } => {
            #[cfg(unix)]
            {
                let providers = locked("workerUnavailable")?.providers.clone();
                let app = app.clone();
                return tauri::async_runtime::spawn_blocking(move || {
                    let service = app.state::<crate::remote::service::Service>();
                    if !service.hub_share(&hub).is_some_and(|shares| shares.pass_through) {
                        return Err("hubNotShared");
                    }
                    json(providers.check_hub_pass_through(&hub, again, service.hub_streams()?)?)
                })
                .await
                .map_err(|_| "workerUnavailable")?;
            }
            #[cfg(not(unix))]
            {
                let _ = (hub, again);
                Err("unsupported")
            }
        }
        Request::SetPinnedApps { id, bundle_ids } => {
            #[cfg(unix)]
            return app
                .state::<crate::remote::service::Service>()
                .set_pinned(&id, &bundle_ids)
                .map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = (id, bundle_ids);
                Err("unsupported")
            }
        }
        Request::GetStatuses => json(locked("workerUnavailable")?.statuses()),
        Request::GetLidStatus => json(locked("workerUnavailable")?.lid.status()),
        Request::GetLoginLaunch => {
            #[cfg(target_os = "macos")]
            return json(crate::login_launch::get_login_launch(app.clone())?);
            #[cfg(not(target_os = "macos"))]
            Err("unsupported")
        }
        Request::GetUpdateStatus => {
            #[cfg(target_os = "macos")]
            return json(crate::updates::get_update_status(app.clone()));
            #[cfg(not(target_os = "macos"))]
            Err("unsupported")
        }
        Request::GetActivityAccessibility => json(
            tauri::async_runtime::spawn_blocking(activity::accessibility_status)
                .await
                .unwrap_or("unavailable"),
        ),
        Request::GetProxyNetwork => json(
            tauri::async_runtime::spawn_blocking(proxy::network)
                .await
                .map_err(|_| "workerUnavailable")?,
        ),
        Request::GetProxyPeers => json(locked("workerUnavailable")?.proxy.peers()),
        Request::GetProxyLog => {
            let tools = locked("workerUnavailable")?;
            #[allow(unused_mut)]
            let mut log = tools.proxy.log();
            // The connections of desktop apps that leave through another device's Pass-through, while they run.
            #[cfg(unix)]
            {
                log.extend(tools.providers.connections());
                log.sort_by_key(|entry| std::cmp::Reverse(entry.time));
            }
            json(log)
        }
        Request::GetDevices => {
            let provider_ids = locked("workerUnavailable")?.activity.preferences().providers.into_iter().map(|server| server.id).collect();
            #[cfg(unix)]
            let stores = {
                let service = app.state::<crate::remote::service::Service>();
                devices::Stores {
                    controllers: service.controllers(),
                    socket: service.socket(),
                    pairing: service.pairing_state(),
                    devices: service.remote_devices(),
                    leaving: service.leaving_devices(),
                    warnings: service.warnings(),
                    home: service.home(),
                    providers: provider_ids,
                }
            };
            #[cfg(not(unix))]
            let stores = devices::Stores {
                controllers: Vec::new(),
                socket: devices::Socket::unavailable("unsupported"),
                pairing: devices::Pairing::closed(),
                devices: Vec::new(),
                leaving: Vec::new(),
                warnings: Vec::new(),
                home: None,
                providers: provider_ids,
            };
            json(
                tauri::async_runtime::spawn_blocking(move || {
                    #[cfg(unix)]
                    let access = crate::remote::access::status();
                    #[cfg(not(unix))]
                    let access = devices::RemoteAccess::unavailable();
                    devices::overview(stores, access)
                })
                .await
                .map_err(|_| "workerUnavailable")?,
            )
        }
        Request::DisableRemoteAccess => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::access::disable_remote_access)
                    .await
                    .map_err(|_| "remoteAccessChangeFailed")??,
            );
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::EnableRemoteAccess => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::access::enable_remote_access)
                    .await
                    .map_err(|_| "remoteAccessChangeFailed")??,
            );
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::OpenSharingSettings => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking(crate::remote::access::open_sharing_settings)
                .await
                .map_err(|_| "sharingSettingsFailed")?
                .map(|()| Value::Null);
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::DiscoverDevices => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::discovery::discover)
                    .await
                    .map_err(|_| "workerUnavailable")??,
            );
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::GetRemoteLog => {
            #[cfg(unix)]
            return json(app.state::<crate::remote::service::Service>().log()?);
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::SetPeerPermissions { id, level, screen } => {
            #[cfg(unix)]
            {
                let lost = app
                    .state::<crate::remote::service::Service>()
                    .set_permissions(&id, level, screen)?;
                // A device that lost Actions keeps no schedule and no run.
                if lost.contains(&Capability::Actions) {
                    crate::actions::forget_peer(app, Some(&id));
                }
                // A device that lost the mailbox finds nothing waiting for it any more.
                if lost.contains(&Capability::Mailbox) {
                    if let Some(mailbox) = app.try_state::<crate::remote::mailbox::Shared>() {
                        mailbox.revoke_peer(&id);
                    }
                }
                Ok(Value::Null)
            }
            #[cfg(not(unix))]
            {
                let _ = (id, level, screen);
                Err("unsupported")
            }
        }
        // A device removed here, or a device that controlled this one and ends its own access from there.
        request @ (Request::RemovePeer { .. } | Request::LeaveDevice) => {
            #[cfg(unix)]
            {
                let leaving = matches!(request, Request::LeaveDevice);
                let id = match request {
                    Request::RemovePeer { id } => id,
                    _ => origin.peer().ok_or("notPermitted")?.to_owned(),
                };
                let app = app.clone();
                let remove = move || {
                    let name = app.state::<crate::remote::service::Service>().peer_name(&id);
                    let removed = app.state::<crate::remote::service::Service>().remove_peer(&id);
                    // A device that ended its own access says so once in the bell. Its name came from that device.
                    if let (true, Ok(()), Some(name)) = (leaving, &removed, name) {
                        inbox::record(
                            &app,
                            inbox::NewEntry {
                                kind: inbox::Kind::Info,
                                key: "peerLeft".into(),
                                params: [("name".to_owned(), inbox::preview(&name))].into(),
                                route: Some("devices".into()),
                                live: false,
                            },
                            inbox::Alert::No,
                            inbox::Repeat::Allow,
                        );
                    }
                    // The schedules of a device go with its access, even when its line could not be removed.
                    crate::actions::forget_peer(&app, Some(&id));
                    // So does its mailbox.
                    crate::remote::mailbox::forget(&app, &crate::remote::mailbox::Party::Peer(id.clone()));
                    if leaving {
                        let _ = tauri::Emitter::emit_to(&app, "main", "peers-changed", ());
                    }
                    removed
                };
                if leaving {
                    // The answer goes first: removing the device ends the session that carries it.
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(300));
                        let _ = remove();
                    });
                    return Ok(Value::Null);
                }
                return tauri::async_runtime::spawn_blocking(remove).await.map_err(|_| "workerUnavailable")?.map(|()| Value::Null);
            }
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
        // Opening a window and changing what it grants share one arm: both reach the pairing of the service.
        request @ (Request::OpenPairing { .. } | Request::SetPairingPermissions { .. }) => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || {
                    let service = app.state::<crate::remote::service::Service>();
                    match request {
                        Request::OpenPairing { level, screen } => json(service.open_pairing(level, screen)?),
                        Request::SetPairingPermissions { level, screen } => {
                            service.set_pairing_permissions(level, screen).map(|()| Value::Null)
                        }
                        _ => Err("workerUnavailable"),
                    }
                }
            })
            .await
            .map_err(|_| "workerUnavailable")?;
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
        Request::ClosePairing => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().close_pairing()
            })
            .await
            .map_err(|_| "workerUnavailable")?
            .map(|()| Value::Null);
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::PairDevice { user, host, port, code } => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || {
                        app.state::<crate::remote::service::Service>()
                            .pair_device(&user, &host, port, &code)
                    }
                })
                .await
                .map_err(|_| "workerUnavailable")??,
            );
            #[cfg(not(unix))]
            {
                let _ = (user, host, port, code);
                Err("unsupported")
            }
        }
        // Forgetting a device, and bringing back or dropping one forgotten while it was out of reach.
        request @ (Request::ForgetDevice { .. } | Request::UndoForgetDevice { .. } | Request::DropForgetDevice { .. }) => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || {
                        let service = app.state::<crate::remote::service::Service>();
                        let id = match request {
                            Request::UndoForgetDevice { id } => return service.undo_forget(&id).map(|()| None),
                            Request::DropForgetDevice { id } => return service.drop_forget(&id).map(|()| None),
                            Request::ForgetDevice { id } => id,
                            _ => return Err("workerUnavailable"),
                        };
                        let forgotten = service.forget_device(&id);
                        // The window of a device that is forgotten has nothing left to talk to.
                        crate::remote::window::close(&app, &id);
                        // So are the transfers that were on their way to it, and its mailbox.
                        crate::remote::mailbox::forget(&app, &crate::remote::mailbox::Party::Device(id.clone()));
                        app.state::<crate::remote::transfers::Transfers>().stop_device(&id);
                        forgotten.map(Some)
                    }
                })
                .await
                .map_err(|_| "workerUnavailable")??,
            );
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
        Request::CutAllAccess => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || {
                    let peers: Vec<String> = app.state::<crate::remote::service::Service>().controllers().into_iter().map(|peer| peer.id).collect();
                    let cut = app.state::<crate::remote::service::Service>().cut_all();
                    crate::actions::forget_peer(&app, None);
                    for peer in peers {
                        crate::remote::mailbox::forget(&app, &crate::remote::mailbox::Party::Peer(peer));
                    }
                    cut
                }
            })
            .await
            .map_err(|_| "workerUnavailable")?
            .map(|()| Value::Null);
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::DetectProxyApps => json(
            tauri::async_runtime::spawn_blocking(proxy::detect)
                .await
                .map_err(|_| "workerUnavailable")?,
        ),
        Request::ListCaffeinateProcesses => json(
            tauri::async_runtime::spawn_blocking(caffeinate::list_processes)
                .await
                .map_err(|_| "caffeinateProcessListFailed")??,
        ),
        Request::CheckForUpdate => {
            #[cfg(target_os = "macos")]
            return json(crate::updates::check_for_update(app.clone()).await?);
            #[cfg(not(target_os = "macos"))]
            Err("unsupported")
        }
        Request::RestartToUpdate => {
            #[cfg(target_os = "macos")]
            return json(crate::updates::restart_to_update(app.clone()).await?);
            #[cfg(not(target_os = "macos"))]
            Err("unsupported")
        }
        Request::SetLanguage { language } => update(app, controller, |p| p.language = language),
        Request::SetTheme { theme } => update(app, controller, |p| p.theme = theme),
        Request::SetActivityRun { run } => {
            run.validate(&RunMode::ALL)?;
            update(app, controller, |p| p.activity_run = run)
        }
        Request::SetActivityAwake { awake } => update(app, controller, |p| p.activity_awake = awake),
        Request::SetSchedule { schedule } => update(app, controller, |p| p.schedule = schedule),
        Request::SetQuickStart { tool, include } => update(app, controller, |p| match tool {
            ToolId::Activity => p.quick_start.activity = include,
            ToolId::Caffeinate => p.quick_start.caffeinate = include,
            ToolId::Proxy => p.quick_start.proxy = include,
            ToolId::Meetings => p.quick_start.meetings = include,
        }),
        Request::SetStartToolsOnLaunch { enabled } => {
            update(app, controller, |p| p.start_tools_on_launch = enabled)
        }
        Request::SetHideWhileSharing { enabled } => {
            update(app, controller, |p| p.hide_while_sharing = enabled)
        }
        Request::SetPinnedTools { tools } => {
            // Known tools only (the type), each once, and no more than there are tools.
            if tools.len() > 4 || tools.iter().enumerate().any(|(at, tool)| tools[..at].contains(tool)) {
                return Err("saveFailed");
            }
            let names = tools
                .iter()
                .map(|tool| match tool {
                    ToolId::Activity => "activity",
                    ToolId::Caffeinate => "caffeinate",
                    ToolId::Proxy => "proxy",
                    ToolId::Meetings => "meetings",
                })
                .map(String::from)
                .collect();
            update(app, controller, |p| p.pinned = names)
        }
        Request::GetMeetingLive => meetings::floating::live(app, controller),
        Request::SetMeetingWindow { mode, size } => json(meetings::floating::set_layout(app, mode, size)),
        Request::ShowMeetingWindow => {
            meetings::floating::show(app);
            Ok(Value::Null)
        }
        Request::OpenMeetingPrivacySettings { permission } => {
            let pane = match permission {
                MeetingPermission::Microphone => crate::platform::Pane::Microphone,
                MeetingPermission::ScreenRecording => crate::platform::Pane::ScreenRecording,
            };
            app.state::<crate::platform::System>().settings.open(pane)?;
            Ok(Value::Null)
        }
        Request::HideMeetingWindow => {
            meetings::floating::hide(app);
            Ok(Value::Null)
        }
        Request::OpenProxyInstallPage { client } => open_install_page(app.state::<crate::platform::System>().web_page.as_ref(), &client),
        Request::OpenMeetingPlanPage { plan } => {
            app.state::<crate::platform::System>().web_page.open(&meetings::engine::plans::sign_in_page(plan))?;
            Ok(Value::Null)
        }
        Request::CopyMeetingText { text } => crate::clipboard::write_concealed(&text).map(|()| Value::Null),
        Request::OpenMeetingInApp { id } => {
            if !meetings::model::valid_id(&id) {
                return Err("badRequest");
            }
            meetings::floating::open_in_app(app, &id)?;
            Ok(Value::Null)
        }
        Request::ExportMeeting { id, language } => {
            if !meetings::model::valid_id(&id) {
                return Err("badRequest");
            }
            meetings::export_to_file(app, controller, &id, language)
        }
        request @ (Request::GetMeetingsState
        | Request::OpenMeetingAudioSettings
        | Request::StartMeetingRecording
        | Request::StopMeetingRecording
        | Request::PauseMeetingRecording { .. }
        | Request::MarkMeetingMoment
        | Request::AnswerMeetingPrompt { .. }
        | Request::SaveMeetingsSettings { .. }
        | Request::SetMeetingEngine { .. }
        | Request::TestMeetingEngine { .. }
        | Request::StartMeetingPlanSignIn { .. }
        | Request::CancelMeetingPlanSignIn
        | Request::PollMeetingPlanSignIn
        | Request::SignOutMeetingPlan { .. }
        | Request::UpdateMeetingSummary { .. }
            | Request::RegenerateMeetingSummary { .. }
            | Request::ListMeetingModels { .. }
        | Request::DownloadMeetingModel { .. }
        | Request::PauseMeetingModel { .. }
        | Request::CancelMeetingModel { .. }
        | Request::DeleteMeetingModel { .. }
        | Request::UnlockMeetings
        | Request::LockMeetings
        | Request::CreateMeetingRecoveryPhrase
        | Request::RecoverMeetings { .. }
        | Request::ListMeetings { .. }
        | Request::GetMeeting { .. }
        | Request::SearchMeetings { .. }
        | Request::UpdateMeeting { .. }
        | Request::DeleteMeeting { .. }
        | Request::KeepOnlyMeetingSummary { .. }
        | Request::SaveMeetingFolders { .. }
        | Request::CopyMeeting { .. }
        | Request::ListMeetingVoices
        | Request::RenameMeetingVoice { .. }
        | Request::DeleteMeetingVoice { .. }
        | Request::GetMyMeetingVoice
        | Request::ListMyMeetingVoiceInputs
        | Request::OpenMyMeetingVoice { .. }
        | Request::AskMeetingMicrophone
        | Request::StartMyMeetingVoice
        | Request::FinishMyMeetingVoice
        | Request::CloseMyMeetingVoice
        | Request::WatchMyMeetingVoice
        | Request::CancelMyMeetingVoice
        | Request::DeleteMyMeetingVoice
        | Request::GetMeetingGlossary
        | Request::SaveMeetingGlossary { .. }
        | Request::NameMeetingSpeaker { .. }
        | Request::RejectMeetingName { .. }) => {
            // The unlock asks for Touch ID or the password. The prompt takes the focus, and the system gives it to
            // another app when it closes, so the panel takes it back (only when the person asked from the panel).
            let prompts = matches!(request, Request::UnlockMeetings | Request::CreateMeetingRecoveryPhrase | Request::AskMeetingMicrophone) && matches!(origin, Origin::Local);
            let focused = prompts && app.get_webview_window("main").is_some_and(|main| main.is_focused().unwrap_or(false));
            let result = meetings::run(request, controller, matches!(origin, Origin::Remote(_)));
            if focused {
                crate::reveal::refocus(app, "main");
            }
            result
        }
        Request::SetSeenVersion { version } => {
            update(app, controller, |p| p.seen_version = version)
        }
        Request::SaveCaffeinateSettings { settings } => {
            json(locked("saveFailed")?.save_caffeinate_settings(settings)?)
        }
        Request::SetProxyRole { role } => update(app, controller, |p| p.proxy.role = role),
        Request::SetProxyPort { port } => {
            #[cfg(unix)]
            if locked("saveFailed")?.activity.preferences().providers.iter().any(|server| server.port == port) {
                return Err("providerPortTaken");
            }
            update(app, controller, |p| p.proxy.port = port)
        }
        Request::SetRemotePower { allowed } => update(app, controller, |p| p.proxy.remote_power = allowed),
        Request::SetToolActive { tool, active } => {
            let mut tools = locked("workerUnavailable")?;
            tools.set_active(tool, active);
            let statuses = tools.statuses();
            drop(tools);
            // A device that turns the Pass-through of this Mac on or off leaves a security event.
            #[cfg(unix)]
            if let (ToolId::Proxy, Some(peer)) = (tool, origin.peer()) {
                let outcome = if active { statuses.proxy.error.unwrap_or("ok") } else { "ok" };
                let event = if active { "passThroughOn" } else { "passThroughOff" };
                app.state::<crate::remote::service::Service>().record(crate::remote::log::Entry::new(Some(peer), None, event, outcome));
            }
            json(statuses)
        }
        Request::SetLoginLaunch { enabled } => {
            #[cfg(target_os = "macos")]
            return json(crate::login_launch::set_login_launch(app.clone(), enabled)?);
            #[cfg(not(target_os = "macos"))]
            {
                let _ = enabled;
                Err("unsupported")
            }
        }
        Request::SetLidMode { mode } => set_lid_mode(origin, controller, mode).await,
        Request::LaunchProxyApp { id } => {
            let settings = locked("proxyLaunchFailed")?.activity.preferences().proxy;
            #[cfg(unix)]
            match settings.apps.iter().find(|entry| entry.id == id).map(|entry| entry.route.clone()) {
                Some(proxy::Route::DevicePlan { device }) => {
                    return pass_through_route(app, controller, &settings, &id, Through::Device(device), Mode::Open).await.map(|_| Value::Null)
                }
                Some(proxy::Route::HubPassThrough { hub, via }) => {
                    return pass_through_route(app, controller, &settings, &id, Through::Hub(hub, via), Mode::Open).await.map(|_| Value::Null)
                }
                _ => {}
            }
            json(
                tauri::async_runtime::spawn_blocking(move || proxy::launch(&settings, &id))
                    .await
                    .map_err(|_| "proxyLaunchFailed")??,
            )
        }
        Request::GetLostLaunches => {
            #[cfg(unix)]
            return json(locked("workerUnavailable")?.providers.lost());
            #[cfg(not(unix))]
            json(Vec::<()>::new())
        }
        Request::GetLinkStreams => {
            #[cfg(unix)]
            return json(app.state::<crate::remote::service::Service>().link_streams());
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::ReopenProxyApp { id } => {
            #[cfg(unix)]
            {
                let (settings, providers) = {
                    let tools = locked("proxyLaunchFailed")?;
                    (tools.activity.preferences().proxy, tools.providers.clone())
                };
                // Only a desktop app whose saved route leaves through another device, and only the launch that lost its port.
                let through = match settings.apps.iter().find(|entry| entry.id == id).map(|entry| entry.route.clone()) {
                    Some(proxy::Route::DevicePlan { device }) => Through::Device(device),
                    Some(proxy::Route::HubPassThrough { hub, via }) => Through::Hub(hub, via),
                    _ => return Err("reopenNothing"),
                };
                let client = id.clone();
                tauri::async_runtime::spawn_blocking(move || providers.quit_lost(&client, &proxy::SystemDesktop))
                    .await
                    .map_err(|_| "proxyLaunchFailed")??;
                return pass_through_route(app, controller, &settings, &id, through, Mode::Open).await.map(|_| Value::Null);
            }
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::SaveProxyApps { apps } => update(app, controller, |p| p.proxy.apps = apps),
        Request::RequestActivityAccessibility => json(
            tauri::async_runtime::spawn_blocking(activity::request_accessibility)
                .await
                .map_err(|_| "accessibilityRequestFailed")??,
        ),
        request @ (Request::GetProviderTemplates
        | Request::GetProviderServers
        | Request::SuggestProviderPort
        | Request::SaveProviderServer { .. }
        | Request::DeleteProviderServer { .. }
        | Request::SetProviderKey { .. }
        | Request::HasProviderKey { .. }
        | Request::DeleteProviderKey { .. }
        | Request::TestProvider { .. }
        | Request::SetProviderActive { .. }
        | Request::GetProviderLog
        | Request::LaunchWithProvider { .. }
        | Request::GetSharedProviders
        | Request::ListProviderModels { .. }
        | Request::CheckPassThrough { .. }
        | Request::PreviewProxyCommand { .. }
        | Request::CopyProxyCommand { .. }
        | Request::GetProxyCopies
        | Request::RevokeProxyCopy { .. }) => {
            #[cfg(unix)]
            return providers_request(request, origin, app, controller).await;
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
    }
}

/// Runs a provider request. Keys go to the Keychain and come back as `hasKey` only.
#[cfg(unix)]
async fn providers_request(request: Request, origin: Origin, app: &AppHandle, controller: &Controller) -> Result<Value, &'static str> {
    use crate::providers;
    use crate::remote::service::Service;
    let (preferences, providers) = {
        let tools = controller.lock().map_err(|_| "workerUnavailable")?;
        (tools.activity.preferences(), tools.providers.clone())
    };
    let find = |id: &str| {
        preferences
            .providers
            .iter()
            .find(|server| server.id == id)
            .cloned()
            .ok_or("providerInvalid")
    };
    let blocking = |work: Box<dyn FnOnce() -> Result<Value, &'static str> + Send>| async move {
        tauri::async_runtime::spawn_blocking(work)
            .await
            .map_err(|_| "workerUnavailable")?
    };
    match request {
        Request::GetProviderTemplates => json(providers::TEMPLATES),
        Request::GetProviderServers => {
            let servers = preferences.providers;
            blocking(Box::new(move || {
                if matches!(origin, Origin::Remote(_)) {
                    return json(providers.public(&servers));
                }
                let statuses = providers.statuses(&servers);
                let mut list = Vec::new();
                for (server, status) in servers.iter().zip(statuses) {
                    let mut value = json(server)?;
                    if let Some(object) = value.as_object_mut() {
                        object.insert("on".into(), Value::Bool(status.on));
                        object.insert("hasKey".into(), Value::Bool(providers.has_key(&server.id).unwrap_or(false)));
                        object.insert("sessions".into(), json(status.sessions)?);
                        object.insert("error".into(), json(status.error)?);
                        object.insert("elapsedSeconds".into(), json(status.elapsed_seconds)?);
                    }
                    list.push(value);
                }
                Ok(Value::Array(list))
            }))
            .await
        }
        Request::SuggestProviderPort => {
            let (servers, proxy_port) = (preferences.providers, preferences.proxy.port);
            blocking(Box::new(move || json(providers::suggest_port(&servers, proxy_port)))).await
        }
        Request::SaveProviderServer { server } => {
            let (saved, list) = {
                let mut tools = controller.lock().map_err(|_| "saveFailed")?;
                let mut preferences = tools.activity.preferences();
                let proxy_port = preferences.proxy.port;
                let saved = providers::save(&mut preferences.providers, server, proxy_port)?;
                let list = preferences.providers.clone();
                tools.activity.save_preferences(preferences)?;
                (saved, list)
            };
            providers.apply(&list);
            app.state::<Service>().hub_changed();
            json(saved)
        }
        Request::DeleteProviderServer { id } => {
            {
                let mut tools = controller.lock().map_err(|_| "saveFailed")?;
                let mut preferences = tools.activity.preferences();
                let before = preferences.providers.len();
                preferences.providers.retain(|server| server.id != id);
                if preferences.providers.len() == before {
                    return Err("providerInvalid");
                }
                // A client that used it falls back to its own plan.
                preferences.proxy.keep_providers(|provider| provider != id);
                tools.activity.save_preferences(preferences)?;
            }
            app.state::<Service>().hub_changed();
            blocking(Box::new(move || providers.delete_server(&id).map(|()| Value::Null))).await
        }
        Request::SetProviderKey { id, key } => {
            find(&id)?;
            blocking(Box::new(move || providers.set_key(&id, &key).map(|()| Value::Null))).await
        }
        Request::HasProviderKey { id } => {
            find(&id)?;
            blocking(Box::new(move || providers.has_key(&id).map(Value::Bool))).await
        }
        Request::DeleteProviderKey { id } => {
            find(&id)?;
            blocking(Box::new(move || providers.delete_key(&id).map(|()| Value::Null))).await
        }
        Request::TestProvider { server, key } => {
            // The draft is checked like a saved server, except for its port, which a Test does not use.
            let mut draft = server.clone();
            draft.id = String::new();
            draft.port = providers::FIRST_PORT;
            let draft = draft.validated(&[], &[])?;
            let saved = preferences.providers.iter().find(|saved| saved.id == server.id).cloned();
            blocking(Box::new(move || json(providers.test(&draft, saved.as_ref(), key.as_deref())?))).await
        }
        Request::SetProviderActive { id, active } => {
            let server = find(&id)?;
            let servers = preferences.providers.clone();
            let peer = origin.peer().map(str::to_owned);
            let app = app.clone();
            blocking(Box::new(move || {
                let outcome = if active { providers.start(&server) } else { let _: () = providers.stop(&server.id);
                Ok(()) };
                // A device that turns a gateway of this Mac on or off leaves a security event.
                if let Some(peer) = peer {
                    app.state::<Service>().record(gateway_event(&peer, &server.id, active, outcome.err().unwrap_or("ok")));
                }
                outcome?;
                json(providers.statuses(&servers))
            }))
            .await
        }
        Request::GetProviderLog => json(providers.log()),
        Request::LaunchWithProvider { id, model } => {
            provider_route(app, &preferences, providers, &id, model, Mode::Open).await.map(|_| Value::Null)
        }
        Request::PreviewProxyCommand { id } => {
            let line = route_line(app, controller, &preferences, providers, &id, Mode::Preview).await?;
            json(serde_json::json!({ "line": line.shown, "keyed": line.keyed }))
        }
        Request::CopyProxyCommand { id } => {
            let line = route_line(app, controller, &preferences, providers, &id, Mode::Copy).await?;
            // The full line goes to the pasteboard only, marked so that clipboard managers keep no copy.
            // The answer shows it with its key masked.
            let shown = line.shown.clone();
            let session = line.session.clone();
            blocking(Box::new(move || {
                match line.secret.as_ref().and_then(crate::providers::Secret::as_str) {
                    Some(full) => crate::clipboard::write_concealed(full)?,
                    None => crate::clipboard::write(&line.shown)?,
                }
                Ok(Value::Null)
            }))
            .await?;
            json(serde_json::json!({ "line": shown, "session": session }))
        }
        Request::GetProxyCopies => json(providers.copies()),
        Request::RevokeProxyCopy { id } => providers.revoke_copy(&id).map(|()| Value::Null),
        Request::GetSharedProviders => {
            // Providers covers the provider servers here, and Pass-through its Pass-through. The origin
            // comes from the peers store on each request.
            let (control, use_pass_through) = match origin {
                Origin::Local => (true, true),
                Origin::Remote(permissions) => (
                    permissions.granted.allows(Capability::Providers),
                    permissions.granted.allows(Capability::PassThrough),
                ),
            };
            let servers = preferences.providers;
            let pass_through = controller.lock().map_err(|_| "workerUnavailable")?.proxy.status().mode != "off";
            blocking(Box::new(move || {
                let remote_power = preferences.proxy.remote_power;
            json(SharedProviders { servers: providers.shared(&servers, control), pass_through, control, use_pass_through: Some(use_pass_through), remote_power })
            }))
            .await
        }
        Request::ListProviderModels { id } => {
            let server = find(&id)?;
            blocking(Box::new(move || json(providers.list_models(&server)?))).await
        }
        Request::CheckPassThrough { device, again } => {
            let app = app.clone();
            blocking(Box::new(move || {
                let service = app.state::<Service>();
                // Only a device that this Mac controls, so the kept checks stay bounded.
                service.device(&device).ok_or("notPaired")?;
                json(providers.check_pass_through(&device, again, service.device_streams()?)?)
            }))
            .await
        }
        _ => Err("badRequest"),
    }
}

/// What a route's line is for: opening the client in Terminal, copying it for any terminal, or showing it.
#[cfg(unix)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Open,
    Copy,
    Preview,
}

#[cfg(unix)]
impl Mode {
    /// The delivery of a launch. A copy holds a token of its own, for `app`, while `scope` lasts. An
    /// opened one is written down with the saved `route` of `app`, so a restart can say it lost its way out.
    fn delivery(self, app: &str, scope: crate::providers::Scope, route: &proxy::Route) -> crate::providers::Delivery<'static> {
        use crate::providers::{Copied, Delivery, Owner};
        match self {
            Self::Open => Delivery::Open(&proxy::open_in_terminal, Some(Owner { client: app.to_owned(), route: route.clone() })),
            Self::Copy => Delivery::Copy(Copied::new(app, scope)),
            Self::Preview => Delivery::Preview,
        }
    }
}

/// The line of a client's route. `keyed` says that it holds a key of its own when copied.
#[cfg(unix)]
struct RouteLine {
    shown: String,
    secret: Option<crate::providers::Secret>,
    session: Option<String>,
    keyed: bool,
}

#[cfg(unix)]
impl From<crate::providers::Line> for RouteLine {
    fn from(line: crate::providers::Line) -> Self {
        Self { shown: line.shown, secret: line.secret, session: line.session, keyed: true }
    }
}

/// The line that the saved route of the client `id` runs, to show or to copy. The plan from this Mac
/// is the command itself. Every other route needs a listener of its own and a key, which a copy gets.
#[cfg(unix)]
async fn route_line(
    app: &AppHandle,
    controller: &Controller,
    preferences: &Preferences,
    providers: crate::providers::Providers,
    id: &str,
    mode: Mode,
) -> Result<RouteLine, &'static str> {
    let settings = &preferences.proxy;
    let client_app = settings.apps.iter().find(|entry| entry.id == id).ok_or("proxyLaunchFailed")?;
    let line = match client_app.route.clone() {
        proxy::Route::Plan => {
            let command = proxy::plan_command(settings, id)?;
            RouteLine { shown: command, secret: None, session: None, keyed: false }
        }
        proxy::Route::DevicePlan { device } => pass_through_route(app, controller, settings, id, Through::Device(device), mode).await?.ok_or("proxyLaunchFailed")?,
        proxy::Route::HubPassThrough { hub, via } => pass_through_route(app, controller, settings, id, Through::Hub(hub, via), mode).await?.ok_or("proxyLaunchFailed")?,
        proxy::Route::Provider { .. } | proxy::Route::DeviceProvider { .. } | proxy::Route::HubProvider { .. } => {
            provider_route(app, preferences, providers, id, None, mode).await?.ok_or("proxyLaunchFailed")?.into()
        }
    };
    Ok(line)
}

/// Opens, copies, or shows the client `id` with the provider server of its saved route, through a gateway and a token of its own.
#[cfg(unix)]
async fn provider_route(
    app: &AppHandle,
    preferences: &Preferences,
    providers: crate::providers::Providers,
    id: &str,
    model: Option<String>,
    mode: Mode,
) -> Result<Option<crate::providers::Line>, &'static str> {
    use crate::providers::{launch::Client, Scope};
    use crate::remote::service::Service;
    let blocking = |work: Box<dyn FnOnce() -> Result<Option<crate::providers::Line>, &'static str> + Send>| async move {
        tauri::async_runtime::spawn_blocking(work).await.map_err(|_| "workerUnavailable")?
    };
    let client_app = preferences.proxy.apps.iter().find(|app| app.id == id).ok_or("proxyLaunchFailed")?;
    let id = id.to_owned();
    let client = match (proxy::BuiltIn::of(&client_app.id), &client_app.command) {
        // The desktop apps may not read a per-process environment, so a provider needs a command-line tool.
        (Some(proxy::BuiltIn::ClaudeApp | proxy::BuiltIn::CodexApp), _) => return Err("providerNeedsCode"),
        (Some(proxy::BuiltIn::ClaudeCode), _) => Client::ClaudeCode,
        (Some(proxy::BuiltIn::CodexCode), _) => Client::Codex,
        // A provider leaves from this Mac, so nothing fills in a Pass-through address.
        (None, Some(command)) if command.contains("{server}") => return Err("proxyNamesServer"),
        (None, Some(command)) => Client::Other(command.clone()),
        (None, None) => return Err("proxyLaunchFailed"),
    };
    let chosen = client_app.models.clone();
    let saved_route = client_app.route.clone();
    let find = |server: &str| preferences.providers.iter().find(|saved| saved.id == server).cloned().ok_or("providerInvalid");
    match client_app.route.clone() {
        proxy::Route::Provider { server } => {
            let mut server = find(&server)?;
            let model = with_client_models(&mut server, &chosen, &client, model)?;
            blocking(Box::new(move || {
                let shell = crate::actions::login_shell();
                providers.launch(&server, &client, model.as_deref(), None, &shell.to_string_lossy(), mode.delivery(&id, Scope::Here, &saved_route))
            }))
            .await
        }
        // The device says whether this Mac has Control there now, which lets it use its servers. Its key stays there.
        proxy::Route::DeviceProvider { device, server } => {
            let app = app.clone();
            blocking(Box::new(move || {
                let service = app.state::<Service>();
                let answer = service.forward(&device, &serde_json::json!({ "command": "getSharedProviders" }))?;
                let shared: SharedProviders = serde_json::from_value(answer).map_err(|_| "remoteFailed")?;
                if !shared.control {
                    return Err("providerNotShared");
                }
                let mut stand_in = shared
                    .servers
                    .iter()
                    .find(|shared| shared.id == server)
                    .ok_or("providerNotShared")?
                    .stand_in()?;
                let model = with_client_models(&mut stand_in, &chosen, &client, model)?;
                let streams = service.device_streams()?;
                let shell = crate::actions::login_shell();
                let delivery = mode.delivery(&id, Scope::Device(device.clone()), &saved_route);
                providers.launch_device(&device, &stand_in, &client, model.as_deref(), &shell.to_string_lossy(), delivery, streams)
            }))
            .await
        }
        // The hub said what it shares, with the model names. Its key stays there, or at the device `via`
        // that serves it, which the hub bridges.
        proxy::Route::HubProvider { hub, server, via } => {
            let app = app.clone();
            blocking(Box::new(move || {
                use crate::remote::stream::Service as Shared;
                let service = app.state::<Service>();
                let shared = service.hub_share(&hub).ok_or("hubNotShared")?;
                let servers = match &via {
                    None => &shared.providers,
                    Some(via) => &shared.bridged_from(via).ok_or("hubNotShared")?.providers,
                };
                let mut stand_in = servers.iter().find(|shared| shared.id == server).ok_or("hubNotShared")?.stand_in()?;
                let model = with_client_models(&mut stand_in, &chosen, &client, model)?;
                let shell = crate::actions::login_shell();
                let shared_service = match &via {
                    None => Shared::Provider(server.clone()),
                    Some(via) => Shared::bridged(via, Shared::Provider(server.clone())),
                };
                let scope = Scope::Hub { hub: hub.clone(), service: shared_service.argument() };
                let delivery = mode.delivery(&id, scope, &saved_route);
                providers.launch_device(&hub, &stand_in, &client, model.as_deref(), &shell.to_string_lossy(), delivery, service.hub_streams_via(via)?)
            }))
            .await
        }
        proxy::Route::Plan | proxy::Route::DevicePlan { .. } | proxy::Route::HubPassThrough { .. } => {
            Err("providerInvalid")
        }
    }
}

/// How a client leaves through a Pass-through over SSH: the Code form or a command of the user's own
/// takes the proxy key of its launch. A desktop app cannot.
#[cfg(unix)]
enum PassThroughForm {
    Keyed(crate::providers::launch::Client),
    Desktop,
}

/// The form and the name of the client `id` for a launch through a Pass-through over SSH.
#[cfg(unix)]
fn pass_through_form(settings: &proxy::ProxySettings, id: &str) -> Result<(PassThroughForm, String), &'static str> {
    use crate::providers::launch::Client;
    let client_app = settings.apps.iter().find(|entry| entry.id == id).ok_or("proxyLaunchFailed")?;
    let form = match (proxy::BuiltIn::of(&client_app.id), &client_app.command) {
        // `open` gives the proxy to the app itself.
        (Some(proxy::BuiltIn::ClaudeApp | proxy::BuiltIn::CodexApp), _) => PassThroughForm::Desktop,
        (Some(proxy::BuiltIn::ClaudeCode), _) => PassThroughForm::Keyed(Client::ClaudeCode),
        (Some(proxy::BuiltIn::CodexCode), _) => PassThroughForm::Keyed(Client::Codex),
        (None, Some(command)) if command.contains("{server}") => return Err("proxyNamesServer"),
        (None, Some(command)) => PassThroughForm::Keyed(Client::Other(command.clone())),
        (None, None) => return Err("proxyLaunchFailed"),
    };
    Ok((form, client_app.name.clone()))
}

/// Where a client's own plan leaves through a Pass-through over SSH.
#[cfg(unix)]
enum Through {
    /// A paired device that this Mac controls.
    Device(String),
    /// The hub that controls this device, over the links it opened here: this device never
    /// connects to the hub. With a second id, the Pass-through of that other device, which the hub
    /// bridges.
    Hub(String, Option<String>),
}

/// Opens, copies, or shows a client whose plan leaves through the Pass-through of a device or of the
/// hub. A device says whether this Mac has Control there and whether its Pass-through is on, and a
/// hub said what it shares. A desktop app cannot pass the proxy key of a launch, so it gets the
/// keyless listener, which only opening gives. A preview asks nobody.
#[cfg(unix)]
async fn pass_through_route(
    app: &AppHandle,
    controller: &Controller,
    settings: &proxy::ProxySettings,
    id: &str,
    through: Through,
    mode: Mode,
) -> Result<Option<RouteLine>, &'static str> {
    use crate::providers::Scope;
    use crate::remote::service::Service;
    let (form, name) = pass_through_form(settings, id)?;
    let saved_route = settings.apps.iter().find(|entry| entry.id == id).map(|entry| entry.route.clone()).ok_or("proxyLaunchFailed")?;
    let id = id.to_owned();
    let providers = controller.lock().map_err(|_| "workerUnavailable")?.providers.clone();
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let service = app.state::<Service>();
        let (place, streams, scope) = match through {
            Through::Hub(hub, via) => {
                use crate::remote::stream::Service as Shared;
                if mode != Mode::Preview {
                    let shared = service.hub_share(&hub).ok_or("hubNotShared")?;
                    match &via {
                        // The hub bridges only a Pass-through that is on there.
                        Some(via) => {
                            if !shared.bridged_from(via).is_some_and(|bridged| bridged.pass_through) {
                                return Err("hubNotShared");
                            }
                        }
                        None if !shared.pass_through => return Err("hubNotShared"),
                        None if !shared.pass_through_on => return Err("passThroughOffOn"),
                        None => {}
                    }
                }
                let shared_service = via.as_deref().map_or(Shared::PassThrough, |via| Shared::bridged(via, Shared::PassThrough));
                let scope = Scope::Hub { hub: hub.clone(), service: shared_service.argument() };
                (hub, service.hub_streams_via(via)?, scope)
            }
            Through::Device(device) => {
                if mode != Mode::Preview {
                    let answer = service.forward(&device, &serde_json::json!({ "command": "getSharedProviders" }))?;
                    let shared: SharedProviders = serde_json::from_value(answer).map_err(|_| "remoteFailed")?;
                    if !shared.use_pass_through.unwrap_or(shared.control) {
                        return Err("passThroughNeedsControl");
                    }
                    if !shared.pass_through {
                        return Err("passThroughOffOn");
                    }
                }
                let scope = Scope::Device(device.clone());
                (device, service.device_streams()?, scope)
            }
        };
        match (form, mode) {
            (PassThroughForm::Keyed(client), _) => {
                let shell = crate::actions::login_shell();
                let line = providers.launch_pass_through(&place, &client, &shell.to_string_lossy(), mode.delivery(&id, scope, &saved_route), streams)?;
                Ok(line.map(RouteLine::from))
            }
            (PassThroughForm::Desktop, Mode::Open) => providers
                .launch_pass_through_app(
                    &place,
                    crate::providers::Owner { client: id.clone(), route: saved_route },
                    &name,
                    std::sync::Arc::new(proxy::SystemDesktop),
                    streams,
                )
                .map(|()| None),
            (PassThroughForm::Desktop, Mode::Preview) => {
                let shown = proxy::desktop_line(&id).ok_or("proxyLaunchFailed")?;
                Ok(Some(RouteLine { shown, secret: None, session: None, keyed: false }))
            }
            // The keyless listener of a desktop app lives with that app's process, so a line cannot hold it.
            (PassThroughForm::Desktop, Mode::Copy) => Err("copyNeedsCode"),
        }
    })
    .await
    .map_err(|_| "proxyLaunchFailed")?
}

/// Where a launch from before a restart leaves through, as a new launch reaches it: a device that
/// this Mac still controls, or a hub that still has Control here. The device or the hub checks
/// Control and its share again on each connection.
#[cfg(unix)]
pub(crate) fn restore_place(
    service: &crate::remote::service::Service,
    route: &proxy::Route,
) -> Result<(String, std::sync::Arc<dyn crate::providers::DeviceStreams>), &'static str> {
    match route {
        proxy::Route::DevicePlan { device } => {
            service.device(device).ok_or("restartRouteGone")?;
            Ok((device.clone(), service.device_streams()?))
        }
        proxy::Route::HubPassThrough { hub, via } => {
            if !service.hub_controls(hub) {
                return Err("restartRouteGone");
            }
            Ok((hub.clone(), service.hub_streams_via(via.clone())?))
        }
        _ => Err("restartRouteChanged"),
    }
}

/// How long startup Quick start waits for the hub to say what it shares.
#[cfg(unix)]
const HUB_SHARE_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Waits without holding a thread of the runtime.
#[cfg(unix)]
async fn tokio_sleep(duration: std::time::Duration) {
    let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(duration)).await;
}

/// Startup Quick start for the clients that leave through the Pass-through of a paired device. It
/// opens each as Start selected does, and puts a failure, such as a device that is offline, in the bell.
#[cfg(unix)]
pub(crate) async fn quick_start_through_devices(app: AppHandle, clients: Vec<(String, String)>) {
    use crate::remote::service::Service;
    let controller = app.state::<Controller>().inner().clone();
    for (id, device) in clients {
        let Ok(settings) = controller.lock().map(|tools| tools.activity.preferences().proxy) else {
            return;
        };
        let through_hub = settings.apps.iter().find(|entry| entry.id == id).and_then(|entry| match &entry.route {
            proxy::Route::HubPassThrough { via, .. } => Some(via.clone()),
            _ => None,
        });
        let outcome = if let Some(via) = through_hub {
            // The hub tells this device what it shares once it reaches it, a moment after launch.
            let deadline = std::time::Instant::now() + HUB_SHARE_WAIT;
            while app.state::<Service>().hub_share(&device).is_none() && std::time::Instant::now() < deadline {
                tokio_sleep(std::time::Duration::from_millis(500)).await;
            }
            pass_through_route(&app, &controller, &settings, &id, Through::Hub(device.clone(), via), Mode::Open).await
        } else {
            pass_through_route(&app, &controller, &settings, &id, Through::Device(device.clone()), Mode::Open).await
        };
        let Err(code) = outcome else {
            continue;
        };
        let name = settings.apps.iter().find(|entry| entry.id == id).map(|entry| entry.name.clone()).unwrap_or(id);
        let device_name = app
            .state::<Service>()
            .device(&device)
            .map(|found| found.name)
            .or_else(|| app.state::<Service>().peer_name(&device))
            .unwrap_or(device);
        inbox::record(&app, startup_failure(&name, &device_name, code), inbox::Alert::No, inbox::Repeat::Allow);
    }
}

/// The bell entry of a client that startup Quick start could not open: its name, and why as the detail.
#[cfg_attr(not(unix), allow(dead_code))]
fn startup_failure(name: &str, device: &str, code: &str) -> inbox::NewEntry {
    inbox::NewEntry {
        kind: inbox::Kind::Error,
        key: "proxyStartupFailed".into(),
        params: [("name".to_owned(), name.to_owned()), ("device".to_owned(), device.to_owned()), ("detail".to_owned(), code.to_owned())].into(),
        route: Some("proxy".into()),
        live: false,
    }
}

/// What a paired device reads of the provider servers of this one: every server, and whether it has
/// Control here, which lets it use them and turn their gateways on or off.
#[cfg(unix)]
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedProviders {
    servers: Vec<crate::providers::SharedServer>,
    pass_through: bool,
    /// Whether the asking device may use the provider servers there (Providers). A device that
    /// answers without this field says nothing about it.
    #[serde(default)]
    control: bool,
    /// Whether the asking device may use the Pass-through there. An older device answers without it,
    /// and then its Control covers both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    use_pass_through: Option<bool>,

    /// Whether the person there lets a device with Control turn its servers on or off. A device that
    /// answers without this field allows it, as it did before the switch.
    #[serde(default = "allowed")]
    remote_power: bool,
}

#[cfg(unix)]
fn allowed() -> bool {
    true
}

/// The security event of a device that turned a gateway of this Mac on or off, with the server id.
#[cfg_attr(not(unix), allow(dead_code))]
fn gateway_event(peer: &str, server: &str, active: bool, outcome: &str) -> crate::remote::log::Entry {
    crate::remote::log::Entry::new(Some(peer), None, if active { "providerGatewayOn" } else { "providerGatewayOff" }, outcome)
        .with_detail(server)
}

/// Puts the models a client chose over the ones its provider server sets. An empty name keeps the
/// server's. Answers the model of a command of the user's own: the one the request names, else the saved one.
#[cfg(unix)]
fn with_client_models(
    server: &mut ProviderServer,
    chosen: &proxy::ClientModels,
    client: &crate::providers::launch::Client,
    model: Option<String>,
) -> Result<Option<String>, &'static str> {
    use crate::providers::launch::Client;
    let pairs: Vec<(&mut String, &String)> = match client {
        Client::ClaudeCode => vec![
            (&mut server.models.opus, &chosen.opus),
            (&mut server.models.sonnet, &chosen.sonnet),
            (&mut server.models.haiku, &chosen.haiku),
        ],
        Client::Codex => vec![(&mut server.models.codex, &chosen.model)],
        Client::Other(_) => Vec::new(),
    };
    for (model, chosen) in pairs {
        if !chosen.is_empty() {
            crate::providers::check_model(chosen)?;
            model.clone_from(chosen);
        }
    }
    let model = model.filter(|model| !model.is_empty()).or_else(|| Some(chosen.model.clone()).filter(|model| !model.is_empty()));
    Ok(if matches!(client, Client::Other(_)) { model } else { None })
}

/// Who answers, what the caller may do here, and the version. It runs commands that name this
/// device, so it stays off the main thread.
#[cfg(unix)]
async fn session(app: &AppHandle, origin: Origin) -> Result<Value, &'static str> {
    let permissions = match origin {
        Origin::Local => Permissions {
            granted: Level::Full.granted(),
            screen: true,
            files: None,
            peer: None,
        },
        Origin::Remote(permissions) => permissions,
    };
    // The shell of the caller, as the device that answers granted it. This device has no shell on itself.
    let shell = origin
        .peer()
        .and_then(|peer| app.state::<crate::remote::service::Service>().shell_of(peer));
    let (own, version) = (
        app.state::<crate::remote::service::Service>().own_device(),
        app.package_info().version.to_string(),
    );
    let own = tauri::async_runtime::spawn_blocking(own)
        .await
        .map_err(|_| "workerUnavailable")??;
    json(serde_json::json!({
        "device": { "id": own.id.as_str(), "name": own.name, "kind": own.kind },
        // `capabilities` names what the level grants. The four switches stay for an older device
        // that controls this one: `control` is the Tools capability.
        "permissions": {
            "control": permissions.granted.allows(Capability::Tools),
            "applications": permissions.granted.allows(Capability::Applications),
            "actions": permissions.granted.allows(Capability::Actions),
            "screen": permissions.screen,
            "capabilities": Capability::ALL.into_iter().filter(|capability| permissions.granted.allows(*capability)).collect::<Vec<_>>(),
        },

        "shell": shell,
        "version": version,
        "protocol": PROTOCOL,
    }))
}

/// Saves the closed-lid choice. A choice that changes the system asks for the one-time permission first.
async fn set_lid_mode(
    origin: Origin,
    controller: &Controller,
    mode: LidMode,
) -> Result<Value, &'static str> {
    // A choice of Sleep still changes the system when the switch is on, by the user or by this app.
    let changes_system = {
        let tools = controller.lock().map_err(|_| "workerUnavailable")?;
        mode != LidMode::Sleep || tools.lid.status().external || tools.lid.managed()
    };
    if origin.lid_prompt(changes_system, lid::Lid::is_authorized())? {
        // The administrator prompt can stay open for a long time, so it runs without the lock.
        tauri::async_runtime::spawn_blocking(lid::Lid::authorize)
            .await
            .map_err(|_| "lidAuthorizationFailed")??;
    }
    let mut tools = controller.lock().map_err(|_| "workerUnavailable")?;
    let mut preferences = tools.activity.preferences();
    preferences.lid_awake = mode;
    tools.activity.save_preferences(preferences)?;
    tools.lid.adopt();
    if !tools.reconcile_lid() {
        return Err("lidChangeFailed");
    }
    json(tools.lid.status())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_install_page_opens_only_for_a_built_in_client() {
        let page = crate::platform::fake::WebPage::default();
        assert!(open_install_page(&page, "claude-app").is_ok());
        assert_eq!(page.opened.all(), vec!["https://claude.ai/download".to_owned()]);
        for unknown in ["", "custom-1", "https://example.com", "claude-app ", "CLAUDE-APP"] {
            assert_eq!(open_install_page(&page, unknown), Err("badRequest"));
        }
        assert_eq!(page.opened.all().len(), 1);
        for built_in in proxy::BuiltIn::ALL {
            assert!(crate::platform::web_page::openable(built_in.install_page()));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_client_choice_of_models_goes_over_the_servers_own() {
        use crate::providers::launch::Client;
        let mut server: ProviderServer = serde_json::from_value(json!({
            "id": "p-0a1b2c3d4e5f", "template": "kimi", "name": "Kimi", "icon": "kimi", "port": 8900,
            "anthropicUrl": "https://api.moonshot.ai/anthropic", "responsesUrl": "https://api.moonshot.ai/v1",
            "models": {"opus": "kimi-k3", "sonnet": "kimi-k3", "haiku": "kimi-k3", "codex": "kimi-k3"}
        }))
        .unwrap();
        let chosen = proxy::ClientModels { opus: "kimi-k3.1-pro".into(), sonnet: String::new(), haiku: String::new(), model: "kimi-mini".into() };
        let mut claude = server.clone();
        assert_eq!(with_client_models(&mut claude, &chosen, &Client::ClaudeCode, None), Ok(None));
        assert_eq!((claude.models.opus.as_str(), claude.models.sonnet.as_str()), ("kimi-k3.1-pro", "kimi-k3"));
        let mut codex = server.clone();
        assert_eq!(with_client_models(&mut codex, &chosen, &Client::Codex, None), Ok(None));
        assert_eq!(codex.models.codex, "kimi-mini");
        // A command of the user's own takes the model of the request, else the saved one.
        let other = Client::Other("aider".into());
        assert_eq!(with_client_models(&mut server, &chosen, &other, Some("typed".into())), Ok(Some("typed".into())));
        assert_eq!(with_client_models(&mut server, &chosen, &other, None), Ok(Some("kimi-mini".into())));
        let bad = proxy::ClientModels { opus: "bad model".into(), ..chosen };
        assert_eq!(with_client_models(&mut server, &bad, &Client::ClaudeCode, None), Err("providerModelInvalid"));
    }

    /// A remote origin whose level grants exactly `capabilities`.
    const fn granting(capabilities: &[Capability]) -> Origin {
        Origin::Remote(Permissions { granted: Granted::of(capabilities), screen: false, files: None, peer: None })
    }

    const NONE: Origin = granting(&[]);
    /// What the old Control permission gave.
    const CONTROL: Origin = granting(&crate::capabilities::CONTROL);
    const APPLICATIONS: Origin = granting(&[Capability::Applications]);
    const ACTIONS: Origin = granting(&[Capability::Actions]);

    const FILES_READ: Origin = Origin::Remote(Permissions { granted: Granted::of(&[]), screen: false, files: Some(FilesMode::Read), peer: None });
    const FILES_WRITE: Origin = Origin::Remote(Permissions { granted: Granted::of(&[]), screen: false, files: Some(FilesMode::ReadWrite), peer: None });


    fn request(value: Value) -> Request {
        serde_json::from_value(value).unwrap()
    }

    fn own_command_preferences() -> Preferences {
        let mut preferences = Preferences::default();
        preferences.proxy.apps[0].command = Some("echo {server}".into());
        preferences
    }

    fn allowed(
        origin: Origin,
        request: &Request,
        preferences: &Preferences,
    ) -> Result<(), &'static str> {
        origin.permits(request.access(preferences))
    }

    #[test]
    fn remote_power_lets_control_turn_servers_until_the_person_here_turns_it_off() {
        let mut preferences = Preferences::default();
        let provider = request(json!({"command": "setProviderActive", "args": {"id": "p-kimi", "active": true}}));
        let pass_through = request(json!({"command": "setToolActive", "args": {"tool": "proxy", "active": false}}));
        let caffeinate = request(json!({"command": "setToolActive", "args": {"tool": "caffeinate", "active": true}}));
        // On by default.
        for turn in [&provider, &pass_through, &caffeinate] {
            assert_eq!(authorize(CONTROL, turn, &preferences), Ok(()));
        }
        preferences.proxy.remote_power = false;
        assert_eq!(authorize(CONTROL, &provider, &preferences), Err("remotePowerOff"));
        assert_eq!(authorize(CONTROL, &pass_through, &preferences), Err("remotePowerOff"));
        // It covers the servers only, and never the person here.
        assert_eq!(authorize(CONTROL, &caffeinate, &preferences), Ok(()));
        assert_eq!(authorize(Origin::Local, &provider, &preferences), Ok(()));
        // Without Control the old refusal comes first.
        assert_eq!(authorize(NONE, &provider, &preferences), Err("notPermitted"));
        // Only the person here changes it.
        let value = json!({"command": "setRemotePower", "args": {"allowed": true}});
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), Access::LocalOnly, "{value}");
        assert!(!parsed.is_read() && !parsed.runs_on_viewer(), "{value}");
    }

    #[test]
    fn a_remote_origin_without_permissions_is_refused_at_every_level() {
        let preferences = Preferences::default();
        let control = request(json!({"command": "getStatuses"}));
        let actions = request(json!({"command": "launchProxyApp", "args": {"id": "claude-app"}}));
        let local_only = request(json!({"command": "requestActivityAccessibility"}));
        let own = own_command_preferences();
        assert_eq!(allowed(NONE, &control, &preferences), Err("notPermitted"));
        assert_eq!(allowed(NONE, &actions, &preferences), Err("notPermitted"));
        let own_launch = request(json!({"command": "launchProxyApp", "args": {"id": "claude-app"}}));
        assert_eq!(allowed(NONE, &own_launch, &own), Err("notPermitted"));
        assert_eq!(allowed(NONE, &local_only, &preferences), Err("localOnly"));
        assert_eq!(allowed(Origin::Local, &local_only, &preferences), Ok(()));
    }

    #[test]
    fn remote_control_cannot_save_commands_or_ask_for_accessibility() {
        let preferences = Preferences::default();
        for value in [
            json!({"command": "saveProxyApps", "args": {"apps": []}}),
            json!({"command": "requestActivityAccessibility"}),
        ] {
            assert_eq!(
                allowed(CONTROL, &request(value), &preferences),
                Err("localOnly")
            );
        }
    }

    #[test]
    fn a_client_that_startup_quick_start_could_not_open_through_a_device_goes_to_the_bell() {
        let entry = startup_failure("Claude", "Studio", "passThroughOffOn");
        assert_eq!((entry.kind, entry.key.as_str(), entry.route.as_deref()), (inbox::Kind::Error, "proxyStartupFailed", Some("proxy")));
        assert_eq!(entry.params.get("name").map(String::as_str), Some("Claude"));
        assert_eq!(entry.params.get("device").map(String::as_str), Some("Studio"));
        assert_eq!(entry.params.get("detail").map(String::as_str), Some("passThroughOffOn"));
    }

    #[test]
    fn only_the_person_here_opens_a_client_through_the_pass_through_of_another_device() {
        let launch = request(json!({"command": "launchProxyApp", "args": {"id": "claude-app"}}));
        let mut preferences = Preferences::default();
        preferences.proxy.apps[0].route = proxy::Route::DevicePlan { device: "0123456789abcdef0123456789abcdef".into() };
        let all = Origin::Remote(Permissions { granted: Level::Full.granted(), screen: true, files: None, peer: None });
        assert_eq!(allowed(all, &launch, &preferences), Err("localOnly"));
        assert_eq!(allowed(Origin::Local, &launch, &preferences), Ok(()));
    }

    #[test]
    fn a_proxy_client_with_its_own_command_needs_actions() {
        let launch = request(json!({"command": "launchProxyApp", "args": {"id": "claude-app"}}));
        let built_in = Preferences::default();
        assert_eq!(allowed(CONTROL, &launch, &built_in), Ok(()));
        let own = own_command_preferences();
        assert_eq!(allowed(CONTROL, &launch, &own), Err("notPermitted"));
        assert_eq!(allowed(ACTIONS, &launch, &own), Ok(()));
        // An id that does not exist falls to the launcher's own error.
        let unknown = request(json!({"command": "launchProxyApp", "args": {"id": "nope"}}));
        assert_eq!(unknown.access(&own), Access::Capability(Capability::PassThrough));
    }

    #[test]
    fn actions_alone_does_not_grant_control() {
        let preferences = Preferences::default();
        let settings = request(json!({"command": "setTheme", "args": {"theme": "dark"}}));
        assert_eq!(
            allowed(ACTIONS, &settings, &preferences),
            Err("notPermitted")
        );
        assert_eq!(allowed(CONTROL, &settings, &preferences), Ok(()));
    }

    #[test]
    fn the_running_processes_are_listed_only_for_the_person_here() {
        let preferences = Preferences::default();
        let list = request(json!({"command": "listCaffeinateProcesses"}));
        assert_eq!(allowed(CONTROL, &list, &preferences), Err("localOnly"));
        assert_eq!(allowed(Origin::Local, &list, &preferences), Ok(()));
    }

    #[test]
    fn only_the_person_here_keeps_the_mac_awake_with_the_lid_closed_or_opens_it_at_login() {
        let preferences = Preferences::default();
        for (value, expected) in [
            (json!({"command": "setLidMode", "args": {"mode": "charger"}}), Err("localOnly")),
            (json!({"command": "setLidMode", "args": {"mode": "always"}}), Err("localOnly")),
            (json!({"command": "setLidMode", "args": {"mode": "sleep"}}), Ok(())),
            (json!({"command": "setLoginLaunch", "args": {"enabled": true}}), Err("localOnly")),
            (json!({"command": "setLoginLaunch", "args": {"enabled": false}}), Ok(())),
        ] {
            assert_eq!(allowed(CONTROL, &request(value.clone()), &preferences), expected, "{value}");
            assert_eq!(allowed(Origin::Local, &request(value), &preferences), Ok(()));
        }
    }

    #[test]
    fn a_remote_lid_change_never_opens_the_administrator_prompt() {
        assert_eq!(
            CONTROL.lid_prompt(true, false),
            Err("lidNeedsLocalPermission")
        );
        assert_eq!(CONTROL.lid_prompt(true, true), Ok(false));
        assert_eq!(CONTROL.lid_prompt(false, false), Ok(false));
        assert_eq!(Origin::Local.lid_prompt(true, false), Ok(true));
        assert_eq!(Origin::Local.lid_prompt(false, false), Ok(false));
    }

    #[test]
    fn device_management_is_local_only() {
        let preferences = Preferences::default();
        let devices = request(json!({"command": "getDevices"}));
        assert_eq!(allowed(CONTROL, &devices, &preferences), Err("localOnly"));
        assert_eq!(allowed(ACTIONS, &devices, &preferences), Err("localOnly"));
        assert_eq!(allowed(Origin::Local, &devices, &preferences), Ok(()));
    }

    /// One request for each capability, and the capability it needs.
    fn capability_requests() -> Vec<(Value, Capability)> {
        vec![
            (json!({"command": "getStatuses"}), Capability::Tools),
            (json!({"command": "setTheme", "args": {"theme": "dark"}}), Capability::Tools),
            (json!({"command": "setToolActive", "args": {"tool": "caffeinate", "active": true}}), Capability::Awake),
            (json!({"command": "setActivityAwake", "args": {"awake": "always"}}), Capability::Awake),
            (json!({"command": "setToolActive", "args": {"tool": "proxy", "active": true}}), Capability::PassThrough),
            (json!({"command": "getProxyNetwork"}), Capability::PassThrough),
            (json!({"command": "setProviderActive", "args": {"id": "p-kimi", "active": true}}), Capability::Providers),
            (json!({"command": "setHubShares", "args": {"shares": {"passThrough": true, "passThroughOn": true, "providers": []}}}), Capability::Hub),
            (json!({"command": "listApplications"}), Capability::Applications),
            (json!({"command": "runAction", "args": {"id": "a"}}), Capability::Actions),
            (json!({"command": "mailboxPoll"}), Capability::Mailbox),
            (json!({"command": "listMeetings", "args": {"filter": {}}}), Capability::Meetings),
        ]
    }

    #[test]
    fn every_registered_capability_is_needed_by_a_request_and_each_level_authorizes_its_own() {
        let preferences = Preferences::default();
        let requests = capability_requests();
        // The registry has no capability that no request names, so the window lists nothing idle.
        for capability in Capability::ALL {
            assert!(requests.iter().any(|(_, needed)| *needed == capability), "{capability:?} is needed by nothing");
        }
        let origin = |level: Level| Origin::Remote(Permissions { granted: level.granted(), screen: false, files: None, peer: None });
        for (value, capability) in requests {
            let parsed = request(value.clone());
            assert_eq!(parsed.access(&preferences), Access::Capability(capability), "{value}");
            assert_eq!(authorize(origin(Level::Full), &parsed, &preferences), Ok(()), "{value}");
            assert_eq!(authorize(origin(Level::custom([capability])), &parsed, &preferences), Ok(()), "{value}");
            let others = Level::custom(Capability::ALL.into_iter().filter(|other| *other != capability));
            assert_eq!(authorize(origin(others), &parsed, &preferences), Err("notPermitted"), "{value}");
            let paired = authorize(origin(Level::Paired), &parsed, &preferences);
            assert_eq!(paired.is_ok(), capability == Capability::Mailbox, "{value}");
        }
        // What any paired device may ask, whatever its level, an empty Custom too: who answers, its tailnet
        // address, and the end of its own access.
        for value in [
            json!({"command": "getSession"}),
            json!({"command": "getTailnetAddress"}),
            json!({"command": "getSharedProviders"}),
            json!({"command": "leaveDevice"}),
        ] {
            let parsed = request(value.clone());
            assert_eq!(parsed.access(&preferences), Access::Paired, "{value}");
            for level in [Level::Paired, Level::custom([])] {
                assert_eq!(authorize(origin(level), &parsed, &preferences), Ok(()), "{value}");
            }
        }
        // No level reaches a Local-only request, the setting of a level among them.
        let set = request(json!({"command": "setPeerPermissions", "args": {"id": DEVICE, "level": {"kind": "full"}, "screen": true}}));
        assert_eq!(authorize(origin(Level::Full), &set, &preferences), Err("localOnly"));
        assert_eq!(authorize(Origin::Local, &set, &preferences), Ok(()));
        // The level never covers the screen, the shell, or files: the person here grants those apart.
        let screen = request(json!({"command": "getScreenSharing"}));
        assert_eq!(authorize(origin(Level::Full), &screen, &preferences), Err("notPermitted"));
        let files = request(json!({"command": "listFiles", "args": {"root": "r", "path": ""}}));
        assert_eq!(authorize(origin(Level::Full), &files, &preferences), Err("notPermitted"));
    }

    #[test]
    fn the_floating_window_sends_its_own_controls_and_nothing_else() {
        let local = Route::of_window("main", |_| false);
        assert_eq!(local, Ok(Route::Local));
        let floating = Route::of_window(meetings::floating::LABEL, |_| false);
        assert_eq!(floating, Ok(Route::Floating));
        let route = Route::Floating;
        for value in [
            json!({"command": "windowReady"}),
            json!({"command": "getMeetingsState"}),
            json!({"command": "getMeetingLive"}),
            json!({"command": "markMeetingMoment"}),
            json!({"command": "pauseMeetingRecording", "args": {"paused": true}}),
            json!({"command": "stopMeetingRecording"}),
            json!({"command": "updateMeetingSummary", "args": {"id": "m1"}}),
            json!({"command": "setMeetingWindow", "args": {"size": "minimal"}}),
            json!({"command": "hideMeetingWindow"}),
            json!({"command": "openMeetingInApp", "args": {"id": "m1"}}),
        ] {
            assert_eq!(plan(&route, &request(value.clone())), Plan::Here, "{value}");
        }
        // It starts no recording, reads no library, changes no setting, and shows no other window.
        for value in [
            json!({"command": "startMeetingRecording"}),
            json!({"command": "getMeeting", "args": {"id": "m1"}}),
            json!({"command": "listMeetings", "args": {"filter": {}}}),
            json!({"command": "updateMeeting", "args": {"id": "m1", "change": {"notes": "x"}}}),
            json!({"command": "saveMeetingsSettings", "args": {"settings": {}}}),
            json!({"command": "showMeetingWindow"}),
            json!({"command": "getPreferences"}),
            json!({"command": "setToolActive", "args": {"tool": "meetings", "active": true}}),
            json!({"command": "unlockMeetings"}),
        ] {
            assert_eq!(plan(&route, &request(value.clone())), Plan::Refuse, "{value}");
        }
    }

    #[test]
    fn a_device_reads_meetings_with_their_capability_and_everything_else_stays_local() {
        let preferences = Preferences::default();
        const MEETINGS: Origin = granting(&[Capability::Meetings]);
        let reads = [
            json!({"command": "listMeetings", "args": {"filter": {}}}),
            json!({"command": "getMeeting", "args": {"id": "m1"}}),
            json!({"command": "searchMeetings", "args": {"query": "launch", "filter": {}}}),
        ];
        for value in reads {
            let parsed = request(value.clone());
            assert_eq!(parsed.access(&preferences), Access::Capability(Capability::Meetings), "{value}");
            assert_eq!(allowed(MEETINGS, &parsed, &preferences), Ok(()), "{value}");
            assert_eq!(allowed(CONTROL, &parsed, &preferences), Err("notPermitted"), "{value}");
            assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"), "{value}");
            // A remote read of a meeting is logged, and it runs on the device of the window.
            assert!(!parsed.is_read() && !parsed.runs_on_viewer() && parsed.may_be_called_remotely(), "{value}");
        }
        // Recording, the vault, settings, changes, and voices belong to the person here, also for Full control.
        let local = [
            json!({"command": "getMeetingsState"}),
            json!({"command": "startMeetingRecording"}),
            json!({"command": "stopMeetingRecording"}),
            json!({"command": "pauseMeetingRecording", "args": {"paused": true}}),
            json!({"command": "markMeetingMoment"}),
            // The live transcript and the floating window are the person's here: a remote window never shows them.
            json!({"command": "getMeetingLive"}),
            json!({"command": "setMeetingWindow", "args": {"mode": "text", "size": "compact"}}),
            json!({"command": "showMeetingWindow"}),
            json!({"command": "hideMeetingWindow"}),
            json!({"command": "openMeetingInApp", "args": {"id": "m1"}}),
            json!({"command": "answerMeetingPrompt", "args": {"record": true}}),
            json!({"command": "saveMeetingsSettings", "args": {"settings": {}}}),
            json!({"command": "setMeetingEngine", "args": {"role": "format", "profile": {"engine": {"kind": "local"}}}}),
            json!({"command": "testMeetingEngine", "args": {"role": "summary"}}),
            json!({"command": "listMeetingModels", "args": {"plan": "chatgpt"}}),
            json!({"command": "regenerateMeetingSummary", "args": {"id": "m1"}}),
            json!({"command": "startMeetingPlanSignIn", "args": {"plan": "chatgpt"}}),
            json!({"command": "openMeetingPlanPage", "args": {"plan": "copilot"}}),
            json!({"command": "cancelMeetingPlanSignIn"}),
            json!({"command": "pollMeetingPlanSignIn"}),
            json!({"command": "signOutMeetingPlan", "args": {"plan": "copilot"}}),
            json!({"command": "updateMeetingSummary", "args": {"id": "m1"}}),
            json!({"command": "downloadMeetingModel", "args": {"model": "local"}}),
            json!({"command": "pauseMeetingModel", "args": {"model": "local"}}),
            json!({"command": "cancelMeetingModel", "args": {"model": "local"}}),
            json!({"command": "deleteMeetingModel", "args": {"model": "local"}}),
            json!({"command": "unlockMeetings"}),
            json!({"command": "lockMeetings"}),
            json!({"command": "createMeetingRecoveryPhrase"}),
            json!({"command": "recoverMeetings", "args": {"phrase": "word"}}),
            json!({"command": "updateMeeting", "args": {"id": "m1", "change": {"title": "x"}}}),
            json!({"command": "deleteMeeting", "args": {"id": "m1"}}),
            json!({"command": "keepOnlyMeetingSummary", "args": {"id": "m1"}}),
            json!({"command": "saveMeetingFolders", "args": {"folders": []}}),
            json!({"command": "copyMeeting", "args": {"id": "m1", "language": "es"}}),
            json!({"command": "exportMeeting", "args": {"id": "m1", "language": "en"}}),
            json!({"command": "listMeetingVoices"}),
            json!({"command": "renameMeetingVoice", "args": {"id": "v1", "name": "Laura"}}),
            json!({"command": "deleteMeetingVoice", "args": {"id": "v1"}}),
            json!({"command": "getMyMeetingVoice"}),
            json!({"command": "listMyMeetingVoiceInputs"}),
            json!({"command": "startMyMeetingVoice"}),
            json!({"command": "watchMyMeetingVoice"}),
            json!({"command": "cancelMyMeetingVoice"}),
            json!({"command": "deleteMyMeetingVoice"}),
            json!({"command": "getMeetingGlossary"}),
            json!({"command": "saveMeetingGlossary", "args": {"words": ["Laura"]}}),
            json!({"command": "nameMeetingSpeaker", "args": {"meeting": "m1", "voice": "v1", "name": "Laura"}}),
            json!({"command": "rejectMeetingName", "args": {"meeting": "m1", "voice": "v1"}}),
            // Detection can start a recording by itself, so another device never turns it on or arms it.
            json!({"command": "setToolActive", "args": {"tool": "meetings", "active": true}}),
            json!({"command": "setToolActive", "args": {"tool": "meetings", "active": false}}),
            json!({"command": "setQuickStart", "args": {"tool": "meetings", "include": true}}),
        ];
        for value in local {
            let parsed = request(value.clone());
            assert_eq!(parsed.access(&preferences), Access::LocalOnly, "{value}");
            assert_eq!(allowed(MEETINGS, &parsed, &preferences), Err("localOnly"), "{value}");
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
            assert!(!parsed.runs_on_viewer(), "{value}");
        }
        // Copying the selected text of a meeting view runs where the person is, and no other device sends it.
        let copy = request(json!({"command": "copyMeetingText", "args": {"text": "x"}}));
        assert_eq!(copy.access(&preferences), Access::LocalOnly);
        assert_eq!(allowed(MEETINGS, &copy, &preferences), Err("localOnly"));
        assert!(copy.runs_on_viewer());
        // The Devices view cannot reach the state of a recording or the vault of another device.
        assert!(!request(json!({"command": "getMeetingsState"})).may_be_called_remotely());
        // Taking Meetings out of Quick start is a plain setting.
        let off = request(json!({"command": "setQuickStart", "args": {"tool": "meetings", "include": false}}));
        assert_eq!(off.access(&preferences), Access::Capability(Capability::Tools));
        // Reads that change nothing are not logged.
        assert!(request(json!({"command": "getMeetingsState"})).is_read());
        assert!(!request(json!({"command": "startMeetingRecording"})).is_read());
    }

    #[test]
    fn another_device_never_reads_the_settings_of_meetings() {
        let mut preferences = Preferences::default();
        preferences.meetings.summary.engine = meetings::settings::Engine::Plan { plan: meetings::settings::Plan::Chatgpt, model: None };
        preferences.meetings.fallback_local = true;
        let remote = preferences_view(&preferences, CONTROL).unwrap();
        assert_eq!(remote["meetings"], json(meetings::Settings::default()).unwrap());
        let local = preferences_view(&preferences, Origin::Local).unwrap();
        assert_eq!(local["meetings"]["summary"]["engine"], json!({"kind": "plan", "plan": "chatgpt"}));
    }

    #[test]
    fn the_mailbox_needs_its_own_permission_and_its_local_side_stays_local() {
        let preferences = Preferences::default();
        let id = "0123456789abcdef0123456789abcdef";
        let mailbox = Origin::Remote(Permissions { granted: Granted::of(&[Capability::Mailbox]), screen: false, files: None, peer: PeerId::parse(id) });
        assert!(!crate::remote::peers::PeerPermissions::default().allows(Capability::Mailbox));
        let device = || json!({ "device": id });
        let remote = [
            (json!({"command": "mailboxPut", "args": {"id": id, "text": "hi"}}), false),
            (json!({"command": "mailboxBegin", "args": {"id": id, "name": "a", "size": 1}}), false),
            (json!({"command": "mailboxWrite", "args": {"uploadId": id, "offset": 0, "data": ""}}), false),
            (json!({"command": "mailboxFinish", "args": {"uploadId": id}}), false),
            (json!({"command": "mailboxAbort", "args": {"uploadId": id}}), false),
            (json!({"command": "mailboxPoll"}), true),
            (json!({"command": "mailboxPutSecret", "args": {"id": id, "text": "sk-1"}}), false),
            (json!({"command": "mailboxPollSecrets"}), true),
            (json!({"command": "mailboxRead", "args": {"id": id, "offset": 0}}), true),
            (json!({"command": "mailboxAck", "args": {"ids": [id]}}), false),
        ];
        for (value, read) in remote {
            let parsed = request(value.clone());
            assert_eq!(parsed.access(&preferences), Access::Capability(Capability::Mailbox), "{value}");
            for origin in [NONE, CONTROL, ACTIONS, FILES_WRITE] {
                assert_eq!(allowed(origin, &parsed, &preferences), Err("notPermitted"), "{value}");
            }
            assert_eq!(allowed(mailbox, &parsed, &preferences), Ok(()), "{value}");
            assert_eq!(parsed.is_read(), read, "{value}");
            assert!(!parsed.runs_on_viewer());
            // A window that controls a device never sends them: only the app does, for its own mailbox.
            assert!(parsed.is_controller_side());
        }
        let local = [
            (json!({"command": "mailboxList", "args": {"party": device()}}), true),
            (json!({"command": "mailboxSummary"}), true),
            (json!({"command": "mailboxCheck", "args": {"party": device()}}), false),
            (json!({"command": "mailboxSendText", "args": {"party": {"peer": id}, "text": "hi"}}), false),
            (json!({"command": "mailboxSendText", "args": {"party": device(), "text": "sk-1", "secret": true}}), false),
            (json!({"command": "mailboxCopySecret", "args": {"party": {"peer": id}, "id": id}}), false),
            (json!({"command": "mailboxSendPaths", "args": {"party": device(), "paths": ["/tmp/x"]}}), false),
            (json!({"command": "mailboxCancel", "args": {"party": device(), "id": id}}), false),
            (json!({"command": "mailboxRetry", "args": {"party": device(), "id": id}}), false),
            (json!({"command": "mailboxRemove", "args": {"party": device(), "id": id}}), false),
            (json!({"command": "mailboxClear", "args": {"party": device()}}), false),
            (json!({"command": "mailboxMarkRead", "args": {"party": device()}}), false),
            (json!({"command": "mailboxReveal", "args": {"party": device(), "id": id}}), false),
            (json!({"command": "mailboxOpen", "args": {"party": device(), "id": id}}), false),
            (json!({"command": "mailboxSetFolder", "args": {"folder": null}}), false),
        ];
        for (value, read) in local {
            let parsed = request(value.clone());
            assert_eq!(allowed(mailbox, &parsed, &preferences), Err("localOnly"), "{value}");
            assert_eq!(allowed(CONTROL, &parsed, &preferences), Err("localOnly"), "{value}");
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
            assert_eq!(parsed.is_read(), read, "{value}");
            assert!(!parsed.runs_on_viewer());
            assert!(parsed.is_controller_side());
            assert_eq!(plan(&Route::Device(id.into()), &parsed), Plan::Refuse);
        }
        assert!(request(json!({"command": "mailboxWrite", "args": {"uploadId": id, "offset": 0, "data": ""}})).is_file_chunk());
        assert!(request(json!({"command": "mailboxRead", "args": {"id": id, "offset": 0}})).is_file_chunk());
    }

    #[test]
    fn the_bell_and_its_settings_are_local_only() {
        let preferences = Preferences::default();
        for value in [
            json!({"command": "listNotifications"}),
            json!({"command": "dismissNotifications", "args": {"ids": ["1-2-3"]}}),
            json!({"command": "dismissNotificationRoute", "args": {"route": "settings", "kind": "update"}}),
            json!({"command": "clearNotifications"}),
            json!({"command": "recordNotification", "args": {"kind": "error", "key": "caffeinate", "route": "caffeinate"}}),
            json!({"command": "setNotificationPreferences", "args": {"mode": "app", "sound": true, "soundName": "glass"}}),
            json!({"command": "playNotificationSound", "args": {"soundName": "tink"}}),
            json!({"command": "getNotificationPermission"}),
            json!({"command": "requestNotificationPermission"}),
            json!({"command": "openNotificationSettings"}),
        ] {
            let request = request(value);
            assert_eq!(allowed(CONTROL, &request, &preferences), Err("localOnly"));
            assert_eq!(allowed(Origin::Local, &request, &preferences), Ok(()));
            assert!(!request.runs_on_viewer());
            assert!(!request.is_controller_side());
        }
        assert!(request(json!({"command": "listNotifications"})).is_read());
        assert!(request(json!({"command": "getNotificationPermission"})).is_read());
        assert!(!request(json!({"command": "openNotificationSettings"})).is_read());
        assert!(!request(json!({"command": "clearNotifications"})).is_read());
    }

    #[test]
    fn the_webview_may_add_only_errors_and_notes() {
        for kind in ["message", "update"] {
            let value = json!({"command": "recordNotification", "args": {"kind": kind, "key": "x", "route": null}});
            assert!(serde_json::from_value::<Request>(value).is_err());
        }
    }

    #[test]
    fn every_device_management_request_is_local_only() {
        let preferences = Preferences::default();
        let id = "0123456789abcdef0123456789abcdef";
        for value in [
            json!({"command": "getDevices"}),
            json!({"command": "getRemoteLog"}),
            json!({"command": "setPeerPermissions", "args": {"id": id, "level": {"kind": "full"}, "screen": true}}),
            json!({"command": "removePeer", "args": {"id": id}}),
            json!({"command": "openPairing", "args": {"level": {"kind": "custom", "capabilities": ["tools"]}, "screen": true}}),
            json!({"command": "closePairing"}),
            json!({"command": "pairDevice", "args": {"user": "me", "host": "studio.local", "port": 22, "code": "123456"}}),
            json!({"command": "pairDevice", "args": {"user": "me", "host": "studio.local", "code": "123456"}}),
            json!({"command": "forgetDevice", "args": {"id": id}}),
            json!({"command": "cutAllAccess"}),
            json!({"command": "disableRemoteAccess"}),
            json!({"command": "enableRemoteAccess"}),
            json!({"command": "openSharingSettings"}),
            json!({"command": "enableScreenSharing"}),
            json!({"command": "openScreenSharingSettings"}),
            json!({"command": "openScreen", "args": {"id": id}}),
        ] {
            let parsed = request(value);
            for origin in [NONE, CONTROL, ACTIONS, Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None })] {
                assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"));
            }
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
        }
    }

    #[test]
    fn a_remote_origin_cannot_change_where_the_proxy_listens_or_read_its_requests() {
        let preferences = Preferences::default();
        for value in [
            json!({"command": "setProxyRole", "args": {"role": "server"}}),
            json!({"command": "setProxyPort", "args": {"port": 9000}}),
            json!({"command": "getProxyPeers"}),
            json!({"command": "getProxyLog"}),
        ] {
            let parsed = request(value);
            let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
            assert_eq!(allowed(CONTROL, &parsed, &preferences), Err("localOnly"));
            assert_eq!(allowed(both, &parsed, &preferences), Err("localOnly"));
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
        }
    }

    #[test]
    fn control_turns_the_pass_through_and_the_other_tools_on_or_off() {
        let preferences = Preferences::default();
        for value in [
            json!({"command": "setToolActive", "args": {"tool": "proxy", "active": true}}),
            json!({"command": "setToolActive", "args": {"tool": "proxy", "active": false}}),
            json!({"command": "setToolActive", "args": {"tool": "activity", "active": true}}),
            json!({"command": "setToolActive", "args": {"tool": "caffeinate", "active": true}}),
        ] {
            let parsed = request(value);
            assert_eq!(allowed(CONTROL, &parsed, &preferences), Ok(()));
            assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"));
        }
    }

    #[test]
    fn a_remote_read_hides_stored_commands_and_says_which_apps_have_one() {
        let secret = "curl -H 'Authorization: sk-secret-123' {server}";
        let mut preferences = Preferences::default();
        preferences.proxy.apps[0].command = Some(secret.into());
        let remote = preferences_view(&preferences, CONTROL).unwrap();
        assert!(!remote.to_string().contains("sk-secret-123"));
        let apps = remote["proxy"]["apps"].as_array().unwrap();
        assert_eq!(apps[0]["command"], Value::Null);
        assert_eq!(apps[0]["custom"], json!(true));
        assert_eq!(apps[1]["custom"], json!(false));
        let local = preferences_view(&preferences, Origin::Local).unwrap();
        assert_eq!(local["proxy"]["apps"][0]["command"], json!(secret));
        assert_eq!(local["proxy"]["apps"][0]["custom"], json!(true));
        assert_eq!(local["proxy"]["apps"][1]["custom"], json!(false));
    }

    #[test]
    fn only_the_main_window_is_local() {
        assert!(matches!(Origin::of_window("main"), Ok(Origin::Local)));
        for label in ["remote-x", "", "Main", "main2"] {
            assert!(Origin::of_window(label).is_err());
        }
    }

    #[test]
    fn requests_use_the_shape_the_webview_sends() {
        assert!(matches!(
            request(json!({"command": "getPreferences"})),
            Request::GetPreferences
        ));
        assert!(matches!(
            request(json!({"command": "getPreferences", "args": null})),
            Request::GetPreferences
        ));
        assert!(matches!(
            request(
                json!({"command": "setQuickStart", "args": {"tool": "proxy", "include": true}})
            ),
            Request::SetQuickStart {
                tool: ToolId::Proxy,
                include: true
            }
        ));
        assert!(matches!(
            request(json!({"command": "setSeenVersion", "args": {"version": null}})),
            Request::SetSeenVersion { version: None }
        ));
        assert!(matches!(
            request(json!({"command": "setPinnedTools", "args": {"tools": ["proxy", "activity"]}})),
            Request::SetPinnedTools { ref tools } if tools == &[ToolId::Proxy, ToolId::Activity]
        ));
        assert!(serde_json::from_value::<Request>(
            json!({"command": "setPinnedTools", "args": {"tools": ["nothing"]}})
        )
        .is_err());
        assert!(serde_json::from_value::<Request>(
            json!({"command": "savePreferences", "args": {}})
        )
        .is_err());
    }

    const DEVICE: &str = "0123456789abcdef0123456789abcdef";
    const OTHER: &str = "fedcba9876543210fedcba9876543210";

    fn route(label: &str) -> Result<Route, &'static str> {
        Route::of_window(label, |id| id == DEVICE)
    }

    #[test]
    fn a_window_is_routed_by_its_label_and_by_the_devices_this_one_controls() {
        assert_eq!(route("main"), Ok(Route::Local));
        assert_eq!(route(&format!("remote-{DEVICE}")), Ok(Route::Device(DEVICE.into())));
        // A device this one does not control, and every label that is not exactly ours.
        for label in [
            format!("remote-{OTHER}"),
            "remote-".to_owned(),
            "remote-short".to_owned(),
            format!("remote-{}", DEVICE.to_uppercase()),
            format!("remote-{DEVICE}0"),
            format!("remote-{DEVICE} "),
            format!("Remote-{DEVICE}"),
            format!("remote-../{}", &DEVICE[..29]),
            format!("main-{DEVICE}"),
            String::new(),
            "main2".to_owned(),
            "other".to_owned(),
        ] {
            assert_eq!(route(&label), Err("notPermitted"), "{label}");
        }
    }

    #[test]
    fn a_remote_window_forwards_everything_but_what_is_about_the_viewer() {
        let device = Route::Device(DEVICE.into());
        let forwarded = [
            json!({"command": "getStatuses"}),
            json!({"command": "getPreferences"}),
            json!({"command": "setToolActive", "args": {"tool": "proxy", "active": true}}),
            json!({"command": "getDevices"}),
            json!({"command": "forgetDevice", "args": {"id": OTHER}}),
            json!({"command": "getSession"}),
            json!({"command": "saveProxyApps", "args": {"apps": []}}),
        ];
        for value in forwarded {
            assert_eq!(plan(&device, &request(value)), Plan::Forward(DEVICE.into()));
        }
        for value in [json!({"command": "getSystemLanguage"}), json!({"command": "getViewer"})] {
            assert_eq!(plan(&device, &request(value)), Plan::Here);
        }
    }

    #[test]
    fn the_main_window_runs_everything_here() {
        for value in [
            json!({"command": "getStatuses"}),
            json!({"command": "getViewer"}),
            json!({"command": "openRemoteWindow", "args": {"id": DEVICE}}),
        ] {
            assert_eq!(plan(&Route::Local, &request(value)), Plan::Here);
        }
    }

    #[test]
    fn a_remote_window_cannot_open_windows_or_call_other_devices() {
        let device = Route::Device(DEVICE.into());
        for value in [
            json!({"command": "openRemoteWindow", "args": {"id": DEVICE}}),
            json!({"command": "remoteCall", "args": {"id": OTHER, "request": {"command": "getStatuses"}}}),
        ] {
            assert_eq!(plan(&device, &request(value)), Plan::Refuse);
        }
    }

    #[test]
    fn only_the_language_questions_run_on_the_viewer() {
        // A new request that runs on the viewer must be added here on purpose.
        let viewer = [
            json!({"command": "getSystemLanguage"}),
            json!({"command": "getViewer"}),
            json!({"command": "copyText", "args": {"text": "x"}}),
            json!({"command": "windowReady"}),
        ];
        for value in viewer {
            assert!(request(value).runs_on_viewer());
        }
        for value in [
            json!({"command": "getPreferences"}),
            json!({"command": "setLanguage", "args": {"language": "es"}}),
            json!({"command": "setTheme", "args": {"theme": "dark"}}),
            json!({"command": "getSession"}),
            json!({"command": "getUpdateStatus"}),
            json!({"command": "checkForUpdate"}),
        ] {
            assert!(!request(value).runs_on_viewer());
        }
    }

    #[test]
    fn only_the_window_that_painted_shows_and_no_device_can_show_one() {
        let preferences = Preferences::default();
        let ready = request(json!({"command": "windowReady"}));
        assert!(!ready.is_read());
        let all = Origin::Remote(Permissions { granted: Level::Full.granted(), screen: true, files: Some(FilesMode::ReadWrite), peer: None });
        for origin in [NONE, CONTROL, ACTIONS, all] {
            assert_eq!(allowed(origin, &ready, &preferences), Err("localOnly"));
        }
        // The panel and a window that controls a device both show themselves on this Mac.
        assert_eq!(plan(&Route::Local, &ready), Plan::Here);
        assert_eq!(plan(&Route::Device(DEVICE.into()), &ready), Plan::Here);
        // It takes no window from its data.
        assert!(serde_json::from_value::<Request>(json!({"command": "windowReady", "args": {"label": "main"}})).is_err());
    }

    #[test]
    fn copying_is_local_only_runs_on_the_viewer_and_has_a_size_cap() {
        let preferences = Preferences::default();
        let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
        let id = "0123456789abcdef0123456789abcdef";
        for value in [
            json!({"command": "copyText", "args": {"text": "hello"}}),
            json!({"command": "shellCommand", "args": {"id": id, "copy": true}}),
            json!({"command": "actionCommandLine", "args": {"command": "ls", "copy": true}}),
        ] {
            let parsed = request(value.clone());
            assert!(!parsed.is_read(), "{value}");
            for origin in [NONE, CONTROL, ACTIONS, both] {
                assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"), "{value}");
            }
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
        }
        // A window that controls a device copies on the machine of the person who sits at it.
        let copy = request(json!({"command": "copyText", "args": {"text": "hello"}}));
        assert_eq!(plan(&Route::Device(DEVICE.into()), &copy), Plan::Here);
        // `copy` is optional, so the old shape still parses.
        assert!(matches!(
            request(json!({"command": "shellCommand", "args": {"id": id}})),
            Request::ShellCommand { copy: false, .. }
        ));
        assert!(crate::clipboard::write(&"a".repeat(crate::clipboard::MAX_TEXT + 1)).is_err());
    }

    #[test]
    fn copied_lines_are_the_person_here_only() {
        let preferences = Preferences::default();
        for (value, read) in [
            (json!({"command": "previewProxyCommand", "args": {"id": "claude-code"}}), true),
            (json!({"command": "copyProxyCommand", "args": {"id": "claude-code"}}), false),
            (json!({"command": "getProxyCopies"}), true),
            (json!({"command": "revokeProxyCopy", "args": {"id": "0123abcd"}}), false),
        ] {
            let parsed = request(value.clone());
            assert_eq!(parsed.access(&preferences), Access::LocalOnly, "{value}");
            assert_eq!(parsed.is_read(), read, "{value}");
            assert!(!parsed.runs_on_viewer(), "{value}");
            for origin in [NONE, CONTROL, ACTIONS, FILES_WRITE] {
                assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"), "{value}");
            }
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
        }
        // What is kept back is data of the hub. The old form of a share is refused from the webview.
        let share = request(json!({"command": "setHubShare", "args": {"id": DEVICE, "share": {"noPassThrough": true}}}));
        assert!(matches!(share, Request::SetHubShare { share, .. } if share.no_pass_through));
        assert!(serde_json::from_value::<Request>(json!({"command": "setHubShare", "args": {"id": DEVICE, "share": {"passThrough": true}}})).is_err());
        let told = request(json!({"command": "setHubShares", "args": {"shares": {"passThrough": true}}}));
        assert!(matches!(told, Request::SetHubShares { shares } if shares.pass_through));
        assert!(serde_json::from_value::<Request>(json!({"command": "setHubShares", "args": {"shares": {"passThrough": true, "token": "x"}}})).is_err());
    }

    #[test]
    fn checking_a_device_is_local_only_and_never_sent_by_a_device_window() {
        let preferences = Preferences::default();
        let check = request(json!({"command": "checkDevice", "args": {"id": DEVICE}}));
        assert!(!check.is_read() && !check.runs_on_viewer());
        assert_eq!(allowed(CONTROL, &check, &preferences), Err("localOnly"));
        assert_eq!(allowed(Origin::Local, &check, &preferences), Ok(()));
        assert_eq!(plan(&Route::Device(DEVICE.into()), &check), Plan::Refuse);
        assert_eq!(plan(&Route::Local, &check), Plan::Here);
    }

    #[test]
    fn only_the_hub_chooses_what_it_shares_and_only_the_device_it_controls_hears_it() {
        let preferences = Preferences::default();
        // What this Mac shares, and the reads and checks of what reaches this device, are the person's here.
        for value in [
            json!({"command": "setHubShare", "args": {"id": DEVICE, "share": {"noPassThrough": true, "noProviders": ["p-kimi"]}}}),
            json!({"command": "getHubShares"}),
            json!({"command": "checkHubPassThrough", "args": {"hub": DEVICE}}),
        ] {
            let parsed = request(value.clone());
            assert_eq!(parsed.access(&preferences), Access::LocalOnly, "{value}");
            assert!(!parsed.runs_on_viewer(), "{value}");
            for origin in [NONE, CONTROL, ACTIONS, FILES_WRITE] {
                assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"), "{value}");
            }
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
            assert_eq!(plan(&Route::Device(DEVICE.into()), &parsed), Plan::Refuse, "{value}");
        }
        // What the hub tells a device it controls needs Control there, and changes nothing but that data.
        let told = request(json!({"command": "setHubShares", "args": {"shares": {"passThrough": true, "passThroughOn": true, "providers": []}}}));
        assert_eq!(told.access(&preferences), Access::Capability(Capability::Hub));
        assert!(!told.is_read() && !told.runs_on_viewer());
        assert_eq!(allowed(NONE, &told, &preferences), Err("notPermitted"));
        assert_eq!(allowed(CONTROL, &told, &preferences), Ok(()));
        assert!(!told.may_be_called_remotely(), "a window never sends it through RemoteCall");
        // Unknown fields and a share list that is not text are refused at parsing.
        for bad in [
            json!({"command": "setHubShares", "args": {"shares": {"passThrough": true, "command": "rm"}}}),
            json!({"command": "setHubShare", "args": {"id": DEVICE, "share": {"passThrough": true, "port": 22}}}),
        ] {
            assert!(serde_json::from_value::<Request>(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn checking_a_pass_through_is_a_local_read_that_a_device_window_never_sends() {
        let preferences = Preferences::default();
        for (value, again) in [
            (json!({"command": "checkPassThrough", "args": {"device": DEVICE}}), false),
            (json!({"command": "checkPassThrough", "args": {"device": DEVICE, "again": true}}), true),
        ] {
            let check = request(value);
            assert!(matches!(&check, Request::CheckPassThrough { device, again: asked } if device == DEVICE && *asked == again));
            assert!(check.is_read() && !check.runs_on_viewer());
            assert_eq!(check.access(&preferences), Access::LocalOnly);
            for origin in [NONE, CONTROL, ACTIONS, FILES_WRITE] {
                assert_eq!(allowed(origin, &check, &preferences), Err("localOnly"));
            }
            assert_eq!(allowed(Origin::Local, &check, &preferences), Ok(()));
            assert_eq!(plan(&Route::Device(DEVICE.into()), &check), Plan::Refuse);
            assert_eq!(plan(&Route::Local, &check), Plan::Here);
        }
    }

    #[test]
    fn the_viewer_and_the_windows_are_not_something_a_remote_device_may_ask() {
        let preferences = Preferences::default();
        let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
        for value in [
            json!({"command": "getViewer"}),
            json!({"command": "openRemoteWindow", "args": {"id": DEVICE}}),
            json!({"command": "remoteCall", "args": {"id": DEVICE, "request": {"command": "getStatuses"}}}),
        ] {
            let parsed = request(value);
            assert_eq!(allowed(both, &parsed, &preferences), Err("localOnly"));
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
        }
        assert!(request(json!({"command": "getViewer"})).is_read());
    }

    #[test]
    fn a_paired_device_with_no_permission_may_ask_who_answers() {
        let preferences = Preferences::default();
        let session = request(json!({"command": "getSession"}));
        assert_eq!(session.access(&preferences), Access::Paired);
        assert_eq!(allowed(NONE, &session, &preferences), Ok(()));
        assert_eq!(allowed(CONTROL, &session, &preferences), Ok(()));
        assert_eq!(allowed(Origin::Local, &session, &preferences), Ok(()));
        assert!(session.is_read());
        // Paired is not control: the next request of the same device is still refused.
        let status = request(json!({"command": "getStatuses"}));
        assert_eq!(allowed(NONE, &status, &preferences), Err("notPermitted"));
    }

    fn application_requests() -> [Value; 3] {
        [
            json!({"command": "listApplications"}),
            json!({"command": "getAppIcon", "args": {"bundleId": "com.apple.Safari"}}),
            json!({"command": "openApplication", "args": {"bundleId": "com.apple.Safari"}}),
        ]
    }

    #[test]
    fn applications_need_their_own_permission_and_control_alone_is_refused() {
        let preferences = Preferences::default();
        let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
        for value in application_requests() {
            let parsed = request(value);
            assert_eq!(parsed.access(&preferences), Access::Capability(Capability::Applications));
            assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"));
            assert_eq!(allowed(CONTROL, &parsed, &preferences), Err("notPermitted"));
            assert_eq!(allowed(ACTIONS, &parsed, &preferences), Err("notPermitted"));
            // Applications alone is enough.
            assert_eq!(allowed(APPLICATIONS, &parsed, &preferences), Ok(()));
            assert_eq!(allowed(both, &parsed, &preferences), Ok(()));
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
        }
        // And Applications does not open Control.
        let status = request(json!({"command": "getStatuses"}));
        assert_eq!(allowed(APPLICATIONS, &status, &preferences), Err("notPermitted"));
    }

    #[test]
    fn only_opening_an_application_is_not_a_read() {
        let [list, icon, open] = application_requests().map(request);
        assert!(list.is_read() && icon.is_read() && !open.is_read());
        for parsed in [&list, &icon, &open] {
            // They run on the device that is asked, also from the window of a device.
            assert!(!parsed.runs_on_viewer());
            assert!(!parsed.is_controller_side());
            assert!(parsed.may_be_called_remotely());
        }
    }

    #[test]
    fn the_icon_cache_and_the_pins_belong_to_the_controller() {
        let preferences = Preferences::default();
        let device = Route::Device(DEVICE.into());
        for value in [
            json!({"command": "getCachedIcon", "args": {"id": DEVICE, "bundleId": "com.apple.Safari", "version": "17.0"}}),
            json!({"command": "setPinnedApps", "args": {"id": DEVICE, "bundleIds": ["com.apple.Safari"]}}),
        ] {
            let parsed = request(value);
            assert!(parsed.is_controller_side());
            assert!(!parsed.may_be_called_remotely());
            assert_eq!(plan(&device, &parsed), Plan::Refuse);
            assert_eq!(plan(&Route::Local, &parsed), Plan::Here);
            for origin in [NONE, CONTROL, APPLICATIONS, ACTIONS] {
                assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"));
            }
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
        }
    }

    #[test]
    fn the_devices_view_may_call_only_a_few_requests_on_a_device() {
        for value in [
            json!({"command": "getStatuses"}),
            json!({"command": "setToolActive", "args": {"tool": "caffeinate", "active": false}}),
            json!({"command": "getSession"}),
        ].into_iter().chain(application_requests()) {
            assert!(request(value).may_be_called_remotely());
        }
        for value in [
            json!({"command": "getPreferences"}),
            json!({"command": "saveProxyApps", "args": {"apps": []}}),
            json!({"command": "forgetDevice", "args": {"id": DEVICE}}),
            json!({"command": "remoteCall", "args": {"id": DEVICE, "request": {"command": "getStatuses"}}}),
            json!({"command": "restartToUpdate"}),
        ] {
            assert!(!request(value).may_be_called_remotely());
        }
    }

    fn read_requests() -> [Value; 2] {
        [
            json!({"command": "listActions"}),
            json!({"command": "getActionRun", "args": {"runId": "0123456789abcdef"}}),
        ]
    }

    fn actions_requests() -> Vec<Value> {
        let id = "0123456789abcdef0123456789abcdef";
        let mut all = read_requests().to_vec();
        all.extend([
            json!({"command": "runAction", "args": {"id": id}}),
            json!({"command": "stopActionRun", "args": {"runId": "0123456789abcdef"}}),
            json!({"command": "scheduleAction", "args": {"id": id, "schedule": {"kind": "daily", "time": "02:00"}, "notifyOnFailure": true}}),
            json!({"command": "clearSchedule", "args": {"id": id}}),
        ]);
        all
    }

    fn writing_requests() -> [Value; 3] {
        let id = "0123456789abcdef0123456789abcdef";
        [
            json!({"command": "createAction", "args": {"name": "x", "command": "echo hi"}}),
            json!({"command": "updateAction", "args": {"id": id, "name": "x", "command": "echo hi", "timeoutSeconds": 10}}),
            json!({"command": "deleteAction", "args": {"id": id}}),
        ]
    }

    #[test]
    fn remote_control_is_refused_for_every_action_request() {
        let preferences = Preferences::default();
        let all = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, false, false).granted(), screen: false, files: None, peer: None });
        for value in actions_requests().into_iter().chain(writing_requests()) {
            let parsed = request(value.clone());
            for origin in [NONE, CONTROL, APPLICATIONS, all] {
                assert!(allowed(origin, &parsed, &preferences).is_err(), "{value}");
            }
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
        }
    }

    #[test]
    fn remote_actions_can_run_and_schedule_but_not_write_an_action() {
        let preferences = Preferences::default();
        for value in actions_requests() {
            let parsed = request(value.clone());
            assert_eq!(parsed.access(&preferences), Access::Capability(Capability::Actions), "{value}");
            assert_eq!(allowed(ACTIONS, &parsed, &preferences), Ok(()), "{value}");
            assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"), "{value}");
        }
        for value in writing_requests() {
            let parsed = request(value.clone());
            assert_eq!(parsed.access(&preferences), Access::LocalOnly, "{value}");
            let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
            for origin in [NONE, CONTROL, ACTIONS, both] {
                assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"), "{value}");
            }
        }
    }

    #[test]
    fn the_action_requests_say_what_they_read_and_where_they_run() {
        for value in read_requests() {
            assert!(request(value).is_read());
        }
        for value in actions_requests().into_iter().skip(2).chain(writing_requests()) {
            assert!(!request(value).is_read());
        }
        for value in actions_requests().into_iter().chain(writing_requests()) {
            let parsed = request(value);
            // An action belongs to the device that is asked, also from the window of a device.
            assert!(!parsed.runs_on_viewer() && !parsed.is_controller_side());
            assert_eq!(plan(&Route::Device(DEVICE.into()), &parsed), Plan::Forward(DEVICE.into()));
        }
    }

    #[test]
    fn the_devices_view_may_run_and_schedule_actions_but_not_write_them() {
        for value in actions_requests() {
            assert!(request(value).may_be_called_remotely());
        }
        for value in writing_requests() {
            assert!(!request(value).may_be_called_remotely());
        }
    }

    #[test]
    fn turning_on_the_start_of_the_tools_at_launch_is_for_the_person_here() {
        let preferences = Preferences::default();
        let on = request(json!({"command": "setStartToolsOnLaunch", "args": {"enabled": true}}));
        let off = request(json!({"command": "setStartToolsOnLaunch", "args": {"enabled": false}}));
        let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
        for origin in [NONE, CONTROL, ACTIONS, both] {
            assert_eq!(allowed(origin, &on, &preferences), Err("localOnly"));
        }
        assert_eq!(allowed(Origin::Local, &on, &preferences), Ok(()));
        // Turning it off stays remote control.
        assert_eq!(allowed(CONTROL, &off, &preferences), Ok(()));
        assert_eq!(allowed(NONE, &off, &preferences), Err("notPermitted"));
        assert!(!on.is_read() && !off.is_read());
    }

    #[test]
    fn pinning_tools_is_remote_control_and_not_a_read() {
        let preferences = Preferences::default();
        let pin = request(json!({"command": "setPinnedTools", "args": {"tools": ["caffeinate"]}}));
        assert_eq!(allowed(CONTROL, &pin, &preferences), Ok(()));
        assert_eq!(allowed(NONE, &pin, &preferences), Err("notPermitted"));
        assert_eq!(allowed(Origin::Local, &pin, &preferences), Ok(()));
        assert!(!pin.is_read() && !pin.runs_on_viewer());
    }

    #[test]
    fn only_the_person_here_adds_the_proxy_to_quick_start() {
        let preferences = Preferences::default();
        let proxy_on = request(json!({"command": "setQuickStart", "args": {"tool": "proxy", "include": true}}));
        let proxy_off = request(json!({"command": "setQuickStart", "args": {"tool": "proxy", "include": false}}));
        let caffeinate_on = request(json!({"command": "setQuickStart", "args": {"tool": "caffeinate", "include": true}}));
        assert_eq!(allowed(CONTROL, &proxy_on, &preferences), Err("localOnly"));
        assert_eq!(allowed(Origin::Local, &proxy_on, &preferences), Ok(()));
        assert_eq!(allowed(CONTROL, &proxy_off, &preferences), Ok(()));
        assert_eq!(allowed(CONTROL, &caffeinate_on, &preferences), Ok(()));
    }

    #[test]
    fn the_id_of_a_device_in_an_origin_is_exact() {
        let id = "0123456789abcdef0123456789abcdef";
        let origin = Origin::Remote(Permissions { peer: PeerId::parse(id), ..Permissions::default() });
        assert_eq!(origin.peer(), Some(id));
        assert_eq!(Origin::Local.peer(), None);
        for bad in ["", "short", &id.to_uppercase(), &format!("{id}0"), "../0123456789abcdef0123456789abcd"] {
            assert!(PeerId::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn no_shell_request_is_accepted_from_any_remote_origin() {
        let preferences = Preferences::default();
        let id = "0123456789abcdef0123456789abcdef";
        let all = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: PeerId::parse(id) });
        for value in [
            json!({"command": "grantShell", "args": {"id": id, "minutes": 60}}),
            json!({"command": "grantShell", "args": {"id": id, "minutes": null}}),
            json!({"command": "revokeShell", "args": {"id": id}}),
            json!({"command": "dismissKeysWarning", "args": {"id": 1}}),
            json!({"command": "openShell", "args": {"id": id}}),
            json!({"command": "shellCommand", "args": {"id": id}}),
            json!({"command": "testActionCommand", "args": {"command": "echo hi"}}),
            json!({"command": "actionCommandLine", "args": {"command": "echo hi"}}),
        ] {
            let parsed = request(value.clone());
            for origin in [NONE, CONTROL, APPLICATIONS, ACTIONS, all] {
                assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"), "{value}");
            }
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
            // The Devices view cannot send one through `RemoteCall` to another device either.
            assert!(!parsed.may_be_called_remotely(), "{value}");
            assert!(!parsed.is_read() && !parsed.runs_on_viewer());
        }
    }

    #[test]
    fn screen_sharing_is_read_with_the_screen_permission_and_turned_on_only_at_the_device() {
        let preferences = Preferences::default();
        let id = "0123456789abcdef0123456789abcdef";
        let read = request(json!({"command": "getScreenSharing"}));
        let screen = Origin::Remote(Permissions { granted: Granted::of(&[]), screen: true, files: None, peer: None });
        assert_eq!(read.access(&preferences), Access::Screen);
        assert_eq!(allowed(screen, &read, &preferences), Ok(()));
        // Control alone does not show the screen.
        assert_eq!(allowed(CONTROL, &read, &preferences), Err("notPermitted"));
        assert_eq!(allowed(NONE, &read, &preferences), Err("notPermitted"));
        assert_eq!(allowed(ACTIONS, &read, &preferences), Err("notPermitted"));
        assert_eq!(allowed(Origin::Local, &read, &preferences), Ok(()));
        assert!(read.is_read() && read.may_be_called_remotely() && !read.runs_on_viewer());
        // The Devices view asks the other device, and a window of a device forwards it.
        assert_eq!(plan(&Route::Device(id.to_owned()), &read), Plan::Forward(id.to_owned()));
        for value in [
            json!({"command": "enableScreenSharing"}),
            json!({"command": "openScreenSharingSettings"}),
            json!({"command": "openScreen", "args": {"id": id}}),
        ] {
            let parsed = request(value.clone());
            assert!(!parsed.may_be_called_remotely() && !parsed.is_read(), "{value}");
        }
        // Opening a screen is the person at the main window, for a device that this one controls.
        let open = request(json!({"command": "openScreen", "args": {"id": id}}));
        assert_eq!(plan(&Route::Device(id.to_owned()), &open), Plan::Refuse);
        assert_eq!(plan(&Route::Local, &open), Plan::Here);
        let enable = request(json!({"command": "enableScreenSharing"}));
        assert_eq!(plan(&Route::Device(id.to_owned()), &enable), Plan::Forward(id.to_owned()));
    }

    #[test]
    fn a_window_that_controls_a_device_cannot_open_a_shell_and_a_grant_goes_to_that_device_to_be_refused() {
        let id = "0123456789abcdef0123456789abcdef";
        let route = Route::Device(id.to_owned());
        assert_eq!(plan(&route, &request(json!({"command": "openShell", "args": {"id": id}}))), Plan::Refuse);
        assert_eq!(plan(&route, &request(json!({"command": "shellCommand", "args": {"id": id}}))), Plan::Refuse);
        // Testing an action command runs on the Mac of the person at the main window, so a window of a device never sends it.
        for value in [
            json!({"command": "testActionCommand", "args": {"command": "ls"}}),
            json!({"command": "actionCommandLine", "args": {"command": "ls"}}),
        ] {
            assert_eq!(plan(&route, &request(value.clone())), Plan::Refuse);
            assert_eq!(plan(&Route::Local, &request(value)), Plan::Here);
        }
        // A grant from such a window is not run here. It goes to the device, which answers `localOnly`.
        let grant = request(json!({"command": "grantShell", "args": {"id": id, "minutes": 5}}));
        assert_eq!(plan(&route, &grant), Plan::Forward(id.to_owned()));
        assert_eq!(plan(&Route::Local, &grant), Plan::Here);
        assert_eq!(plan(&Route::Local, &request(json!({"command": "openShell", "args": {"id": id}}))), Plan::Here);
        // A label that is not a controlled device gets nothing.
        assert_eq!(Route::of_window("remote-0123", |_| true), Err("notPermitted"));
        assert_eq!(Route::of_window("other", |_| true), Err("notPermitted"));
    }

    /// Every files request, with its access.
    fn files_requests() -> Vec<(Value, Access)> {
        let (root, path) = ("r", "docs");
        let read = Access::Files { write: false };
        let write = Access::Files { write: true };
        vec![
            (json!({"command": "getFileShare"}), Access::Paired),
            (json!({"command": "listFiles", "args": {"root": root, "path": path}}), read),
            (json!({"command": "statFile", "args": {"root": root, "path": path}}), read),
            (json!({"command": "readFileChunk", "args": {"root": root, "path": path, "offset": 0, "length": 10}}), read),
            (json!({"command": "beginUpload", "args": {"root": root, "path": path, "name": "n", "size": 1}}), write),
            (json!({"command": "writeFileChunk", "args": {"uploadId": "x", "offset": 0, "data": "AA=="}}), write),
            (json!({"command": "finishUpload", "args": {"uploadId": "x"}}), write),
            (json!({"command": "cancelUpload", "args": {"uploadId": "x"}}), write),
            (json!({"command": "makeFolder", "args": {"root": root, "path": path, "name": "n"}}), write),
            (json!({"command": "deleteEntry", "args": {"root": root, "path": path, "recursive": false}}), write),
            (json!({"command": "renameEntry", "args": {"root": root, "path": path, "name": "n"}}), write),
        ]
    }

    #[test]
    fn each_files_request_declares_its_access_and_only_a_matching_grant_passes() {
        let preferences = Preferences::default();
        let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
        for (value, access) in files_requests() {
            let parsed = request(value.clone());
            assert_eq!(parsed.access(&preferences), access, "{value}");
            // The person here may always ask. Nothing the other permissions give reaches files.
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
            let expected = |origin: Origin| match (access, origin) {
                (Access::Paired, _) => Ok(()),
                (Access::Files { write: false }, Origin::Remote(Permissions { files: Some(_), .. })) => Ok(()),
                (Access::Files { write: true }, Origin::Remote(Permissions { files: Some(FilesMode::ReadWrite), .. })) => Ok(()),
                _ => Err("notPermitted"),
            };
            for origin in [NONE, CONTROL, APPLICATIONS, ACTIONS, both, FILES_READ, FILES_WRITE] {
                assert_eq!(allowed(origin, &parsed, &preferences), expected(origin), "{value}");
            }
        }
        // Spelled out for the two grants.
        let write = request(json!({"command": "deleteEntry", "args": {"root": "r", "path": "p", "recursive": true}}));
        assert_eq!(allowed(FILES_READ, &write, &preferences), Err("notPermitted"));
        assert_eq!(allowed(FILES_WRITE, &write, &preferences), Ok(()));
        let read = request(json!({"command": "listFiles", "args": {"root": "r", "path": ""}}));
        assert_eq!(allowed(FILES_READ, &read, &preferences), Ok(()));
        assert_eq!(allowed(NONE, &read, &preferences), Err("notPermitted"));
        // Files do not give Control, Applications, or Actions.
        for value in [json!({"command": "getStatuses"}), json!({"command": "listApplications"}), json!({"command": "listActions"})] {
            assert_eq!(allowed(FILES_WRITE, &request(value.clone()), &preferences), Err("notPermitted"), "{value}");
        }
    }

    #[test]
    fn granting_files_and_the_helpers_of_the_person_are_local_only_and_never_sent_to_a_device() {
        let preferences = Preferences::default();
        let id = "0123456789abcdef0123456789abcdef";
        let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: Some(FilesMode::ReadWrite), peer: None });
        let local_only = [
            json!({"command": "grantFiles", "args": {"id": id, "scope": "folders", "folders": ["~/Lazy Worker"], "mode": "read", "minutes": 60}}),
            json!({"command": "grantFiles", "args": {"id": id, "scope": "disk", "folders": [], "mode": "readWrite", "minutes": null}}),
            json!({"command": "revokeFiles", "args": {"id": id}}),
            json!({"command": "pickFiles"}),
            json!({"command": "pickFolder"}),
            json!({"command": "pickSaveFile", "args": {"name": "a.txt"}}),
            json!({"command": "queueUpload", "args": {"id": id, "root": "r", "path": "", "files": ["/tmp/a"]}}),
            json!({"command": "queueDownload", "args": {"id": id, "root": "r", "paths": ["a"], "destination": "/tmp/a"}}),
            json!({"command": "getTransfers"}),
            json!({"command": "stopTransfer", "args": {"id": 1}}),
            json!({"command": "clearTransfers"}),
        ];
        for value in local_only {
            let parsed = request(value.clone());
            for origin in [NONE, CONTROL, FILES_WRITE, both] {
                assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"), "{value}");
            }
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
            assert!(!parsed.may_be_called_remotely(), "{value}");
        }
        // A window that controls a device never sends the pickers or the transfers, and forwards the grant to be refused there.
        let device = Route::Device(DEVICE.into());
        for value in [
            json!({"command": "pickFiles"}),
            json!({"command": "queueUpload", "args": {"id": id, "root": "r", "path": "", "files": []}}),
            json!({"command": "getTransfers"}),
        ] {
            assert_eq!(plan(&device, &request(value.clone())), Plan::Refuse, "{value}");
        }
        let grant = request(json!({"command": "grantFiles", "args": {"id": id, "scope": "disk", "folders": [], "mode": "read", "minutes": 5}}));
        assert_eq!(plan(&device, &grant), Plan::Forward(DEVICE.into()));
        // The Devices view may send the few that the explorer needs, and not the chunks, which the transfers send themselves.
        for (value, _) in files_requests() {
            let parsed = request(value.clone());
            let name = value["command"].as_str().unwrap();
            let listed = ["getFileShare", "listFiles", "statFile", "makeFolder", "deleteEntry", "renameEntry"].contains(&name);
            assert_eq!(parsed.may_be_called_remotely(), listed, "{name}");
            assert!(!parsed.runs_on_viewer() && !parsed.is_controller_side(), "{name}");
        }
        // Reads are not logged when they work, and neither is a chunk. An upload or a delete always is.
        let reads: Vec<_> = files_requests().into_iter().filter(|(value, _)| request(value.clone()).is_read()).map(|(value, _)| value["command"].as_str().unwrap().to_owned()).collect();
        assert_eq!(reads, ["getFileShare", "listFiles", "statFile", "readFileChunk"]);
        let chunks: Vec<_> = files_requests().into_iter().filter(|(value, _)| request(value.clone()).is_file_chunk()).map(|(value, _)| value["command"].as_str().unwrap().to_owned()).collect();
        assert_eq!(chunks, ["readFileChunk", "writeFileChunk"]);
    }


    fn provider_server() -> Value {
        json!({
            "id": "p-kimi", "template": "kimi", "name": "Kimi", "icon": "kimi",
            "anthropicUrl": "https://api.moonshot.ai/anthropic", "responsesUrl": "https://api.moonshot.ai/v1",
            "models": {"opus": "kimi-k3", "sonnet": "kimi-k3", "haiku": "kimi-k3", "codex": "kimi-k3"},
            "port": 8901, "quickStart": false, "keyHeader": "bearer",
            "extraHeaders": [{"name": "X-Workspace", "value": "ws-secret"}],
            "extraEnv": [{"name": "API_TIMEOUT_MS", "value": "600000"}],
        })
    }

    /// Every provider request with the access it needs and whether it only reads.
    fn provider_requests() -> Vec<(Value, Access, bool)> {
        vec![
            (json!({"command": "getProviderTemplates"}), Access::Capability(Capability::Providers), true),
            (json!({"command": "getProviderServers"}), Access::Capability(Capability::Providers), true),
            (json!({"command": "suggestProviderPort"}), Access::LocalOnly, true),
            (json!({"command": "saveProviderServer", "args": {"server": provider_server()}}), Access::LocalOnly, false),
            (json!({"command": "deleteProviderServer", "args": {"id": "p-kimi"}}), Access::LocalOnly, false),
            (json!({"command": "setProviderKey", "args": {"id": "p-kimi", "key": "sk-1"}}), Access::LocalOnly, false),
            (json!({"command": "hasProviderKey", "args": {"id": "p-kimi"}}), Access::LocalOnly, true),
            (json!({"command": "deleteProviderKey", "args": {"id": "p-kimi"}}), Access::LocalOnly, false),
            (json!({"command": "testProvider", "args": {"server": provider_server(), "key": "sk-1"}}), Access::LocalOnly, false),
            (json!({"command": "testProvider", "args": {"server": provider_server()}}), Access::LocalOnly, false),
            (json!({"command": "getProviderLog"}), Access::LocalOnly, true),
            (json!({"command": "launchWithProvider", "args": {"id": "claude-code"}}), Access::LocalOnly, false),
            (json!({"command": "launchWithProvider", "args": {"id": "codex-code", "model": "kimi-k3"}}), Access::LocalOnly, false),
        ]
    }

    #[test]
    fn every_provider_request_declares_its_access_and_only_reads_of_what_exists_are_remote() {
        let preferences = Preferences::default();
        let everything = Origin::Remote(Permissions { granted: Level::Full.granted(), screen: true, files: Some(FilesMode::ReadWrite), peer: None });
        for (value, access, read) in provider_requests() {
            let parsed = request(value.clone());
            assert_eq!(parsed.access(&preferences), access, "{value}");
            assert_eq!(parsed.is_read(), read, "{value}");
            assert!(!parsed.runs_on_viewer(), "{value}");
            assert!(!parsed.may_be_called_remotely(), "{value}");
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
            let remote = allowed(everything, &parsed, &preferences);
            match access {
                Access::LocalOnly => assert_eq!(remote, Err("localOnly"), "{value}"),
                _ => {
                    assert_eq!(remote, Ok(()), "{value}");
                    assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"), "{value}");
                }
            }
            // A window that controls a device sends it there, where the device checks it.
            assert_eq!(plan(&Route::Device("d".into()), &parsed), Plan::Forward("d".into()));
        }
    }

    #[test]
    fn any_paired_device_may_ask_which_provider_servers_a_device_has() {
        let preferences = Preferences::default();
        // The answer says what each server is and gives models only for what the grant covers, so pairing is enough to ask.
        let shared = request(json!({"command": "getSharedProviders"}));
        assert_eq!(shared.access(&preferences), Access::Paired);
        assert!(shared.is_read() && !shared.runs_on_viewer() && shared.may_be_called_remotely());
        assert_eq!(allowed(NONE, &shared, &preferences), Ok(()));
        assert_eq!(plan(&Route::Device("d".into()), &shared), Plan::Forward("d".into()));
    }

    #[test]
    fn a_paired_device_may_ask_for_the_tailnet_address_and_the_devices_view_never_does() {
        let preferences = Preferences::default();
        // The controller asks it natively, never through `RemoteCall`, and it changes nothing.
        let asked = request(json!({"command": "getTailnetAddress"}));
        assert_eq!(asked.access(&preferences), Access::Paired);
        assert!(asked.is_read() && !asked.runs_on_viewer() && !asked.may_be_called_remotely());
        assert_eq!(allowed(NONE, &asked, &preferences), Ok(()));
    }

    #[test]
    fn only_a_device_with_control_lists_the_models_of_a_server() {
        let preferences = Preferences::default();
        let parsed = request(json!({"command": "listProviderModels", "args": {"id": "p-kimi"}}));
        assert_eq!(parsed.access(&preferences), Access::Capability(Capability::Providers));
        assert!(parsed.is_read() && !parsed.runs_on_viewer() && parsed.may_be_called_remotely());
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
        assert_eq!(allowed(CONTROL, &parsed, &preferences), Ok(()));
        assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"));
        assert_eq!(plan(&Route::Device("d".into()), &parsed), Plan::Forward("d".into()));
    }

    #[test]
    fn a_provider_request_that_reads_a_key_there_waits_longer_for_the_person_there() {
        // The device may read its key first, and the Keychain may ask the person there.
        assert!(request(json!({"command": "listProviderModels", "args": {"id": "p-kimi"}})).may_wait_for_person());
        assert!(request(json!({"command": "setProviderActive", "args": {"id": "p-kimi", "active": true}})).may_wait_for_person());
        assert!(!request(json!({"command": "getSharedProviders"})).may_wait_for_person());
    }

    #[test]
    fn a_device_with_control_turns_a_gateway_on_or_off_and_leaves_a_security_event() {
        let preferences = Preferences::default();
        for active in [true, false] {
            let parsed = request(json!({"command": "setProviderActive", "args": {"id": "p-kimi", "active": active}}));
            assert_eq!(parsed.access(&preferences), Access::Capability(Capability::Providers));
            assert!(!parsed.is_read() && !parsed.runs_on_viewer() && parsed.may_be_called_remotely());
            assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
            assert_eq!(allowed(CONTROL, &parsed, &preferences), Ok(()));
            // Pairing alone, or every other permission, is not enough.
            assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"));
            let others = Origin::Remote(Permissions { granted: Granted::of(&[Capability::Applications, Capability::Actions, Capability::Mailbox]), screen: true, files: Some(FilesMode::ReadWrite), peer: None });
            assert_eq!(allowed(others, &parsed, &preferences), Err("notPermitted"));
            assert_eq!(plan(&Route::Device("d".into()), &parsed), Plan::Forward("d".into()));
        }
        // The event goes to the security file, with the server and the outcome, and a flood of it is counted.
        let dir = std::env::temp_dir().join(format!("lw-gateway-event-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = crate::remote::log::Log::open(dir.join("log.jsonl")).unwrap();
        log.append(&gateway_event("peer-a", "p-kimi", true, "ok")).unwrap();
        log.append(&gateway_event("peer-a", "p-kimi", false, "ok")).unwrap();
        log.append(&gateway_event("peer-a", "p-kimi", true, "providerPortTaken")).unwrap();
        for _ in 0..500 {
            log.append(&gateway_event("peer-a", "p-kimi", true, "ok")).unwrap();
        }
        let entries = log.read();
        let events: Vec<_> = entries.iter().filter(|entry| entry.request.starts_with("providerGateway")).collect();
        assert!(events.iter().all(|entry| entry.peer.as_deref() == Some("peer-a") && entry.detail.as_deref() == Some("p-kimi")));
        assert!(events.iter().any(|entry| entry.request == "providerGatewayOff" && entry.outcome == "ok"));
        assert!(events.iter().any(|entry| entry.request == "providerGatewayOn" && entry.outcome == "providerPortTaken"));
        assert!(events.iter().any(|entry| entry.request == "providerGatewayOn" && entry.outcome == "ok" && entry.count == 501));
        let security = std::fs::read_to_string(dir.join("log.security.jsonl")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(security.contains("providerGatewayOff") && security.contains("providerPortTaken"), "{security}");
    }

    #[cfg(unix)]
    #[test]
    fn a_remote_read_of_the_preferences_shows_what_a_provider_server_is_and_nothing_it_holds() {
        let mut preferences = Preferences::default();
        preferences.providers = vec![serde_json::from_value(provider_server()).unwrap()];
        let remote = preferences_view(&preferences, CONTROL).unwrap();
        assert_eq!(
            remote["providers"],
            json!([{"id": "p-kimi", "name": "Kimi", "template": "kimi", "icon": "kimi", "port": 8901}])
        );
        for hidden in ["moonshot", "ws-secret", "X-Workspace", "API_TIMEOUT_MS", "kimi-k3"] {
            assert!(!remote.to_string().contains(hidden), "{hidden}");
        }
        let local = preferences_view(&preferences, Origin::Local).unwrap();
        assert_eq!(local["providers"][0]["extraHeaders"][0]["value"], "ws-secret");
    }
}
