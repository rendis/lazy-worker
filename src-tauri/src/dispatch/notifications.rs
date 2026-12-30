//! The bell and the macOS notification settings.

use super::*;

pub(super) async fn run(
    request: Request,
    app: &AppHandle,
    controller: &Controller,
) -> Result<Value, &'static str> {
    match request {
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
            inbox::record(app, entry, inbox::Alert::No, inbox::Repeat::Replace);
            Ok(Value::Null)
        }
        Request::SetNotificationPreferences { mode, sound, sound_name } => update(app, controller, |p| {
            p.notifications = NotificationSettings { mode, sound, sound_name };
        }),
        Request::GetNotificationPermission => {
            let handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || crate::notifications::permission(&handle))
                .await
                .map(|status| Value::String(status.into()))
                .map_err(crate::journal::because("workerUnavailable"))
        }
        Request::RequestNotificationPermission => {
            crate::notifications::request_permission(app);
            Ok(Value::Null)
        }
        Request::OpenLocalNetworkSettings => app.state::<crate::platform::System>().settings.open(crate::platform::Pane::LocalNetwork).map(|()| Value::Null),
        Request::OpenNotificationSettings => app
            .state::<crate::platform::System>()
            .settings
            .open(crate::platform::Pane::Notifications)
            .map(|()| Value::Null)
            .map_err(|_| "notificationSettingsFailed"),
        Request::PlayNotificationSound { sound_name } => {
            crate::notifications::play(app, sound_name);
            Ok(Value::Null)
        }
        _ => Err("badRequest"),
    }
}
