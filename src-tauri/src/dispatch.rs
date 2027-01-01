//! The one command the webview can call, and the barriers in front of every operation.
//!
//! Every request declares its access in `Request::access`. The origin of a request comes from
//! the label of the window that sent it, never from data in the request.

use crate::{
    activity, apps, caffeinate,
    capabilities::{Capability, Level},
    devices, inbox, journal,
    lid::LidMode,
    meetings,
    preferences::{NotificationSettings, Preferences},
    proxy,
    run_for::RunMode,
    Controller, FirstRun, ToolId,
};
#[cfg(test)]
use crate::{capabilities::Granted, devices::FilesMode};
mod actions;
pub(crate) mod app_guard;
mod device_ops;
mod files;
mod launch;
mod mailbox;
mod meeting_ops;
mod notifications;
mod origin;
mod policy;
mod providers;
mod proxy_ops;
mod request;
mod settings;
mod tools;
mod whiteboard_ops;

pub(crate) use launch::{quick_start_through_devices, restore_place};
pub(crate) use app_guard::AppGuard;
pub(crate) use device_ops::access_lost;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager, WebviewWindow};

use crate::providers::ProviderServer;
use crate::remote::{controlled::Share as HubShare, hub_channels::HubShares};

pub use origin::{Access, Origin, PeerId, Permissions, PROTOCOL};
pub use request::{MailboxParty, MeetingPermission, Request, WebNotificationKind};
use origin::{plan, Plan, Route};

#[tauri::command]
pub async fn dispatch(window: WebviewWindow, request: Value) -> Result<Value, &'static str> {
    let app = window.app_handle();
    let route = Route::of_window(window.label(), |id| controls(app, id))?;
    let parsed: Request =
        serde_json::from_value(request.clone()).map_err(|_| "badRequest")?;
    // Every window of the app may say that its own page failed.
    if let Request::RecordPageFault { error, script, line, column } = parsed {
        journal::page::note(app, window.label(), error, &script, line, column);
        return Ok(Value::Null);
    }
    // Who runs it: this device, or one that the person controls from here.
    let on = if matches!(route, Route::Device(_)) || matches!(parsed, Request::RemoteCall { .. }) { "device" } else { "here" };
    let running = journal::Operation::of(&request).map(|operation| journal::begin(operation, on, parsed.is_read()));
    let answer = answer(&window, &route, request, parsed).await;
    if let Some(running) = running {
        running.end(&answer);
    }
    answer
}

/// Runs a request of a window where its plan says.
async fn answer(window: &WebviewWindow, route: &Route, request: Value, parsed: Request) -> Result<Value, &'static str> {
    let app = window.app_handle();
    match plan(route, &parsed) {
        // It needs the window that sent it, which only this call knows.
        Plan::Here if matches!(parsed, Request::WindowReady) => {
            // Queued on the main thread before the window shows, so the title bar is in place on its first frame.
            if window.label() != crate::launcher::LABEL
                && !crate::whiteboard::host::is_whiteboard_label(window.label())
            {
                crate::panel::send_window_buttons(window, None);
            }
            crate::reveal::ready(app, window.label());
            if window.label() == "main" {
                warm_provider_keys(app);
            }
            Ok(Value::Null)
        }
        Plan::Here if matches!(parsed, Request::ReassignWhiteboardDisplay { .. }) => {
            let label = window.label().to_owned();
            let handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || whiteboard_ops::reassign(parsed, &handle, &label))
                .await
                .map_err(crate::journal::because("workerUnavailable"))?
        }
        // The ⋯ menu of the floating panel and its window: each answer depends on the window that asks (`floating::menu`).
        Plan::Here | Plan::Preview if parsed.is_floating_menu() => floating_menu(app, window.label(), parsed).await,
        Plan::Here if matches!(parsed, Request::GetMeetingCard) => meetings::floating::card::state(app),
        Plan::Here if matches!(parsed, Request::FitMeetingCard { .. }) => {
            let Request::FitMeetingCard { width, height } = parsed else { return Err("badRequest") };
            meetings::floating::card::fit(app, width, height).await
        }
        Plan::Preview => match parsed {
            Request::SetMeetingWindow { size } => json(meetings::floating::set_layout(app, meetings::floating::PREVIEW, size)),
            Request::EditFloatingNotes { editing } => meetings::floating::edit_notes(app, meetings::floating::PREVIEW, editing).await.map(|()| Value::Null),
            Request::SetFloatingOpacity { opacity } => meetings::floating::set_opacity(app, meetings::floating::PREVIEW, opacity).await.map(|()| Value::Null),
            Request::HideMeetingWindow => meetings::floating::close_preview(app).map(|()| Value::Null),
            _ => Err("notPermitted"),
        },
        Plan::Here if *route == Route::Floating && origin::floating_meeting(&parsed).is_some_and(|id| !meetings::floating::shows(app, id)) => {
            Err("notPermitted")
        }
        Plan::Here => handle(app, Origin::Local, parsed).await,
        Plan::Forward(id) => forward(app, &id, request, parsed.may_wait_for_person()).await,
        Plan::Refuse => Err("notPermitted"),
    }
}

/// The requests of the ⋯ menu of the floating panel. The window label says which panel or menu asks; `floating::menu`
/// refuses a panel request from a menu and the other way round.
async fn floating_menu(app: &AppHandle, label: &str, request: Request) -> Result<Value, &'static str> {
    use meetings::floating::menu;
    match request {
        Request::OpenFloatingMenu { anchor, state } => menu::open(app, label, anchor, state),
        Request::UpdateFloatingMenu { state } => menu::update(app, label, state),
        Request::CloseFloatingMenu { escape } => {
            menu::close(app, label, escape);
            Ok(Value::Null)
        }
        Request::GetFloatingMenu => menu::state(app, label),
        Request::FitFloatingMenu { width, height } => menu::fit(app, label, width, height).await,
        Request::FloatingMenuAction { action } => menu::act(app, label, action),
        _ => Err("notPermitted"),
    }
}

/// Once the panel is up, reads each saved provider key once, so a Keychain prompt shows while the
/// person is at this Mac and not when another device turns a server on. See `Providers::warm_up`.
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
    app
        .try_state::<crate::remote::service::Service>()
        .is_some_and(|service| service.device(id).is_some())
}

/// The answer for a line that the webview shows or copies. With `copy` the app puts it on the
/// pasteboard and the webview gets nothing back.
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
    use crate::remote::client::{PROMPT_TIMEOUT, REQUEST_TIMEOUT};
    let wait = if person { PROMPT_TIMEOUT } else { REQUEST_TIMEOUT };
    let (app, id) = (app.clone(), id.to_owned());
    return tauri::async_runtime::spawn_blocking(move || {
        app.state::<crate::remote::service::Service>()
            .forward_within(&id, &request, wait)
    })
    .await
    .map_err(crate::journal::because("workerUnavailable"))?;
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
        .map_err(crate::journal::because("workerUnavailable"))?
        .activity
        .preferences();
    authorize(origin, &request, &preferences)?;
    run(request, origin, app, &controller).await
}

fn json<T: Serialize>(value: T) -> Result<Value, &'static str> {
    serde_json::to_value(value).map_err(crate::journal::because("workerUnavailable"))
}

/// Saves one change to the preferences. Server-owned fields stay as they are, because only the changed field is written.
fn update(
    app: &AppHandle,
    controller: &Controller,
    change: impl FnOnce(&mut Preferences),
) -> Result<Value, &'static str> {
    let mut tools = controller.lock().map_err(crate::journal::because("saveFailed"))?;
    let mut preferences = tools.activity.preferences();
    let sharing = |p: &Preferences| (p.hide_while_sharing, p.launcher_while_sharing, p.boards_while_sharing);
    let before = sharing(&preferences);
    change(&mut preferences);
    preferences.proxy.sanitize();
    crate::providers::sanitize(&mut preferences.providers);
    let providers = &preferences.providers;
    preferences.proxy.keep_providers(|id| providers.iter().any(|server| server.id == id));
    let proxy = preferences.proxy.clone();
    let presentation_changed = sharing(&preferences) != before;
    let stopped_hiding = before.0 && !preferences.hide_while_sharing;
    tools.activity.save_preferences(preferences)?;
    tools.proxy.apply_settings(&proxy);
    drop(tools);
    if presentation_changed {
        crate::presentation::refresh(app);
        // The launcher turns the hiding off to open the panel next, so the windows are back when this answers.
        if stopped_hiding {
            crate::presentation::stop_hiding(app)?;
        }
    }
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
            | Request::GetReportRecord
            | Request::OpenReport { .. }
            | Request::CopyReport { .. }
            | Request::RecordPageFault { .. }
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
            | Request::SetAutoUpdate { .. }
            | Request::GetLauncherSnapshot
            | Request::GetLauncherStatus
            | Request::GetWhiteboardStatus
            | Request::RefreshLauncher
            | Request::OpenLauncher
            | Request::HideLauncher { .. }
            | Request::ResizeLauncher { .. }
            | Request::OpenInApp { .. }
            | Request::SetLauncherShortcut { .. }
            | Request::SetWhiteboardShortcut { .. }
            | Request::WindowReady
        ) => settings::run(request, origin, app, controller).await,
        request @ (
            Request::ClearNotifications
            | Request::DismissNotificationRoute { .. }
            | Request::DismissNotifications { .. }
            | Request::GetNotificationPermission
            | Request::ListNotifications
            | Request::OpenNotificationSettings
            | Request::OpenLocalNetworkSettings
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
            | Request::SetSharingException { .. }
            | Request::SetLidMode { .. }
            | Request::SetPinnedTools { .. }
            | Request::SetQuickStart { .. }
            | Request::SetSchedule { .. }
            | Request::SetStartToolsOnLaunch { .. }
            | Request::SetToolActive { .. }
            | Request::StartCaffeinateFor { .. }
            | Request::StartSelectedTools
            | Request::StopSelectedTools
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
            | Request::DisableScreenSharing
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
            | Request::InstallSshClient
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
            | Request::GetOldDisplays
            | Request::ForgetOldDisplays
            | Request::UseApplication { .. }
            | Request::GetAppMirrors
            | Request::EndAppMirror { .. }
            | Request::GetAppMirrorQuickStart
            | Request::SetAppMirrorQuickStart { .. }
            | Request::GetSmoothMirror
            | Request::SetSmoothMirror { .. }
            | Request::SetMirrorAutoClose { .. }
            | Request::OpenScreenSharingSettings
            | Request::OpenSharingSettings
            | Request::OpenShell { .. }
            | Request::PairDevice { .. }
            | Request::PairBack { .. }
            | Request::GetPairBackKey
            | Request::AcceptPairBack { .. }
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
            | Request::AskMeetingSystemAudio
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
            | Request::SplitMeeting { .. }
            | Request::JoinMeetings { .. }
            | Request::ListMeetingModels { .. }
            | Request::GetMeetingBalance { .. }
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
            | Request::ResumeMeetingRecording { .. }
            | Request::PollMeetingPlanSignIn
            | Request::RefreshMeetingPlanUsage
            | Request::ConnectMeetingClaude
            | Request::CheckMeetingClaude
            | Request::RecoverMeetings { .. }
            | Request::RegenerateMeetingSummary { .. }
            | Request::TryMeetingSummary { .. }
            | Request::GetMeetingTrial { .. }
            | Request::KeepMeetingTrial { .. }
            | Request::DropMeetingTrial { .. }
            | Request::ProcessMeetingAgain { .. }
            | Request::RejectMeetingName { .. }
            | Request::RenameMeetingVoice { .. }
            | Request::SaveMeetingFolders { .. }
            | Request::SaveMeetingGlossary { .. }
            | Request::SaveMeetingsSettings { .. }
            | Request::SearchMeetings { .. }
            | Request::SetMeetingEngine { .. }
            | Request::SetMeetingLiveFormat { .. }
            | Request::SetMeetingAutoOrganize { .. }
            | Request::OrganizeMeetings { .. }
            | Request::ReorganizeMeetings { .. }
            | Request::GetMeetingOrganization
            | Request::SetMeetingWindow { .. }
            | Request::OpenFloatingMenu { .. }
            | Request::UpdateFloatingMenu { .. }
            | Request::CloseFloatingMenu { .. }
            | Request::GetMeetingCard
            | Request::FitMeetingCard { .. }
            | Request::GetFloatingMenu
            | Request::FitFloatingMenu { .. }
            | Request::FloatingMenuAction { .. }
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
        Request::FetchWhiteboardImage { url } => {
            use base64::{engine::general_purpose::STANDARD, Engine as _};
            let (mime, bytes) = crate::whiteboard::image_url::fetch(&url).await?;
            Ok(serde_json::json!({ "mime": mime, "dataBase64": STANDARD.encode(bytes) }))
        }
        request @ (
            Request::GetWhiteboardState
            | Request::StartWhiteboardScreen
            | Request::OpenWhiteboardBoard { .. }
            | Request::SwitchWhiteboardSurface { .. }
            | Request::ToggleWhiteboardBoardExpanded
            | Request::SetWhiteboardScreenMode { .. }
            | Request::ToggleWhiteboardContentHidden
            | Request::ToggleWhiteboardToolbarHidden
            | Request::BeginWhiteboardRegion
            | Request::ConfirmWhiteboardRegion { .. }
            | Request::CancelWhiteboardRegion
            | Request::SetWhiteboardScopeFull
            | Request::SetWhiteboardStrokeActive { .. }
            | Request::SetWhiteboardDisplayMarks { .. }
            | Request::ReassignWhiteboardDisplay { .. }
            | Request::FinishWhiteboardScreen
            | Request::FinishWhiteboardAll
            | Request::ReplyWhiteboardQuit { .. }
            | Request::ListWhiteboardLibrary { .. }
            | Request::SearchWhiteboardTitles { .. }
            | Request::CreateWhiteboardFolder { .. }
            | Request::MoveWhiteboardFolder { .. }
            | Request::RenameWhiteboardFolder { .. }
            | Request::DeleteWhiteboardFolder { .. }
            | Request::CreateWhiteboardBoard { .. }
            | Request::OpenWhiteboardBoardRecord { .. }
            | Request::SaveWhiteboardBoard { .. }
            | Request::UpdateWhiteboardBoardMeta { .. }
            | Request::DeleteWhiteboardBoard { .. }
            | Request::StoreWhiteboardAsset { .. }
            | Request::ImportWhiteboardFile { .. }
            | Request::StoreWhiteboardScreenAsset { .. }
            | Request::RecognizeWhiteboardInk { .. }
            | Request::ShareWhiteboardImage { .. }
            | Request::CopyWhiteboardImage { .. }
            | Request::CaptureWhiteboardScreen { .. }
            | Request::SaveWhiteboardPng { .. }
            | Request::SaveWhiteboardExportFile { .. }
            | Request::RequestWhiteboardScreenCapture { .. }
            | Request::RequestWhiteboardScreenAction { .. }
            | Request::SetWhiteboardOverlayUi { .. }
            | Request::ResizeWhiteboardControls { .. }
            | Request::SetWhiteboardCtrlHints { .. }
            | Request::ReadWhiteboardGallery
            | Request::WriteWhiteboardGallery { .. }
            | Request::SaveWhiteboardPreview { .. }
        ) => {
            let handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || whiteboard_ops::run(request, &handle))
                .await
                .map_err(crate::journal::because("workerUnavailable"))?
        }
    }
}

#[cfg(test)]
mod tests;
