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
mod actions;
mod device_ops;
mod files;
mod launch;
mod mailbox;
mod meeting_ops;
mod notifications;
mod providers;
mod proxy_ops;
mod settings;
mod tools;

pub(crate) use launch::{quick_start_through_devices, restore_place};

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
            Access::Files { write } => match permissions.files {
                Some(FilesMode::ReadWrite) => Ok(()),
                Some(FilesMode::Read) if !write => Ok(()),
                _ => Err("notPermitted"),
            },
            Access::LocalOnly => Err("localOnly"),
            Access::Capability(_) => Err("notPermitted"),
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
    MaximizeAfterSetup,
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
    /// Chooses which releases the updater installs. Only the person at this device chooses it.
    SetUpdateChannel { channel: crate::preferences::UpdateChannel },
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
    SetPeerPermissions { id: String, level: Level },
    RemovePeer { id: String },
    OpenPairing { level: Level },
    /// Changes what the device that pairs next may do, while the pairing window is open.
    SetPairingPermissions { level: Level },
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
    /// What this device still needs before another can use one of its applications in a window there. A paired
    /// device with Use applications reads it.
    GetAppMirrorStatus,
    /// Asks macOS for Screen Recording or Accessibility, and opens its pane when it is still not allowed. Only the
    /// person at this device does it.
    RequestAppMirrorAccess { permission: crate::platform::MirrorPermission },
    /// Uses one application of a device that this one controls in a window here. Same rule as `OpenScreen`.
    UseApplication { id: String, bundle_id: String },
    /// The applications of other devices that this one shows in a window now.
    GetAppMirrors,
    /// Ends one of those windows' mirrors.
    EndAppMirror { id: String, bundle_id: String },
    /// The applications of devices that startup Quick start opens in a window here. Only the person at this device.
    GetAppMirrorQuickStart,
    /// Marks or unmarks one of those applications for startup Quick start. Only the person at this device.
    SetAppMirrorQuickStart { id: String, bundle_id: String, on: bool },
    /// Whether this device pauses AirDrop and Handoff while an application is shown, and whether the one-time step
    /// for that is done. A paired device with Use applications reads it.
    GetSmoothMirror,
    /// Turns that on or off. Turning it on asks for the one-time administrator step when it is missing. Only the
    /// person at this device.
    SetSmoothMirror { on: bool },
    /// The installed applications of this device, and which are open.
    ListApplications,
    /// The icon of an application of that list, as base64 text of one PNG.
    GetAppIcon { bundle_id: String },
    /// Opens an application of that list.
    OpenApplication { bundle_id: String },
    /// Asks an open application of the scanned list to quit, as its own Quit command does.
    QuitApplication { bundle_id: String },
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
    /// Opens a web link from a mailbox message in the default browser of the person at this window.
    /// The address came from another device, so `links::validate` checks it again.
    OpenLink { url: String },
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
    /// Sends the files or the picture on the pasteboard of the person here, read natively.
    MailboxPaste { party: MailboxParty },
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
    GetMeetingSources,
    CreateMeetingNotes,
    RetryMeetingTranscription { id: String },
    StartMeetingRecording { source: String },
    StopMeetingRecording,
    PauseMeetingRecording { paused: bool },
    /// What the live views open with: the recording, its lines and summary so far, the marks, the notes, and the window.
    GetMeetingLive,
    /// The floating window: the mode and the size that its page chose.
    SetMeetingWindow { mode: Option<meetings::settings::FloatingMode>, size: Option<meetings::floating::Size> },
    EditFloatingNotes { editing: bool },
    SetFloatingOpacity { opacity: u8 },
    SaveFloatingNotes { id: String, base: String, notes: String },
    ShowMeetingWindow,
    PreviewMeetingWindow,
    HideMeetingWindow,
    /// "Abrir": the panel comes forward and opens the meeting.
    OpenMeetingInApp { id: String },
    /// Opens the page where the person types the code of a plan's sign-in, in the default browser. Only the fixed addresses of the engine code open, never one from the request.
    OpenMeetingPlanPage { plan: meetings::settings::Plan },
    /// Opens the official install page of a built-in client in the default browser. The request names the client; the address is fixed in the app.
    OpenProxyInstallPage { client: String },
    /// Opens the release notes of every version on GitHub in the default browser. The address is fixed in the app.
    OpenReleasesPage,
    /// Lets the reads of the Keychain that run by themselves go on, after the setup guide said why. macOS may ask now.
    AllowKeychain,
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
    /// Asks each signed-in plan how much of it is left, unless it was asked less than a minute ago, and answers the plans.
    RefreshMeetingPlanUsage,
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
    /// until `Close`, and it listens for the words of `language` (`es` or `en`, the language of the text) from the first sound.
    /// `Finish` measures the reading, `Cancel` starts it over, and `Watch` is the progress with the words heard.
    GetMyMeetingVoice,
    /// The inputs that can record, listed without opening one.
    ListMyMeetingVoiceInputs,
    OpenMyMeetingVoice { device: Option<String>, language: Option<String> },
    /// Asks the system for the microphone, as the first use of Meetings does. Waits for the person's answer.
    AskMeetingMicrophone,
    FinishMyMeetingVoice,
    CloseMyMeetingVoice,
    WatchMyMeetingVoice,
    CancelMyMeetingVoice,
    DeleteMyMeetingVoice,
    /// "Palabras de tus reuniones": the list of words that help the model write what it hears, kept in the vault.
    GetMeetingGlossary,
    SaveMeetingGlossary { words: Vec<String> },
    /// Names a voice of one meeting. The same name on two voices makes them one.
    AssignMeetingSpeaker { meeting: String, voice: String, target: meetings::naming::Target },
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
            Self::GetScreenSharing => Access::Capability(Capability::Screen),
            // What sharing an application still needs: only a device that may use its applications asks.
            Self::GetAppMirrorStatus | Self::GetSmoothMirror => Access::Capability(Capability::UseApplications),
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
            Self::ListApplications | Self::GetAppIcon { .. } | Self::OpenApplication { .. } | Self::QuitApplication { .. } => {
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
            | Self::RequestAppMirrorAccess { .. }
            | Self::UseApplication { .. }
            | Self::GetAppMirrors
            | Self::EndAppMirror { .. }
            | Self::GetAppMirrorQuickStart
            | Self::SetAppMirrorQuickStart { .. }
            | Self::SetSmoothMirror { .. }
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
            // Only the person at this device opens a link, in the browser of this Mac.
            | Self::OpenLink { .. }
            // Only the person at this device chooses betas, or Stable, which also takes a beta back.
            | Self::SetUpdateChannel { .. }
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
            | Self::MailboxPaste { .. }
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
            | Self::GetMeetingSources
            | Self::RetryMeetingTranscription { .. }
            | Self::CreateMeetingNotes
            | Self::StartMeetingRecording { .. }
            | Self::StopMeetingRecording
            | Self::PauseMeetingRecording { .. }
            | Self::GetMeetingLive
            | Self::SetMeetingWindow { .. }
            | Self::EditFloatingNotes { .. }
            | Self::SetFloatingOpacity { .. }
            | Self::SaveFloatingNotes { .. }
            | Self::ShowMeetingWindow
            | Self::PreviewMeetingWindow
            | Self::HideMeetingWindow
            | Self::OpenMeetingInApp { .. }
            | Self::OpenMeetingPlanPage { .. }
            | Self::OpenProxyInstallPage { .. }
            | Self::OpenReleasesPage
            | Self::AllowKeychain
            | Self::OpenMeetingAudioSettings
            | Self::OpenMeetingPrivacySettings { .. }
            | Self::AnswerMeetingPrompt { .. }
            | Self::SaveMeetingsSettings { .. }
            | Self::SetMeetingEngine { .. }
            | Self::TestMeetingEngine { .. }
            | Self::StartMeetingPlanSignIn { .. }
            | Self::CancelMeetingPlanSignIn
            | Self::PollMeetingPlanSignIn
            | Self::RefreshMeetingPlanUsage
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
            | Self::FinishMyMeetingVoice
            | Self::CloseMyMeetingVoice
            | Self::WatchMyMeetingVoice
            | Self::CancelMyMeetingVoice
            | Self::DeleteMyMeetingVoice
            | Self::GetMeetingGlossary
            | Self::SaveMeetingGlossary { .. }
            | Self::AssignMeetingSpeaker { .. }
            | Self::NameMeetingSpeaker { .. }
            | Self::RejectMeetingName { .. }
            | Self::MaximizeAfterSetup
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
            | Self::GetAppMirrorStatus
            | Self::GetAppMirrors
            | Self::GetAppMirrorQuickStart
            | Self::GetSmoothMirror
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
            | Self::SetUpdateChannel { .. }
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
            | Self::RequestAppMirrorAccess { .. }
            | Self::UseApplication { .. }
            | Self::EndAppMirror { .. }
            | Self::SetAppMirrorQuickStart { .. }
            | Self::SetSmoothMirror { .. }
            | Self::OpenApplication { .. }
            | Self::QuitApplication { .. }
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
            | Self::OpenLink { .. }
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
            | Self::MailboxPaste { .. }
            | Self::MailboxCancel { .. }
            | Self::MailboxRetry { .. }
            | Self::MailboxRemove { .. }
            | Self::MailboxClear { .. }
            | Self::MailboxMarkRead { .. }
            | Self::MailboxReveal { .. }
            | Self::MailboxOpen { .. }
            | Self::MailboxSetFolder { .. }
            | Self::RetryMeetingTranscription { .. }
            | Self::CreateMeetingNotes
            | Self::StartMeetingRecording { .. }
            | Self::StopMeetingRecording
            | Self::PauseMeetingRecording { .. }
            | Self::GetMeetingLive
            | Self::SetMeetingWindow { .. }
            | Self::EditFloatingNotes { .. }
            | Self::SetFloatingOpacity { .. }
            | Self::SaveFloatingNotes { .. }
            | Self::ShowMeetingWindow
            | Self::PreviewMeetingWindow
            | Self::HideMeetingWindow
            | Self::OpenMeetingInApp { .. }
            | Self::OpenMeetingPlanPage { .. }
            | Self::OpenProxyInstallPage { .. }
            | Self::OpenReleasesPage
            | Self::AllowKeychain
            | Self::OpenMeetingAudioSettings
            | Self::OpenMeetingPrivacySettings { .. }
            | Self::AnswerMeetingPrompt { .. }
            | Self::SaveMeetingsSettings { .. }
            | Self::SetMeetingEngine { .. }
            | Self::TestMeetingEngine { .. }
            | Self::StartMeetingPlanSignIn { .. }
            | Self::CancelMeetingPlanSignIn
            | Self::PollMeetingPlanSignIn
            | Self::RefreshMeetingPlanUsage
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
            | Self::FinishMyMeetingVoice
            | Self::CloseMyMeetingVoice
            | Self::CancelMyMeetingVoice
            | Self::DeleteMyMeetingVoice
            | Self::SaveMeetingGlossary { .. }
            | Self::AssignMeetingSpeaker { .. }
            | Self::NameMeetingSpeaker { .. }
            | Self::RejectMeetingName { .. }
            // A device that reads a meeting reads its content, so the log keeps a line for each read.
            | Self::ListMeetings { .. }
            | Self::GetMeeting { .. }
            | Self::SearchMeetings { .. }
            | Self::MaximizeAfterSetup
            | Self::WindowReady => false,
            Self::MailboxPoll
            | Self::MailboxPollSecrets
            | Self::MailboxRead { .. }
            | Self::MailboxList { .. }
            | Self::GetMeetingsState
            | Self::GetMeetingSources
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
            Self::GetSystemLanguage | Self::GetViewer | Self::CopyText { .. } | Self::CopyMeetingText { .. } | Self::OpenLink { .. } | Self::WindowReady => true,
            Self::SetHubShare { .. } | Self::SetHubShares { .. } | Self::GetHubShares | Self::CheckHubPassThrough { .. } => false,
            Self::GetPreferences
            | Self::GetFirstRun
            | Self::MaximizeAfterSetup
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
            | Self::SetUpdateChannel { .. }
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
            | Self::GetAppMirrorStatus
            | Self::RequestAppMirrorAccess { .. }
            | Self::UseApplication { .. }
            | Self::GetAppMirrors
            | Self::EndAppMirror { .. }
            | Self::GetAppMirrorQuickStart
            | Self::SetAppMirrorQuickStart { .. }
            | Self::GetSmoothMirror
            | Self::SetSmoothMirror { .. }
            | Self::OpenApplication { .. }
            | Self::QuitApplication { .. }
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
            | Self::MailboxPaste { .. }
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
            | Self::GetMeetingSources
            | Self::RetryMeetingTranscription { .. }
            | Self::CreateMeetingNotes
            | Self::StartMeetingRecording { .. }
            | Self::StopMeetingRecording
            | Self::PauseMeetingRecording { .. }
            | Self::GetMeetingLive
            | Self::SetMeetingWindow { .. }
            | Self::EditFloatingNotes { .. }
            | Self::SetFloatingOpacity { .. }
            | Self::SaveFloatingNotes { .. }
            | Self::ShowMeetingWindow
            | Self::PreviewMeetingWindow
            | Self::HideMeetingWindow
            | Self::OpenMeetingInApp { .. }
            | Self::OpenMeetingPlanPage { .. }
            | Self::OpenProxyInstallPage { .. }
            | Self::OpenReleasesPage
            | Self::AllowKeychain
            | Self::OpenMeetingAudioSettings
            | Self::OpenMeetingPrivacySettings { .. }
            | Self::AnswerMeetingPrompt { .. }
            | Self::SaveMeetingsSettings { .. }
            | Self::SetMeetingEngine { .. }
            | Self::TestMeetingEngine { .. }
            | Self::StartMeetingPlanSignIn { .. }
            | Self::CancelMeetingPlanSignIn
            | Self::PollMeetingPlanSignIn
            | Self::RefreshMeetingPlanUsage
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
            | Self::FinishMyMeetingVoice
            | Self::CloseMyMeetingVoice
            | Self::WatchMyMeetingVoice
            | Self::CancelMyMeetingVoice
            | Self::DeleteMyMeetingVoice
            | Self::GetMeetingGlossary
            | Self::SaveMeetingGlossary { .. }
            | Self::AssignMeetingSpeaker { .. }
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
                | Self::UseApplication { .. }
                | Self::GetAppMirrors
                | Self::EndAppMirror { .. }
                | Self::GetAppMirrorQuickStart
                | Self::SetAppMirrorQuickStart { .. }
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
                | Self::MailboxPaste { .. }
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
                | Self::GetAppMirrorStatus
                | Self::GetSmoothMirror
                | Self::SetToolActive { .. }
                | Self::GetSession
                | Self::ListApplications
                | Self::GetAppIcon { .. }
                | Self::OpenApplication { .. }
                | Self::QuitApplication { .. }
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
    Preview,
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
        if label == meetings::floating::PREVIEW {
            return Ok(Self::Preview);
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
    Preview,
    Refuse,
}

/// What the floating window may ask: to start up, read the recording and its text, and run its own controls.
fn floating_may(request: &Request) -> bool {
    matches!(
        request,
        Request::WindowReady
            | Request::GetMeetingsState
            | Request::GetMeetingLive
            | Request::RetryMeetingTranscription { .. }
            | Request::PauseMeetingRecording { .. }
            | Request::StopMeetingRecording
            | Request::UpdateMeetingSummary { .. }
            | Request::RegenerateMeetingSummary { .. }
            | Request::ListMeetingModels { .. }
            | Request::SetMeetingWindow { .. }
            | Request::EditFloatingNotes { .. }
            | Request::SetFloatingOpacity { .. }
            | Request::SaveFloatingNotes { .. }
            | Request::HideMeetingWindow
            | Request::OpenMeetingInApp { .. }
            | Request::OpenMeetingAudioSettings
            | Request::OpenMeetingPrivacySettings { .. }
    ) || matches!(request, Request::UpdateMeeting { change, .. } if change.is_live())
}

fn plan(route: &Route, request: &Request) -> Plan {
    match route {
        Route::Local | Route::Device(_) if matches!(request,
            Request::EditFloatingNotes { .. } | Request::SetFloatingOpacity { .. } | Request::SaveFloatingNotes { .. }
        ) => Plan::Refuse,
        Route::Local => Plan::Here,
        Route::Floating if floating_may(request) => Plan::Here,
        Route::Floating => Plan::Refuse,
        Route::Preview => match request {
            Request::WindowReady => Plan::Here,
            Request::SetMeetingWindow { .. } | Request::HideMeetingWindow
            | Request::EditFloatingNotes { .. } | Request::SetFloatingOpacity { .. } => Plan::Preview,
            _ => Plan::Refuse,
        },
        Route::Device(_) if request.is_controller_side() || matches!(request, Request::MaximizeAfterSetup | Request::PreviewMeetingWindow | Request::AssignMeetingSpeaker { .. }) => Plan::Refuse,
        Route::Device(_) if request.runs_on_viewer() => Plan::Here,
        Route::Device(id) => Plan::Forward(id.clone()),
    }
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
        Plan::Preview => match parsed {
            Request::SetMeetingWindow { mode, size } => json(meetings::floating::set_layout(app, meetings::floating::PREVIEW, mode, size)),
            Request::EditFloatingNotes { editing } => meetings::floating::edit_notes(app, meetings::floating::PREVIEW, editing).await.map(|()| Value::Null),
            Request::SetFloatingOpacity { opacity } => meetings::floating::set_opacity(app, meetings::floating::PREVIEW, opacity).await.map(|()| Value::Null),
            Request::HideMeetingWindow => meetings::floating::close_preview(app).map(|()| Value::Null),
            _ => Err("notPermitted"),
        },
        Plan::Here => handle(app, Origin::Local, parsed).await,
        Plan::Forward(id) => forward(app, &id, request, parsed.may_wait_for_person()).await,
        Plan::Refuse => Err("notPermitted"),
    }
}

/// Once the panel is up, reads each saved provider key once, so a Keychain prompt shows while the
/// person is at this Mac and not when another device turns a server on. See `Providers::warm_up`.
#[cfg(unix)]
fn warm_provider_keys(app: &AppHandle) {
    if !crate::keychain_gate::is_open() {
        return;
    }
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
    // Every request belongs to exactly one feature, and a new `Request` variant fails to compile until it is listed here.
    match request {
        request @ (
            Request::CheckForUpdate
            | Request::OpenReleasesPage
            | Request::AllowKeychain
            | Request::CopyText { .. }
            | Request::OpenLink { .. }
            | Request::GetFirstRun
            | Request::MaximizeAfterSetup
            | Request::GetLoginLaunch
            | Request::GetPreferences
            | Request::GetSystemLanguage
            | Request::GetUpdateStatus
            | Request::GetViewer
            | Request::RestartToUpdate
            | Request::SetLanguage { .. }
            | Request::SetLoginLaunch { .. }
            | Request::SetSeenVersion { .. }
            | Request::SetTheme { .. }
            | Request::SetUpdateChannel { .. }
            | Request::WindowReady
        ) => settings::run(request, origin, app, controller).await,
        request @ (
            Request::ClearNotifications
            | Request::DismissNotificationRoute { .. }
            | Request::DismissNotifications { .. }
            | Request::GetNotificationPermission
            | Request::ListNotifications
            | Request::OpenNotificationSettings
            | Request::PlayNotificationSound { .. }
            | Request::RecordNotification { .. }
            | Request::RequestNotificationPermission
            | Request::SetNotificationPreferences { .. }
        ) => notifications::run(request, app, controller).await,
        request @ (
            Request::GetActivityAccessibility
            | Request::GetLidStatus
            | Request::GetStatuses
            | Request::ListCaffeinateProcesses
            | Request::RequestActivityAccessibility
            | Request::SaveCaffeinateSettings { .. }
            | Request::SetActivityAwake { .. }
            | Request::SetActivityRun { .. }
            | Request::SetHideWhileSharing { .. }
            | Request::SetLidMode { .. }
            | Request::SetPinnedTools { .. }
            | Request::SetQuickStart { .. }
            | Request::SetSchedule { .. }
            | Request::SetStartToolsOnLaunch { .. }
            | Request::SetToolActive { .. }
        ) => tools::run(request, origin, app, controller).await,
        request @ (
            Request::DetectProxyApps
            | Request::GetLinkStreams
            | Request::GetLostLaunches
            | Request::GetProxyLog
            | Request::GetProxyNetwork
            | Request::GetProxyPeers
            | Request::LaunchProxyApp { .. }
            | Request::OpenProxyInstallPage { .. }
            | Request::ReopenProxyApp { .. }
            | Request::SaveProxyApps { .. }
            | Request::SetProxyPort { .. }
            | Request::SetProxyRole { .. }
            | Request::SetRemotePower { .. }
        ) => proxy_ops::run(request, app, controller).await,
        request @ (
            Request::CheckPassThrough { .. }
            | Request::CopyProxyCommand { .. }
            | Request::DeleteProviderKey { .. }
            | Request::DeleteProviderServer { .. }
            | Request::GetProviderLog
            | Request::GetProviderServers
            | Request::GetProviderTemplates
            | Request::GetProxyCopies
            | Request::GetSharedProviders
            | Request::HasProviderKey { .. }
            | Request::LaunchWithProvider { .. }
            | Request::ListProviderModels { .. }
            | Request::PreviewProxyCommand { .. }
            | Request::RevokeProxyCopy { .. }
            | Request::SaveProviderServer { .. }
            | Request::SetProviderActive { .. }
            | Request::SetProviderKey { .. }
            | Request::SuggestProviderPort
            | Request::TestProvider { .. }
        ) => providers::run(request, origin, app, controller).await,
        request @ (
            Request::CheckDevice { .. }
            | Request::CheckHubPassThrough { .. }
            | Request::ClosePairing
            | Request::CutAllAccess
            | Request::DisableRemoteAccess
            | Request::DiscoverDevices
            | Request::DismissKeysWarning { .. }
            | Request::DropForgetDevice { .. }
            | Request::EnableRemoteAccess
            | Request::EnableScreenSharing
            | Request::ForgetDevice { .. }
            | Request::GetAppIcon { .. }
            | Request::GetCachedIcon { .. }
            | Request::GetDevices
            | Request::GetHubShares
            | Request::GetRemoteLog
            | Request::GetScreenSharing
            | Request::GetSession
            | Request::GetTailnetAddress
            | Request::GrantShell { .. }
            | Request::LeaveDevice
            | Request::ListApplications
            | Request::OpenApplication { .. }
            | Request::QuitApplication { .. }
            | Request::OpenFullDiskAccess
            | Request::OpenPairing { .. }
            | Request::OpenRemoteWindow { .. }
            | Request::OpenScreen { .. }
            | Request::GetAppMirrorStatus
            | Request::RequestAppMirrorAccess { .. }
            | Request::UseApplication { .. }
            | Request::GetAppMirrors
            | Request::EndAppMirror { .. }
            | Request::GetAppMirrorQuickStart
            | Request::SetAppMirrorQuickStart { .. }
            | Request::GetSmoothMirror
            | Request::SetSmoothMirror { .. }
            | Request::OpenScreenSharingSettings
            | Request::OpenSharingSettings
            | Request::OpenShell { .. }
            | Request::PairDevice { .. }
            | Request::RemoteCall { .. }
            | Request::RemovePeer { .. }
            | Request::RevokeShell { .. }
            | Request::SetHubShare { .. }
            | Request::SetHubShares { .. }
            | Request::SetPairingPermissions { .. }
            | Request::SetPeerPermissions { .. }
            | Request::SetPinnedApps { .. }
            | Request::ShellCommand { .. }
            | Request::UndoForgetDevice { .. }
        ) => device_ops::run(request, origin, app, controller).await,
        request @ (
            Request::BeginUpload { .. }
            | Request::CancelUpload { .. }
            | Request::ClearTransfers
            | Request::DeleteEntry { .. }
            | Request::FinishUpload { .. }
            | Request::GetFileShare
            | Request::GetTransfers
            | Request::GrantFiles { .. }
            | Request::ListFiles { .. }
            | Request::MakeFolder { .. }
            | Request::OpenRemoteFile { .. }
            | Request::PickFiles
            | Request::PickFolder
            | Request::PickSaveFile { .. }
            | Request::QueueDownload { .. }
            | Request::QueueUpload { .. }
            | Request::ReadFileChunk { .. }
            | Request::RenameEntry { .. }
            | Request::RevokeFiles { .. }
            | Request::StatFile { .. }
            | Request::StopTransfer { .. }
            | Request::WriteFileChunk { .. }
        ) => files::run(request, origin, app).await,
        request @ (
            Request::MailboxAbort { .. }
            | Request::MailboxAck { .. }
            | Request::MailboxBegin { .. }
            | Request::MailboxCancel { .. }
            | Request::MailboxCheck { .. }
            | Request::MailboxClear { .. }
            | Request::MailboxCopySecret { .. }
            | Request::MailboxFinish { .. }
            | Request::MailboxList { .. }
            | Request::MailboxMarkRead { .. }
            | Request::MailboxOpen { .. }
            | Request::MailboxPoll
            | Request::MailboxPollSecrets
            | Request::MailboxPut { .. }
            | Request::MailboxPutSecret { .. }
            | Request::MailboxRead { .. }
            | Request::MailboxRemove { .. }
            | Request::MailboxPaste { .. }
            | Request::MailboxRetry { .. }
            | Request::MailboxReveal { .. }
            | Request::MailboxSendPaths { .. }
            | Request::MailboxSendText { .. }
            | Request::MailboxSetFolder { .. }
            | Request::MailboxSummary
            | Request::MailboxWrite { .. }
        ) => mailbox::run(request, origin, app).await,
        request @ (
            Request::ActionCommandLine { .. }
            | Request::ClearSchedule { .. }
            | Request::CreateAction { .. }
            | Request::DeleteAction { .. }
            | Request::GetActionRun { .. }
            | Request::ListActions
            | Request::RunAction { .. }
            | Request::ScheduleAction { .. }
            | Request::StopActionRun { .. }
            | Request::TestActionCommand { .. }
            | Request::UpdateAction { .. }
        ) => actions::run(request, origin, app).await,
        request @ (
            Request::AnswerMeetingPrompt { .. }
            | Request::AskMeetingMicrophone
            | Request::CancelMeetingModel { .. }
            | Request::CancelMeetingPlanSignIn
            | Request::CancelMyMeetingVoice
            | Request::CloseMyMeetingVoice
            | Request::CopyMeeting { .. }
            | Request::CopyMeetingText { .. }
            | Request::CreateMeetingRecoveryPhrase
            | Request::DeleteMeeting { .. }
            | Request::DeleteMeetingModel { .. }
            | Request::DeleteMeetingVoice { .. }
            | Request::DeleteMyMeetingVoice
            | Request::DownloadMeetingModel { .. }
            | Request::ExportMeeting { .. }
            | Request::FinishMyMeetingVoice
            | Request::GetMeeting { .. }
            | Request::GetMeetingGlossary
            | Request::GetMeetingLive
            | Request::GetMeetingsState
            | Request::GetMyMeetingVoice
            | Request::HideMeetingWindow
            | Request::KeepOnlyMeetingSummary { .. }
            | Request::ListMeetingModels { .. }
            | Request::ListMeetingVoices
            | Request::ListMeetings { .. }
            | Request::ListMyMeetingVoiceInputs
            | Request::LockMeetings
            | Request::AssignMeetingSpeaker { .. }
            | Request::NameMeetingSpeaker { .. }
            | Request::OpenMeetingAudioSettings
            | Request::OpenMeetingInApp { .. }
            | Request::OpenMeetingPlanPage { .. }
            | Request::OpenMeetingPrivacySettings { .. }
            | Request::OpenMyMeetingVoice { .. }
            | Request::PauseMeetingModel { .. }
            | Request::PauseMeetingRecording { .. }
            | Request::PollMeetingPlanSignIn
            | Request::RefreshMeetingPlanUsage
            | Request::RecoverMeetings { .. }
            | Request::RegenerateMeetingSummary { .. }
            | Request::RejectMeetingName { .. }
            | Request::RenameMeetingVoice { .. }
            | Request::SaveMeetingFolders { .. }
            | Request::SaveMeetingGlossary { .. }
            | Request::SaveMeetingsSettings { .. }
            | Request::SearchMeetings { .. }
            | Request::SetMeetingEngine { .. }
            | Request::SetMeetingWindow { .. }
            | Request::EditFloatingNotes { .. }
            | Request::SetFloatingOpacity { .. }
            | Request::SaveFloatingNotes { .. }
            | Request::ShowMeetingWindow
            | Request::PreviewMeetingWindow
            | Request::SignOutMeetingPlan { .. }
            | Request::StartMeetingPlanSignIn { .. }
            | Request::GetMeetingSources
            | Request::RetryMeetingTranscription { .. }
            | Request::CreateMeetingNotes
            | Request::StartMeetingRecording { .. }
            | Request::StopMeetingRecording
            | Request::TestMeetingEngine { .. }
            | Request::UnlockMeetings
            | Request::UpdateMeeting { .. }
            | Request::UpdateMeetingSummary { .. }
            | Request::WatchMyMeetingVoice
        ) => meeting_ops::run(request, origin, app, controller).await,
    }
}

#[cfg(test)]
mod tests;
