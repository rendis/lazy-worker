//! Explicit access, read-only, viewer-routing, and remote-call declarations for every Request.

use super::{Access, Request};
use crate::{
    capabilities::Capability,
    lid::LidMode,
    preferences::Preferences,
    proxy,
    ToolId,
};

impl Request {
    /// The access this request needs. There is no default arm: a new request must declare its access.
    pub(super) fn access(&self, preferences: &Preferences) -> Access {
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
            | Self::SetSharingException { .. }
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
            // The device that just proved a code here offers control of itself. It gains nothing: `pair_back` checks the rest.
            Self::GetPairBackKey | Self::AcceptPairBack { .. } => Access::Paired,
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
            Self::SetToolActive { tool: ToolId::Activity | ToolId::Caffeinate, .. } | Self::StartCaffeinateFor { .. } => Access::Capability(Capability::Awake),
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
            | Self::PairBack { .. }
            | Self::ForgetDevice { .. }
            | Self::UndoForgetDevice { .. }
            | Self::DropForgetDevice { .. }
            | Self::CutAllAccess
            | Self::DisableRemoteAccess
            | Self::EnableRemoteAccess
            | Self::InstallSshClient
            | Self::OpenSharingSettings
            | Self::EnableScreenSharing
            | Self::DisableScreenSharing
            | Self::OpenScreenSharingSettings
            | Self::OpenFullDiskAccess
            | Self::OpenScreen { .. }
            | Self::GetOldDisplays
            | Self::ForgetOldDisplays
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
            // Only the person at this device decides whether it restarts by itself to update.
            | Self::SetAutoUpdate { .. }
            // Only the person at this device chooses whether unused remote app windows close automatically here.
            | Self::SetMirrorAutoClose { .. }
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
            | Self::OpenLocalNetworkSettings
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
            | Self::ResumeMeetingRecording { .. }
            | Self::GetMeetingLive
            | Self::SetMeetingWindow { .. }
            | Self::OpenFloatingMenu { .. }
            | Self::UpdateFloatingMenu { .. }
            | Self::CloseFloatingMenu { .. }
            | Self::GetMeetingCard
            | Self::FitMeetingCard { .. }
            | Self::GetFloatingMenu
            | Self::FitFloatingMenu { .. }
            | Self::FloatingMenuAction { .. }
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
            | Self::SetMeetingLiveFormat { .. }
            | Self::SetMeetingAutoOrganize { .. }
            | Self::OrganizeMeetings { .. }
            | Self::ReorganizeMeetings { .. }
            | Self::GetMeetingOrganization
            | Self::TestMeetingEngine { .. }
            | Self::StartMeetingPlanSignIn { .. }
            | Self::CancelMeetingPlanSignIn
            | Self::PollMeetingPlanSignIn
            | Self::RefreshMeetingPlanUsage
            | Self::ConnectMeetingClaude
            | Self::CheckMeetingClaude
            | Self::SignOutMeetingPlan { .. }
            | Self::UpdateMeetingSummary { .. }
            | Self::RegenerateMeetingSummary { .. }
            | Self::TryMeetingSummary { .. }
            | Self::GetMeetingTrial { .. }
            | Self::KeepMeetingTrial { .. }
            | Self::DropMeetingTrial { .. }
            | Self::ProcessMeetingAgain { .. }
            | Self::ListMeetingModels { .. }
            | Self::GetMeetingBalance { .. }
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
            | Self::SplitMeeting { .. }
            | Self::JoinMeetings { .. }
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
            | Self::AskMeetingSystemAudio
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
            | Self::RequestActivityAccessibility
            | Self::GetLauncherSnapshot
            | Self::GetLauncherStatus
            | Self::GetWhiteboardStatus
            | Self::RefreshLauncher
            | Self::OpenLauncher
            | Self::HideLauncher { .. }
            | Self::ResizeLauncher { .. }
            | Self::OpenInApp { .. }
            | Self::SetLauncherShortcut { .. }
            | Self::SetWhiteboardShortcut { .. }
            | Self::StartSelectedTools
            | Self::StopSelectedTools
            | Self::GetWhiteboardState
            | Self::StartWhiteboardScreen
            | Self::OpenWhiteboardBoard { .. }
            | Self::SwitchWhiteboardSurface { .. }
            | Self::ToggleWhiteboardBoardExpanded
            | Self::SetWhiteboardScreenMode { .. }
            | Self::ToggleWhiteboardContentHidden
            | Self::ToggleWhiteboardToolbarHidden
            | Self::BeginWhiteboardRegion
            | Self::ConfirmWhiteboardRegion { .. }
            | Self::CancelWhiteboardRegion
            | Self::SetWhiteboardScopeFull
            | Self::SetWhiteboardStrokeActive { .. }
            | Self::SetWhiteboardDisplayMarks { .. }
            | Self::ReassignWhiteboardDisplay { .. }
            | Self::FinishWhiteboardScreen
            | Self::FinishWhiteboardAll
            | Self::ReplyWhiteboardQuit { .. }
            | Self::FetchWhiteboardImage { .. }
            | Self::ReadWhiteboardGallery
            | Self::ListWhiteboardLibrary { .. }
            | Self::SearchWhiteboardTitles { .. }
            | Self::CreateWhiteboardFolder { .. }
            | Self::MoveWhiteboardFolder { .. }
            | Self::RenameWhiteboardFolder { .. }
            | Self::DeleteWhiteboardFolder { .. }
            | Self::CreateWhiteboardBoard { .. }
            | Self::OpenWhiteboardBoardRecord { .. }
            | Self::SaveWhiteboardBoard { .. }
            | Self::UpdateWhiteboardBoardMeta { .. }
            | Self::DeleteWhiteboardBoard { .. }
            | Self::StoreWhiteboardAsset { .. }
            | Self::ImportWhiteboardFile { .. }
            | Self::StoreWhiteboardScreenAsset { .. }
            | Self::RecognizeWhiteboardInk { .. }
            | Self::ShareWhiteboardImage { .. }
            | Self::CopyWhiteboardImage { .. }
            | Self::CaptureWhiteboardScreen { .. }
            | Self::SaveWhiteboardPng { .. }
            | Self::SaveWhiteboardExportFile { .. }
            | Self::RequestWhiteboardScreenCapture { .. }
            | Self::RequestWhiteboardScreenAction { .. }
            | Self::SetWhiteboardOverlayUi { .. }
            | Self::ResizeWhiteboardControls { .. }
            | Self::SetWhiteboardCtrlHints { .. }
            | Self::WriteWhiteboardGallery { .. }
            | Self::SaveWhiteboardPreview { .. } => Access::LocalOnly,
            Self::GetReportRecord | Self::OpenReport { .. } | Self::CopyReport { .. } | Self::RecordPageFault { .. } => Access::LocalOnly,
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
            | Self::GetOldDisplays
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
            | Self::GetPairBackKey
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
            | Self::SetAutoUpdate { .. }
            | Self::SetMirrorAutoClose { .. }
            | Self::SetLanguage { .. }
            | Self::SetTheme { .. }
            | Self::SetActivityRun { .. }
            | Self::SetActivityAwake { .. }
            | Self::SetSchedule { .. }
            | Self::SetQuickStart { .. }
            | Self::SetStartToolsOnLaunch { .. }
            | Self::SetHideWhileSharing { .. }
            | Self::SetSharingException { .. }
            | Self::SetSeenVersion { .. }
            | Self::SetPinnedTools { .. }
            | Self::SaveCaffeinateSettings { .. }
            | Self::SetProxyRole { .. }
            | Self::SetProxyPort { .. }
            | Self::SetRemotePower { .. }
            | Self::SetToolActive { .. }
            | Self::StartCaffeinateFor { .. }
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
            | Self::PairBack { .. }
            | Self::ForgetDevice { .. }
            | Self::UndoForgetDevice { .. }
            | Self::DropForgetDevice { .. }
            | Self::LeaveDevice
            | Self::AcceptPairBack { .. }
            | Self::CutAllAccess
            | Self::DisableRemoteAccess
            | Self::EnableRemoteAccess
            | Self::InstallSshClient
            | Self::OpenSharingSettings
            | Self::EnableScreenSharing
            | Self::DisableScreenSharing
            | Self::OpenScreenSharingSettings
            | Self::OpenFullDiskAccess
            | Self::OpenScreen { .. }
            | Self::ForgetOldDisplays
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
            | Self::OpenLocalNetworkSettings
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
            | Self::ResumeMeetingRecording { .. }
            | Self::GetMeetingLive
            | Self::SetMeetingWindow { .. }
            | Self::OpenFloatingMenu { .. }
            | Self::UpdateFloatingMenu { .. }
            | Self::CloseFloatingMenu { .. }
            | Self::GetMeetingCard
            | Self::FitMeetingCard { .. }
            | Self::GetFloatingMenu
            | Self::FitFloatingMenu { .. }
            | Self::FloatingMenuAction { .. }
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
            | Self::SetMeetingLiveFormat { .. }
            | Self::SetMeetingAutoOrganize { .. }
            | Self::OrganizeMeetings { .. }
            | Self::ReorganizeMeetings { .. }
            | Self::TestMeetingEngine { .. }
            | Self::StartMeetingPlanSignIn { .. }
            | Self::CancelMeetingPlanSignIn
            | Self::PollMeetingPlanSignIn
            | Self::RefreshMeetingPlanUsage
            | Self::ConnectMeetingClaude
            | Self::CheckMeetingClaude
            | Self::SignOutMeetingPlan { .. }
            | Self::UpdateMeetingSummary { .. }
            | Self::RegenerateMeetingSummary { .. }
            | Self::TryMeetingSummary { .. }
            | Self::GetMeetingTrial { .. }
            | Self::KeepMeetingTrial { .. }
            | Self::DropMeetingTrial { .. }
            | Self::ProcessMeetingAgain { .. }
            | Self::ListMeetingModels { .. }
            | Self::GetMeetingBalance { .. }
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
            | Self::SplitMeeting { .. }
            | Self::JoinMeetings { .. }
            | Self::SaveMeetingFolders { .. }
            | Self::CopyMeeting { .. }
            | Self::ExportMeeting { .. }
            | Self::RenameMeetingVoice { .. }
            | Self::DeleteMeetingVoice { .. }
            | Self::OpenMyMeetingVoice { .. }
            | Self::AskMeetingMicrophone
            | Self::AskMeetingSystemAudio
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
            | Self::RefreshLauncher
            | Self::OpenLauncher
            | Self::HideLauncher { .. }
            | Self::ResizeLauncher { .. }
            | Self::OpenInApp { .. }
            | Self::SetLauncherShortcut { .. }
            | Self::SetWhiteboardShortcut { .. }
            | Self::StartSelectedTools
            | Self::StopSelectedTools
            | Self::StartWhiteboardScreen
            | Self::OpenWhiteboardBoard { .. }
            | Self::SwitchWhiteboardSurface { .. }
            | Self::ToggleWhiteboardBoardExpanded
            | Self::SetWhiteboardScreenMode { .. }
            | Self::ToggleWhiteboardContentHidden
            | Self::ToggleWhiteboardToolbarHidden
            | Self::BeginWhiteboardRegion
            | Self::ConfirmWhiteboardRegion { .. }
            | Self::CancelWhiteboardRegion
            | Self::SetWhiteboardScopeFull
            | Self::SetWhiteboardStrokeActive { .. }
            | Self::SetWhiteboardDisplayMarks { .. }
            | Self::ReassignWhiteboardDisplay { .. }
            | Self::FinishWhiteboardScreen
            | Self::FinishWhiteboardAll
            | Self::ReplyWhiteboardQuit { .. }
            | Self::CreateWhiteboardFolder { .. }
            | Self::MoveWhiteboardFolder { .. }
            | Self::RenameWhiteboardFolder { .. }
            | Self::DeleteWhiteboardFolder { .. }
            | Self::CreateWhiteboardBoard { .. }
            | Self::OpenWhiteboardBoardRecord { .. }
            | Self::SaveWhiteboardBoard { .. }
            | Self::UpdateWhiteboardBoardMeta { .. }
            | Self::DeleteWhiteboardBoard { .. }
            | Self::StoreWhiteboardAsset { .. }
            | Self::ImportWhiteboardFile { .. }
            | Self::StoreWhiteboardScreenAsset { .. }
            | Self::RecognizeWhiteboardInk { .. }
            | Self::ShareWhiteboardImage { .. }
            | Self::CopyWhiteboardImage { .. }
            | Self::CaptureWhiteboardScreen { .. }
            | Self::SaveWhiteboardPng { .. }
            | Self::SaveWhiteboardExportFile { .. }
            | Self::RequestWhiteboardScreenCapture { .. }
            | Self::RequestWhiteboardScreenAction { .. }
            | Self::SetWhiteboardOverlayUi { .. }
            | Self::ResizeWhiteboardControls { .. }
            | Self::OpenReport { .. }
            | Self::CopyReport { .. }
            | Self::RecordPageFault { .. }
            | Self::SetWhiteboardCtrlHints { .. }
            | Self::WriteWhiteboardGallery { .. }
            | Self::SaveWhiteboardPreview { .. }
            | Self::WindowReady => false,
            Self::GetLauncherSnapshot
            | Self::GetLauncherStatus
            | Self::GetWhiteboardStatus
            | Self::GetWhiteboardState
            | Self::FetchWhiteboardImage { .. }
            | Self::ReadWhiteboardGallery
            | Self::ListWhiteboardLibrary { .. }
            | Self::SearchWhiteboardTitles { .. }
            | Self::MailboxPoll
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
            | Self::GetMeetingOrganization
            | Self::MailboxSummary
            | Self::GetReportRecord => true,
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
            Self::GetSystemLanguage | Self::GetViewer | Self::CopyText { .. } | Self::CopyMeetingText { .. } | Self::OpenLink { .. } | Self::WindowReady | Self::RecordPageFault { .. } => true,
            Self::SetHubShare { .. } | Self::SetHubShares { .. } | Self::GetHubShares | Self::CheckHubPassThrough { .. } => false,
            Self::GetReportRecord | Self::OpenReport { .. } | Self::CopyReport { .. } => false,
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
            | Self::SetAutoUpdate { .. }
            | Self::SetMirrorAutoClose { .. }
            | Self::SetLanguage { .. }
            | Self::SetTheme { .. }
            | Self::SetActivityRun { .. }
            | Self::SetActivityAwake { .. }
            | Self::SetSchedule { .. }
            | Self::SetQuickStart { .. }
            | Self::SetStartToolsOnLaunch { .. }
            | Self::SetHideWhileSharing { .. }
            | Self::SetSharingException { .. }
            | Self::SetSeenVersion { .. }
            | Self::SetPinnedTools { .. }
            | Self::SaveCaffeinateSettings { .. }
            | Self::SetProxyRole { .. }
            | Self::SetProxyPort { .. }
            | Self::SetRemotePower { .. }
            | Self::SetToolActive { .. }
            | Self::StartCaffeinateFor { .. }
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
            | Self::PairBack { .. }
            | Self::ForgetDevice { .. }
            | Self::UndoForgetDevice { .. }
            | Self::DropForgetDevice { .. }
            | Self::LeaveDevice
            | Self::AcceptPairBack { .. }
            | Self::CutAllAccess
            | Self::DisableRemoteAccess
            | Self::EnableRemoteAccess
            | Self::InstallSshClient
            | Self::OpenSharingSettings
            | Self::GetScreenSharing
            | Self::EnableScreenSharing
            | Self::DisableScreenSharing
            | Self::OpenScreenSharingSettings
            | Self::OpenFullDiskAccess
            | Self::OpenScreen { .. }
            | Self::GetAppMirrorStatus
            | Self::RequestAppMirrorAccess { .. }
            | Self::GetOldDisplays
            | Self::ForgetOldDisplays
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
            | Self::GetPairBackKey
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
            | Self::OpenLocalNetworkSettings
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
            | Self::ResumeMeetingRecording { .. }
            | Self::GetMeetingLive
            | Self::SetMeetingWindow { .. }
            | Self::OpenFloatingMenu { .. }
            | Self::UpdateFloatingMenu { .. }
            | Self::CloseFloatingMenu { .. }
            | Self::GetMeetingCard
            | Self::FitMeetingCard { .. }
            | Self::GetFloatingMenu
            | Self::FitFloatingMenu { .. }
            | Self::FloatingMenuAction { .. }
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
            | Self::SetMeetingLiveFormat { .. }
            | Self::SetMeetingAutoOrganize { .. }
            | Self::OrganizeMeetings { .. }
            | Self::ReorganizeMeetings { .. }
            | Self::GetMeetingOrganization
            | Self::TestMeetingEngine { .. }
            | Self::StartMeetingPlanSignIn { .. }
            | Self::CancelMeetingPlanSignIn
            | Self::PollMeetingPlanSignIn
            | Self::RefreshMeetingPlanUsage
            | Self::ConnectMeetingClaude
            | Self::CheckMeetingClaude
            | Self::SignOutMeetingPlan { .. }
            | Self::UpdateMeetingSummary { .. }
            | Self::RegenerateMeetingSummary { .. }
            | Self::TryMeetingSummary { .. }
            | Self::GetMeetingTrial { .. }
            | Self::KeepMeetingTrial { .. }
            | Self::DropMeetingTrial { .. }
            | Self::ProcessMeetingAgain { .. }
            | Self::ListMeetingModels { .. }
            | Self::GetMeetingBalance { .. }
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
            | Self::SplitMeeting { .. }
            | Self::JoinMeetings { .. }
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
            | Self::AskMeetingSystemAudio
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
            | Self::GetLauncherSnapshot
            | Self::GetLauncherStatus
            | Self::GetWhiteboardStatus
            | Self::RefreshLauncher
            | Self::OpenLauncher
            | Self::HideLauncher { .. }
            | Self::ResizeLauncher { .. }
            | Self::OpenInApp { .. }
            | Self::SetLauncherShortcut { .. }
            | Self::SetWhiteboardShortcut { .. }
            | Self::StartSelectedTools
            | Self::StopSelectedTools
            | Self::GetWhiteboardState
            | Self::StartWhiteboardScreen
            | Self::OpenWhiteboardBoard { .. }
            | Self::SwitchWhiteboardSurface { .. }
            | Self::ToggleWhiteboardBoardExpanded
            | Self::SetWhiteboardScreenMode { .. }
            | Self::ToggleWhiteboardContentHidden
            | Self::ToggleWhiteboardToolbarHidden
            | Self::BeginWhiteboardRegion
            | Self::ConfirmWhiteboardRegion { .. }
            | Self::CancelWhiteboardRegion
            | Self::SetWhiteboardScopeFull
            | Self::SetWhiteboardStrokeActive { .. }
            | Self::SetWhiteboardDisplayMarks { .. }
            | Self::ReassignWhiteboardDisplay { .. }
            | Self::FinishWhiteboardScreen
            | Self::FinishWhiteboardAll
            | Self::ReplyWhiteboardQuit { .. }
            | Self::FetchWhiteboardImage { .. }
            | Self::ReadWhiteboardGallery
            | Self::ListWhiteboardLibrary { .. }
            | Self::SearchWhiteboardTitles { .. }
            | Self::CreateWhiteboardFolder { .. }
            | Self::MoveWhiteboardFolder { .. }
            | Self::RenameWhiteboardFolder { .. }
            | Self::DeleteWhiteboardFolder { .. }
            | Self::CreateWhiteboardBoard { .. }
            | Self::OpenWhiteboardBoardRecord { .. }
            | Self::SaveWhiteboardBoard { .. }
            | Self::UpdateWhiteboardBoardMeta { .. }
            | Self::DeleteWhiteboardBoard { .. }
            | Self::StoreWhiteboardAsset { .. }
            | Self::ImportWhiteboardFile { .. }
            | Self::StoreWhiteboardScreenAsset { .. }
            | Self::RecognizeWhiteboardInk { .. }
            | Self::ShareWhiteboardImage { .. }
            | Self::CopyWhiteboardImage { .. }
            | Self::CaptureWhiteboardScreen { .. }
            | Self::SaveWhiteboardPng { .. }
            | Self::SaveWhiteboardExportFile { .. }
            | Self::RequestWhiteboardScreenCapture { .. }
            | Self::RequestWhiteboardScreenAction { .. }
            | Self::SetWhiteboardOverlayUi { .. }
            | Self::ResizeWhiteboardControls { .. }
            | Self::SetWhiteboardCtrlHints { .. }
            | Self::WriteWhiteboardGallery { .. }
            | Self::SaveWhiteboardPreview { .. } => false,
        }
    }

    /// True for a request that exists only between the main window and a device that it controls.
    /// A window that controls a device never sends one.
    pub(super) fn is_controller_side(&self) -> bool {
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
                | Self::GetLauncherSnapshot
                | Self::GetLauncherStatus
                | Self::GetWhiteboardStatus
                | Self::RefreshLauncher
                | Self::OpenLauncher
                | Self::HideLauncher { .. }
                | Self::ResizeLauncher { .. }
                | Self::OpenInApp { .. }
                | Self::SetLauncherShortcut { .. }
                | Self::SetWhiteboardShortcut { .. }
                | Self::StartSelectedTools
                | Self::StopSelectedTools
                | Self::GetWhiteboardState
                | Self::StartWhiteboardScreen
                | Self::OpenWhiteboardBoard { .. }
                | Self::SwitchWhiteboardSurface { .. }
                | Self::ToggleWhiteboardBoardExpanded
                | Self::SetWhiteboardScreenMode { .. }
                | Self::ToggleWhiteboardContentHidden
                | Self::ToggleWhiteboardToolbarHidden
                | Self::BeginWhiteboardRegion
                | Self::ConfirmWhiteboardRegion { .. }
                | Self::CancelWhiteboardRegion
                | Self::SetWhiteboardScopeFull
                | Self::SetWhiteboardStrokeActive { .. }
                | Self::SetWhiteboardDisplayMarks { .. }
                | Self::ReassignWhiteboardDisplay { .. }
                | Self::FinishWhiteboardScreen
                | Self::FinishWhiteboardAll
                | Self::ReplyWhiteboardQuit { .. }
                | Self::FetchWhiteboardImage { .. }
                | Self::ReadWhiteboardGallery
                | Self::ListWhiteboardLibrary { .. }
                | Self::SearchWhiteboardTitles { .. }
                | Self::CreateWhiteboardFolder { .. }
                | Self::MoveWhiteboardFolder { .. }
                | Self::RenameWhiteboardFolder { .. }
                | Self::DeleteWhiteboardFolder { .. }
                | Self::CreateWhiteboardBoard { .. }
                | Self::OpenWhiteboardBoardRecord { .. }
                | Self::SaveWhiteboardBoard { .. }
                | Self::UpdateWhiteboardBoardMeta { .. }
                | Self::DeleteWhiteboardBoard { .. }
                | Self::StoreWhiteboardAsset { .. }
                | Self::ImportWhiteboardFile { .. }
                | Self::StoreWhiteboardScreenAsset { .. }
                | Self::RecognizeWhiteboardInk { .. }
                | Self::ShareWhiteboardImage { .. }
                | Self::CopyWhiteboardImage { .. }
                | Self::CaptureWhiteboardScreen { .. }
                | Self::SaveWhiteboardPng { .. }
                | Self::SaveWhiteboardExportFile { .. }
                | Self::RequestWhiteboardScreenCapture { .. }
                | Self::RequestWhiteboardScreenAction { .. }
                | Self::SetWhiteboardOverlayUi { .. }
                | Self::ResizeWhiteboardControls { .. }
                | Self::SetWhiteboardCtrlHints { .. }
                | Self::WriteWhiteboardGallery { .. }
                | Self::SaveWhiteboardPreview { .. }
        )
    }

    /// True for a request that turns the Pass-through or a provider server of this Mac on or off.
    /// `SetRemotePower` decides whether a device may send one.
    pub(super) fn turns_a_server(&self) -> bool {
        matches!(self, Self::SetProviderActive { .. } | Self::SetToolActive { tool: ToolId::Proxy, .. })
    }

    /// True for a call to another device that may wait for the person there: a provider server
    /// reads its key, and the Keychain may ask first. It gets `PROMPT_TIMEOUT` in `remote::client`.
    pub(super) fn may_wait_for_person(&self) -> bool {
        matches!(self, Self::SetProviderActive { .. } | Self::ListProviderModels { .. })
    }

    /// The requests that the Devices view may send to a device through `RemoteCall`.
    pub(super) fn may_be_called_remotely(&self) -> bool {
        matches!(
            self,
            Self::GetStatuses
                // Update all in the Devices view updates each device as the banner of its window does.
                | Self::GetUpdateStatus
                | Self::CheckForUpdate
                | Self::RestartToUpdate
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

