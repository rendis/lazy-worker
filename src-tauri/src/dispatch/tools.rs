//! The tools of the panel: their status, Quick start, power, and the settings of Caffeinate, Activity and the lid.

use super::{request::SharingException, *};

pub(super) async fn run(
    request: Request,
    origin: Origin,
    app: &AppHandle,
    controller: &Controller,
) -> Result<Value, &'static str> {
    let locked = |code: &'static str| controller.lock().map_err(move |_| code);
    match request {
        Request::GetStatuses => json(locked("workerUnavailable")?.statuses()),
        Request::GetLidStatus => json(locked("workerUnavailable")?.lid.status()),
        Request::GetActivityAccessibility => {
            let presence = app.state::<crate::platform::System>().presence.clone();
            json(
                tauri::async_runtime::spawn_blocking(move || activity::accessibility_status(&*presence))
                    .await
                    .unwrap_or("unavailable"),
            )
        }
        Request::ListCaffeinateProcesses => {
            let system = app.state::<crate::platform::System>();
            let (applications, processes) = (system.applications.clone(), system.processes.clone());
            json(
                tauri::async_runtime::spawn_blocking(move || caffeinate::list_processes(applications.running_apps(), &*processes))
                    .await
                    .map_err(|_| "caffeinateProcessListFailed")??,
            )
        }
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
        Request::SetSharingException { what, enabled } => update(app, controller, |p| match what {
            SharingException::Launcher => p.launcher_while_sharing = enabled,
            SharingException::Boards => p.boards_while_sharing = enabled,
        }),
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
        Request::SaveCaffeinateSettings { settings } => {
            json(locked("saveFailed")?.save_caffeinate_settings(settings)?)
        }
        Request::SetToolActive { tool, active } => {
            let mut tools = locked("workerUnavailable")?;
            tools.choose(tool, active);
            let statuses = tools.statuses();
            drop(tools);
            // A device that turns the Pass-through of this Mac on or off leaves a security event.
            if let (ToolId::Proxy, Some(peer)) = (tool, origin.peer()) {
                let outcome = if active { statuses.proxy.error.unwrap_or("ok") } else { "ok" };
                let event = if active { "passThroughOn" } else { "passThroughOff" };
                app.state::<crate::remote::service::Service>().record(crate::remote::log::Entry::new(Some(peer), None, event, outcome));
            }
            json(statuses)
        }
        Request::StartCaffeinateFor { seconds } => {
            let mut tools = locked("workerUnavailable")?;
            json(tools.start_caffeinate_for(seconds)?)
        }
        Request::StartSelectedTools => json(locked("workerUnavailable")?.start_selected()),
        Request::StopSelectedTools => json(locked("workerUnavailable")?.stop_selected()),
        Request::SetLidMode { mode } => {
            if cfg!(feature = "local-preview") { return Err("unsupported"); }
            set_lid_mode(origin, app, controller, mode).await
        }
        Request::RequestActivityAccessibility => {
            let presence = app.state::<crate::platform::System>().presence.clone();
            json(
                tauri::async_runtime::spawn_blocking(move || presence.request_permission())
                    .await
                    .map_err(|_| "accessibilityRequestFailed")??,
            )
        }
        _ => Err("badRequest"),
    }
}

/// Saves the closed-lid choice. A choice that changes the system asks for the one-time permission first.
async fn set_lid_mode(
    origin: Origin,
    app: &AppHandle,
    controller: &Controller,
    mode: LidMode,
) -> Result<Value, &'static str> {
    // A choice of Sleep still changes the system when the switch is on, by the user or by this app.
    let changes_system = {
        let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
        mode != LidMode::Sleep || tools.lid.status().external || tools.lid.managed()
    };
    let power = app.state::<crate::platform::System>().power.clone();
    if origin.lid_prompt(changes_system, power.lid_authorized())? {
        // The administrator prompt can stay open for a long time, so it runs without the lock.
        tauri::async_runtime::spawn_blocking(move || if power.lid_authorized() { Ok(()) } else { power.authorize_lid() })
            .await
            .map_err(|_| "lidAuthorizationFailed")??;
    }
    let mut tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
    let mut preferences = tools.activity.preferences();
    preferences.lid_awake = mode;
    tools.activity.save_preferences(preferences)?;
    tools.lid.adopt();
    if !tools.reconcile_lid() {
        return Err("lidChangeFailed");
    }
    json(tools.lid.status())
}
