//! Actions: what a device runs on itself. Its handlers live in `actions`.

use super::*;

pub(super) async fn run(
    request: Request,
    origin: Origin,
    app: &AppHandle,
) -> Result<Value, &'static str> {
    let _ = (&origin, app);
    match request {
        Request::TestActionCommand { command } => {
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().test_action(&command)
            })
            .await
            .map_err(|_| "terminalFailed")?
            .map(|()| Value::Null);
        }
        Request::ActionCommandLine { command, copy } => {
            crate::remote::shell::action_line(&crate::actions::login_shell(), &command)
                .and_then(|line| answer_line(line, copy))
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
            crate::actions::handle(app, origin, request)
        }
        _ => Err("badRequest"),
    }
}
