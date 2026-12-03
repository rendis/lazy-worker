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
        _ => Err("badRequest"),
    }
}
