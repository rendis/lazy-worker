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
            inbox::record(app, entry, inbox::Alert::No, inbox::Repeat::Allow);
            Ok(Value::Null)
        }
        Request::SetNotificationPreferences { mode, sound, sound_name } => update(app, controller, |p| {
            p.notifications = NotificationSettings { mode, sound, sound_name };
        }),
        Request::GetNotificationPermission => {
            #[cfg(target_os = "macos")]
            return tauri::async_runtime::spawn_blocking(crate::notifications::permission)
                .await
                .map(|status| Value::String(status.into()))
                .map_err(|_| "workerUnavailable");
            #[cfg(not(target_os = "macos"))]
            Ok(Value::String("unknown".into()))
        }
        Request::RequestNotificationPermission => {
            #[cfg(target_os = "macos")]
            {
                crate::notifications::request_permission(app);
                Ok(Value::Null)
            }
            #[cfg(not(target_os = "macos"))]
            Err("unsupported")
        }
        Request::OpenLocalNetworkSettings => app.state::<crate::platform::System>().settings.open(crate::platform::Pane::LocalNetwork).map(|()| Value::Null),
        Request::OpenNotificationSettings => {
            #[cfg(target_os = "macos")]
            return crate::notifications::open_settings(&app.config().identifier).map(|()| Value::Null);
            #[cfg(not(target_os = "macos"))]
            Err("unsupported")
        }
        Request::PlayNotificationSound { sound_name } => {
            #[cfg(target_os = "macos")]
            {
                crate::notifications::play(app, sound_name);
                Ok(Value::Null)
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = sound_name;
                Err("unsupported")
            }
        }
        _ => Err("badRequest"),
    }
}
