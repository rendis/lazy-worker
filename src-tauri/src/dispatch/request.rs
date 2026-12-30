//! Wire request definitions shared by local windows, the floating window, and paired peers.

use super::{HubShare, HubShares, ProviderServer};
use crate::{
    caffeinate::CaffeinateSettings,
    capabilities::Level,
    devices::{FilesMode, FilesScope},
    inbox,
    lid::LidMode,
    meetings,
    preferences::{ActivityAwake, Language, NotificationMode, Schedule, SoundName, Theme},
    proxy::{ProxyApp, Role},
    run_for::RunFor,
    whiteboard,
    ToolId,
};
use serde::Deserialize;
use serde_json::Value;

/// A permission of Meetings that has a place in System Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MeetingPermission {
    Microphone,
    ScreenRecording,
}

/// What can still open while Lazy Worker hides from a capture.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SharingException {
    Launcher,
    Boards,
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
    /// Whether this device installs an update by itself when nobody needs it. Only the person at this device chooses it.
    SetAutoUpdate { enabled: bool },
    /// When a mirrored application window opened on this device closes by itself after going unused.
    SetMirrorAutoClose { mode: crate::preferences::MirrorAutoClose },
    SetLanguage { language: Language },
    SetTheme { theme: Theme },
    /// How long Activity runs. Process mode takes a PID: another device cannot list the programs here, as in Caffeinate.
    SetActivityRun { run: RunFor },
    SetActivityAwake { awake: ActivityAwake },
    SetSchedule { schedule: Schedule },
    SetQuickStart { tool: ToolId, include: bool },
    SetStartToolsOnLaunch { enabled: bool },
    SetHideWhileSharing { enabled: bool },
    /// What still opens while Lazy Worker hides from a capture.
    SetSharingException { what: SharingException, enabled: bool },
    SetSeenVersion { version: Option<String> },
    SetPinnedTools { tools: Vec<ToolId> },
    SaveCaffeinateSettings { settings: CaffeinateSettings },
    SetProxyRole { role: Role },
    SetProxyPort { port: u16 },
    /// Whether a device with Control may turn this Mac's Pass-through and provider servers on or off.
    SetRemotePower { allowed: bool },
    SetToolActive { tool: ToolId, active: bool },
    /// Turns Keep awake on for this many seconds, once. The saved settings stay as they are.
    StartCaffeinateFor { seconds: u32 },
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
    PairDevice {
        user: String,
        host: String,
        port: Option<u16>,
        code: String,
        /// The id of a device that no other one can dial, so it dials this one (`remote::pair_held`).
        #[serde(default)]
        dials: Option<String>,
    },
    /// Lets a device that this one just paired with control it too, with the level chosen here and no second code
    /// (`remote::pair_back`). Only the person here sends it.
    PairBack { id: String, level: Level },
    /// Asks for the public key of this device, right after the sender proved its code.
    GetPairBackKey,
    /// Says where the sender is, so this device can control it. The sender already let this one in.
    AcceptPairBack { offer: crate::remote::pair_back::Offer },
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
    /// Adds the SSH client of the system, on one that can come without it (Windows).
    InstallSshClient,
    OpenSharingSettings,
    /// Whether Screen Sharing is on, and whether it lets this user in. A paired device with Control reads it.
    GetScreenSharing,
    /// Turns on Screen Sharing with one administrator prompt. Only the person at this device does it.
    EnableScreenSharing,
    DisableScreenSharing,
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
    /// How many displays that earlier versions made for shared applications macOS still keeps. Only the person at this
    /// device reads it.
    GetOldDisplays,
    /// Takes those displays out of macOS with one administrator prompt. Only the person at this device does it.
    ForgetOldDisplays,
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
    /// What a report of a problem would carry about the app: the journal in the words of a report. The person reads it first.
    GetReportRecord,
    /// Opens a new issue of the project in the browser, filled in. With `record` it carries the journal. The person sends it there.
    /// It answers whether they have to paste the rest, which is then on the clipboard.
    OpenReport { kind: crate::journal::report::Kind, text: String, record: bool },
    /// Copies the same report as text, for whoever sends it in another way.
    CopyReport { kind: crate::journal::report::Kind, text: String, record: bool },
    /// An error of the page of this window: its type and its place in our scripts, never its text.
    RecordPageFault { error: crate::journal::page::Fault, script: String, line: u32, column: u32 },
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
    /// Opens the Local Network pane of System Settings, where the person allows this app to find their devices. Only the person at this device does it.
    OpenLocalNetworkSettings,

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
    /// Goes back to a recording that waits on hold; the one that runs waits instead.
    ResumeMeetingRecording { id: String },
    /// What the live views open with: the recording, its lines and summary so far, the marks, the notes, and the window.
    GetMeetingLive,
    /// The floating window: the size that its page chose.
    SetMeetingWindow { size: Option<meetings::floating::Size> },
    /// The floating panel opens its ⋯ menu in a window of its own at the button (`anchor`, points of the panel's page).
    OpenFloatingMenu { anchor: meetings::floating::Anchor, state: meetings::floating::MenuState },
    /// The panel sends what its open menu shows again.
    UpdateFloatingMenu { state: meetings::floating::MenuState },
    /// The panel or the menu closes the menu; `escape` gives the focus back to the ⋯ button.
    CloseFloatingMenu { #[serde(default)] escape: bool },
    /// The menu window reads what it shows.
    GetFloatingMenu,
    /// The menu window measured itself: it stands at the button and shows.
    FitFloatingMenu { width: f64, height: f64 },
    /// The card of a call question reads what it asks.
    GetMeetingCard,
    /// The card measured itself: its window takes that size and shows.
    FitMeetingCard { width: f64, height: f64 },
    /// A choice in the menu window, which the panel carries out.
    FloatingMenuAction { action: meetings::floating::MenuAction },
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
    /// Turns the correction of the text during the meeting on or off. The settings and the floating panel use it.
    SetMeetingLiveFormat { on: bool },
    /// Turns on or off that a meeting puts its type, tags and folder in place by itself when it ends.
    SetMeetingAutoOrganize { on: bool },
    /// What the person does to the types and the tags, or to what the classification proposed or did for one meeting.
    OrganizeMeetings { op: meetings::organize::Op },
    /// The types and the tags of the library, with how many meetings carry each.
    GetMeetingOrganization,
    /// The steps of "Reorganizar": estimate, propose, approve, take back.
    ReorganizeMeetings { step: meetings::organize::reorganize::Step },
    /// Changes the speech model of the recording that runs, when both are on this device. Audio goes on being captured while
    /// the other model loads. It does not change the saved setting. The settings and the floating panel use it.
    SetMeetingSpeechModel { engine: meetings::settings::TranscriptionEngine },
    /// Checks that the engine of a job answers before a meeting needs it.
    TestMeetingEngine { role: meetings::settings::Role },
    /// The models that a plan (`plan`) or a provider server (`server`) lists for the account, with the efforts each takes.
    ListMeetingModels { plan: Option<meetings::settings::Plan>, server: Option<String> },
    /// What is left on the account of a provider server of Meetings (OpenRouter's credits and free requests).
    GetMeetingBalance { server: String },
    /// "Regenerar resumen": the final summary of a finished meeting again, with the saved Resumen profile where a field is
    /// left out. The summary that the person edited stays.
    RegenerateMeetingSummary { id: String, engine: Option<meetings::settings::Engine>, model: Option<String>, effort: Option<meetings::settings::Effort> },
    /// "Guardarlo como prueba": a summary of a finished meeting with another engine, model or effort, kept beside the summary
    /// of the meeting until the person keeps it (`KeepMeetingTrial`) or drops it. It never replaces anything by itself.
    TryMeetingSummary { id: String, engine: Option<meetings::settings::Engine>, model: Option<String>, effort: Option<meetings::settings::Effort> },
    /// The trial summary of a meeting, while it is written and once it is ready; `null` when there is none.
    GetMeetingTrial { id: String },
    /// "Usar este": the trial summary becomes the summary of the meeting.
    KeepMeetingTrial { id: String },
    /// "Descartar": the trial summary goes.
    DropMeetingTrial { id: String },
    /// "Procesar de nuevo": runs everything that the app does after a meeting ends once more: the final summary now, and later
    /// the type, tags, folder and title. `engine`, `model` and `effort` choose the profile of this run only (the saved Resumen
    /// profile where a field is left out); the settings never change. `summary`, `classify` and `title` false leave the summary,
    /// the type, tags and folder, or the title proposal as they are (all true when left out). A meeting that still records is
    /// refused, and so is a run with neither the summary nor the classification.
    ProcessMeetingAgain {
        id: String,
        engine: Option<meetings::settings::Engine>,
        model: Option<String>,
        effort: Option<meetings::settings::Effort>,
        summary: Option<bool>,
        classify: Option<bool>,
        title: Option<bool>,
    },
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
    /// Makes a second document of what comes from a line on, and answers its id.
    SplitMeeting { id: String, segment: u64 },
    /// Puts another document into this one, at the time it happened. The other one goes.
    JoinMeetings { id: String, other: String },
    /// Replaces the user's tree of folders. A folder that goes takes its meetings back to Recientes.
    SaveMeetingFolders { folders: Vec<meetings::model::Folder> },
    /// Puts a meeting as text on the pasteboard, marked so that clipboard managers keep it out of their history.
    /// `part` came later: a request without it copies the summary.
    CopyMeeting {
        id: String,
        language: meetings::export::Language,
        #[serde(default)]
        part: meetings::export::Part,
    },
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
    /// `test` is "Try the microphone": the same window and the same microphone, but nothing is ever measured or kept, so it
    /// needs no open vault (nothing of the vault is read or written).
    OpenMyMeetingVoice { device: Option<String>, language: Option<String>, #[serde(default)] test: bool },
    /// Asks the system for the microphone, as the first use of Meetings does. Waits for the person's answer.
    AskMeetingMicrophone,
    /// Makes the system ask for recording the audio of other programs now, from a session that hears nothing. Waits for
    /// the person's answer. macOS reports nothing about this permission, so it answers nothing either.
    AskMeetingSystemAudio,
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

    // Global quick launcher (`src-tauri/src/launcher.rs`). Local-only: only the person at this device uses it.
    /// Live snapshot of local tools, AI apps, providers, actions, devices, and cached remote apps/actions.
    GetLauncherSnapshot,
    /// Current registration and OS conflict status for the launcher shortcut and recommended presets.
    GetLauncherStatus,
    GetWhiteboardStatus,
    /// Triggers a non-blocking refresh of online paired devices and installed AI clients.
    RefreshLauncher,
    /// Opens the global launcher window.
    OpenLauncher,
    /// Hides the global launcher window, optionally returning keyboard focus to the previous app.
    HideLauncher { #[serde(default)] restore_focus: bool },
    /// Resizes the launcher window height to fit its rendered list while keeping its top edge fixed.
    ResizeLauncher { height: f64 },
    /// Brings the main Lazy Worker panel forward and navigates to `route`.
    OpenInApp { route: String },
    /// Changes the global shortcut that opens the launcher.
    SetLauncherShortcut { shortcut: crate::platform::Shortcut },
    SetWhiteboardShortcut { shortcut: crate::platform::Shortcut },
    /// Starts all tools marked for Quick start.
    StartSelectedTools,
    /// Stops all tools marked for Quick start that are currently running.
    StopSelectedTools,

    // Whiteboard (`src-tauri/src/whiteboard`). Local-only: single-person desktop workspace.
    GetWhiteboardState,
    StartWhiteboardScreen,
    OpenWhiteboardBoard {
        #[serde(default = "default_true")]
        floating: bool,
        #[serde(default)]
        board_id: Option<String>,
    },
    SwitchWhiteboardSurface { surface: whiteboard::Surface },
    ToggleWhiteboardBoardExpanded,
    SetWhiteboardScreenMode { mode: whiteboard::ScreenMode },
    ToggleWhiteboardContentHidden,
    ToggleWhiteboardToolbarHidden,
    BeginWhiteboardRegion,
    ConfirmWhiteboardRegion { rect: whiteboard::Rect },
    CancelWhiteboardRegion,
    SetWhiteboardScopeFull,
    SetWhiteboardStrokeActive { owner: Option<whiteboard::StrokeOwner> },
    SetWhiteboardDisplayMarks { display_id: String, has_marks: bool },
    ReassignWhiteboardDisplay {
        from_display: String,
        to_display: String,
        transfer: Option<u64>,
        marks: Option<String>,
    },
    FinishWhiteboardScreen,
    FinishWhiteboardAll,
    ReplyWhiteboardQuit { serial: u32, saved: bool },
    // Whiteboard encrypted local library (`src-tauri/src/whiteboard/storage`). Local-only.
    ListWhiteboardLibrary {
        #[serde(default)]
        automatic: bool,
    },
    SearchWhiteboardTitles { query: String },
    CreateWhiteboardFolder {
        name: String,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        parent_id: Option<String>,
    },
    MoveWhiteboardFolder {
        id: String,
        #[serde(default)]
        parent_id: Option<String>,
    },
    RenameWhiteboardFolder {
        id: String,
        name: String,
        #[serde(default)]
        color: Option<String>,
    },
    DeleteWhiteboardFolder { id: String },
    CreateWhiteboardBoard {
        title: String,
        #[serde(default)]
        paper: Option<serde_json::Value>,
        #[serde(default)]
        folder_id: Option<String>,
    },
    OpenWhiteboardBoardRecord { id: String },
    SaveWhiteboardBoard {
        id: String,
        #[serde(default)]
        expected_revision: Option<u64>,
        document: serde_json::Value,
    },
    UpdateWhiteboardBoardMeta {
        id: String,
        #[serde(default)]
        title: Option<String>,
        #[serde(default, deserialize_with = "deserialize_double_option")]
        folder_id: Option<Option<String>>,
        #[serde(default)]
        favorite: Option<bool>,
    },
    DeleteWhiteboardBoard { id: String },
    StoreWhiteboardAsset { data_base64: String },
    ImportWhiteboardFile {
        data_base64: String,
        #[serde(default)]
        folder_id: Option<String>,
    },
    StoreWhiteboardScreenAsset { data_base64: String },
    RecognizeWhiteboardInk { width: u32, height: u32, pixels_base64: String },
    ShareWhiteboardImage { png_base64: String },
    CopyWhiteboardImage { png_base64: String },
    CaptureWhiteboardScreen {
        #[serde(default)]
        rect: Option<whiteboard::Rect>,
    },
    SaveWhiteboardPng {
        png_base64: String,
        suggested_name: String,
    },
    SaveWhiteboardExportFile {
        id: String,
        suggested_name: String,
    },
    RequestWhiteboardScreenCapture {
        scope: String,
    },
    RequestWhiteboardScreenAction {
        action: String,
    },
    SetWhiteboardOverlayUi {
        can_undo: bool,
        can_redo: bool,
        narration_active: bool,
        #[serde(default)]
        active_tool: Option<String>,
        #[serde(default)]
        last_ink: Option<String>,
    },
    ResizeWhiteboardControls {
        width: f64,
        height: f64,
        direction: Option<whiteboard::host::ControlsDirection>,
        /// The center of each button of the bar, from its left edge. The panel of a tool opens at its button.
        #[serde(default)]
        anchors: Option<std::collections::BTreeMap<String, f64>>,
    },
    SetWhiteboardCtrlHints {
        active: bool,
    },
    FetchWhiteboardImage { url: String },
    ReadWhiteboardGallery,
    WriteWhiteboardGallery { json: String },
    SaveWhiteboardPreview {
        id: String,
        png_base64: String,
    },
}

fn default_true() -> bool {
    true
}

/// Preserves the distinction between an omitted field (`None`) and an explicit `null` (`Some(None)`),
/// required when clearing a board's `folderId` to move it back to root.
fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod whiteboard_request_tests {
    use super::Request;

    #[test]
    fn update_whiteboard_board_meta_distinguishes_null_from_omitted_folder_id() {
        let to_root: Request = serde_json::from_str(
            r#"{"command":"updateWhiteboardBoardMeta","args":{"id":"b1","folderId":null}}"#,
        )
        .expect("explicit null folderId deserializes");
        match to_root {
            Request::UpdateWhiteboardBoardMeta { folder_id, .. } => assert_eq!(folder_id, Some(None)),
            _ => panic!("expected UpdateWhiteboardBoardMeta"),
        }

        let omitted: Request = serde_json::from_str(
            r#"{"command":"updateWhiteboardBoardMeta","args":{"id":"b1","favorite":true}}"#,
        )
        .expect("omitted folderId deserializes");
        match omitted {
            Request::UpdateWhiteboardBoardMeta { folder_id, favorite, .. } => {
                assert_eq!(folder_id, None);
                assert_eq!(favorite, Some(true));
            }
            _ => panic!("expected UpdateWhiteboardBoardMeta"),
        }

        let to_folder: Request = serde_json::from_str(
            r#"{"command":"updateWhiteboardBoardMeta","args":{"id":"b1","folderId":"f1"}}"#,
        )
        .expect("string folderId deserializes");
        match to_folder {
            Request::UpdateWhiteboardBoardMeta { folder_id, .. } => {
                assert_eq!(folder_id, Some(Some("f1".to_owned())));
            }
            _ => panic!("expected UpdateWhiteboardBoardMeta"),
        }
    }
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

