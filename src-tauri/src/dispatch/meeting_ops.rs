//! Meetings: the floating window, the pages around a meeting, and the requests of `meetings::run`.

use super::*;
use tauri::Emitter;

pub(super) async fn run(
    request: Request,
    origin: Origin,
    app: &AppHandle,
    controller: &Controller,
) -> Result<Value, &'static str> {
    match request {
        Request::GetMeetingLive => meetings::floating::live(app, controller),
        Request::SetMeetingWindow { size } => json(meetings::floating::set_layout(app, meetings::floating::LABEL, size)),
        Request::PreviewMeetingWindow => meetings::floating::preview(app).await.map(|()| Value::Null),
        Request::EditFloatingNotes { editing } => meetings::floating::edit_notes(app, meetings::floating::LABEL, editing).await.map(|()| Value::Null),
        Request::SetFloatingOpacity { opacity } => meetings::floating::set_opacity(app, meetings::floating::LABEL, opacity).await.map(|()| Value::Null),
        Request::SaveFloatingNotes { id, base, notes } => {
            if !meetings::floating::shows(app, &id) {
                return Err("notPermitted");
            }
            let change = meetings::model::Change { notes: Some(notes.clone()), expected_notes: Some(base.clone()), ..Default::default() };
            change.validate()?;
            let result = meetings::run(Request::UpdateMeeting { id: id.clone(), change }, controller, false);
            // Only the main window receives the local edit. Keep failed writes in its recovery queue too.
            let _ = app.emit_to("main", "meeting-floating-notes", serde_json::json!({
                "id": id, "notes": notes, "base": base, "error": result.as_ref().err(),
            }));
            result
        }
        Request::ShowMeetingWindow => {
            crate::presentation::require_visible(app)?;
            meetings::floating::show(app);
            Ok(Value::Null)
        }
        Request::OpenMeetingPrivacySettings { permission } => {
            // Where the person chooses the window of the call, the way back is to choose again.
            if permission == MeetingPermission::ScreenRecording && controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.screens().choose_window() {
                return Ok(Value::Null);
            }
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
        Request::OpenMeetingPlanPage { plan } => {
            app.state::<crate::platform::System>().web_page.open(&meetings::engine::plans::sign_in_page(plan))?;
            Ok(Value::Null)
        }
        Request::ConnectMeetingClaude => {
            let claude = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.engines().claude().clone();
            let terminal = app.state::<crate::platform::System>().terminal.clone();
            tauri::async_runtime::spawn_blocking(move || claude.connect(terminal.as_ref())).await.map_err(crate::journal::because("workerUnavailable"))??;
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
        // These wait for a service (a reorganization, for long answers and a retry): never on an async worker.
        request @ (Request::ReorganizeMeetings { .. }
        | Request::TestMeetingEngine { .. }
        | Request::StartMeetingPlanSignIn { .. }
        | Request::PollMeetingPlanSignIn
        | Request::RefreshMeetingPlanUsage
        | Request::CheckMeetingClaude
        | Request::ListMeetingModels { .. }
        | Request::GetMeetingBalance { .. }) => {
            let (app, remote) = (app.clone(), matches!(origin, Origin::Remote(_)));
            tauri::async_runtime::spawn_blocking(move || meetings::run(request, &app.state::<Controller>(), remote))
                .await
                .map_err(crate::journal::because("workerUnavailable"))?
        }
        request @ (Request::GetMeetingsState
        | Request::OpenMeetingAudioSettings
        | Request::GetMeetingSources
        | Request::RetryMeetingTranscription { .. }
        | Request::CreateMeetingNotes
        | Request::StartMeetingRecording { .. }
        | Request::StopMeetingRecording
        | Request::PauseMeetingRecording { .. }
            | Request::ResumeMeetingRecording { .. }
        | Request::AnswerMeetingPrompt { .. }
        | Request::SaveMeetingsSettings { .. }
        | Request::SetMeetingEngine { .. }
        | Request::SetMeetingLiveFormat { .. }
        | Request::SetMeetingAutoOrganize { .. }
        | Request::OrganizeMeetings { .. }
        | Request::GetMeetingOrganization
        | Request::CancelMeetingPlanSignIn
        | Request::SignOutMeetingPlan { .. }
        | Request::UpdateMeetingSummary { .. }
            | Request::RegenerateMeetingSummary { .. }
            | Request::TryMeetingSummary { .. }
            | Request::GetMeetingTrial { .. }
            | Request::KeepMeetingTrial { .. }
            | Request::DropMeetingTrial { .. }
            | Request::ProcessMeetingAgain { .. }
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
            | Request::SplitMeeting { .. }
            | Request::JoinMeetings { .. }
        | Request::SaveMeetingFolders { .. }
        | Request::CopyMeeting { .. }
        | Request::ListMeetingVoices
        | Request::RenameMeetingVoice { .. }
        | Request::DeleteMeetingVoice { .. }
        | Request::GetMyMeetingVoice
        | Request::ListMyMeetingVoiceInputs
        | Request::OpenMyMeetingVoice { .. }
        | Request::AskMeetingMicrophone
        | Request::AskMeetingSystemAudio
        | Request::FinishMyMeetingVoice
        | Request::CloseMyMeetingVoice
        | Request::WatchMyMeetingVoice
        | Request::CancelMyMeetingVoice
        | Request::DeleteMyMeetingVoice
        | Request::GetMeetingGlossary
        | Request::SaveMeetingGlossary { .. }
        | Request::AssignMeetingSpeaker { .. }
        | Request::NameMeetingSpeaker { .. }
        | Request::RejectMeetingName { .. }) => {
            // The unlock asks for Touch ID or the password. The prompt takes the focus, and the system gives it to
            // another app when it closes, so the panel takes it back (only when the person asked from the panel).
            let prompts = matches!(request, Request::UnlockMeetings | Request::CreateMeetingRecoveryPhrase | Request::AskMeetingMicrophone | Request::AskMeetingSystemAudio) && matches!(origin, Origin::Local);
            let opens = matches!(request, Request::UnlockMeetings | Request::RecoverMeetings { .. });
            let focused = prompts && app.get_webview_window("main").is_some_and(|main| main.is_focused().unwrap_or(false));
            let result = meetings::run(request, controller, matches!(origin, Origin::Remote(_)));
            if focused {
                crate::reveal::refocus(app, "main");
            }
            if opens && matches!(result, Ok(Value::Bool(true))) {
                tell_lock_off(app);
            }
            result
        }
        _ => Err("badRequest"),
    }
}

/// "Ask for Touch ID" went off by itself (`Preferences::settle_meetings_lock`): the main window shows its switch as it is, and
/// the person hears of it, with the way to turn it on again.
fn tell_lock_off(app: &AppHandle) {
    let _ = app.emit_to("main", "meetings-lock-off", ());
    inbox::record(
        app,
        inbox::NewEntry {
            kind: inbox::Kind::Info,
            key: "meetingsLockOff".into(),
            params: [("detail".to_owned(), "meetingsLockOffDetail".to_owned())].into(),
            route: Some("meetings:privacy".into()),
            live: false,
        },
        inbox::Alert::Yes,
        inbox::Repeat::Replace,
    );
}
