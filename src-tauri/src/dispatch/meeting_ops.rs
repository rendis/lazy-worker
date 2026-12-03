//! Meetings: the floating window, the pages around a meeting, and the requests of `meetings::run`.

use super::*;

pub(super) async fn run(
    request: Request,
    origin: Origin,
    app: &AppHandle,
    controller: &Controller,
) -> Result<Value, &'static str> {
    match request {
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
        _ => Err("badRequest"),
    }
}
