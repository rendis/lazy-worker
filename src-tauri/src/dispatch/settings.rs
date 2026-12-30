//! Preferences, language and theme, updates, login launch, and the small requests of the webview itself.

use super::*;

pub(super) async fn run(
    request: Request,
    origin: Origin,
    app: &AppHandle,
    controller: &Controller,
) -> Result<Value, &'static str> {
    let locked = |code: &'static str| controller.lock().map_err(move |_| code);
    match request {
        Request::GetPreferences => {
            let preferences = locked("workerUnavailable")?.activity.preferences();
            preferences_view(&preferences, origin)
        }
        Request::GetFirstRun => json(app.state::<FirstRun>().0),
        Request::MaximizeAfterSetup => {
            if !app.state::<FirstRun>().0 {
                return json(false);
            }
            let panel = app.get_webview_window("main").ok_or_else(crate::journal::missing("workerUnavailable"))?;
            if panel.is_fullscreen().map_err(crate::journal::because("workerUnavailable"))? || panel.is_maximized().map_err(crate::journal::because("workerUnavailable"))? {
                return json(false);
            }
            panel.maximize().map_err(crate::journal::because("workerUnavailable"))?;
            json(true)
        }
        Request::GetSystemLanguage => {
            json(Some(crate::preferences::system_language()))
        }
        Request::GetViewer => {
            let preferences = locked("workerUnavailable")?.activity.preferences();
            json(serde_json::json!({
                "language": preferences.language,
                "theme": preferences.theme,
            }))
        }
        Request::CopyText { text } => crate::clipboard::write(&text).map(|()| Value::Null),
        Request::OpenLink { url } => {
            crate::links::validate(&url)?;
            app.state::<crate::platform::System>().web_page.open(&url).map(|()| Value::Null).map_err(|_| "openLinkFailed")
        }
        Request::GetReportRecord => json(report_record(app).await?.whole()),
        Request::OpenReport { kind, text, record } => {
            let web_page = app.state::<crate::platform::System>().web_page.clone();
            let sending = report(app, kind, text, record).await?.sending(web_page.longest());
            if let Some(paste) = &sending.paste {
                crate::clipboard::write(paste)?;
            }
            web_page.open(&sending.link).map_err(|_| "openLinkFailed")?;
            json(sending.paste.is_some())
        }
        Request::CopyReport { kind, text, record } => crate::clipboard::write(&report(app, kind, text, record).await?.text()).map(|()| Value::Null),
        // `dispatch` answers them for the window that sent them. Here there is no window, and a device is refused before.
        Request::WindowReady | Request::RecordPageFault { .. } => Err("notPermitted"),
        Request::GetLoginLaunch => {
            json(app.state::<crate::platform::System>().login_item.enabled()?)
        }
        Request::GetUpdateStatus => {
            json(crate::updates::get_update_status(app.clone()))
        }
        Request::AllowKeychain => {
            // The read that waited runs now, while the person reads the guide: this device's key. A first launch has no
            // provider keys yet (its preferences start empty), so there is nothing else to warm up.
            if crate::keychain_gate::allow() {
                let service = app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let _ = service.state::<crate::remote::service::Service>().own_device()();
                });
            }
            Ok(Value::Null)
        }
        Request::OpenReleasesPage => {
            app.state::<crate::platform::System>().web_page.open(crate::updates::RELEASES_PAGE)?;
            Ok(Value::Null)
        }
        Request::CheckForUpdate => {
            json(crate::updates::check_for_update(app.clone()).await?)
        }
        Request::RestartToUpdate => {
            // Another device never cuts a meeting short here: the device updates itself once the meeting is done.
            crate::updates::restart_for(app.clone(), matches!(origin, Origin::Remote(_))).await.map(|()| Value::Null)
        }
        Request::SetLanguage { language } => update(app, controller, |p| p.language = language),
        Request::SetTheme { theme } => update(app, controller, |p| p.theme = theme),
        // The page looks for an update of the new channel at once, through `CheckForUpdate`: on Stable a beta then
        // finds the stable version to go back to.
        Request::SetUpdateChannel { channel } => update(app, controller, |p| p.update_channel = channel),
        // The updater reads it on its next turn (`updates::auto_turn`), so turning it off also drops a pending restart.
        Request::SetAutoUpdate { enabled } => update(app, controller, |p| p.auto_update = enabled),
        Request::SetSeenVersion { version } => {
            let saved = update(app, controller, |p| p.seen_version = version);
            // The setup closed (or What's new did): the next launch is no longer a first run.
            if saved.is_ok() {
                if let Ok(directory) = app.path().app_config_dir() {
                    let _ = std::fs::remove_file(directory.join(crate::SETUP_PENDING));
                }
            }
            saved
        }
        Request::GetLauncherSnapshot => crate::launcher::snapshot(app, controller),
        Request::GetLauncherStatus => crate::launcher::status(app, controller),
        Request::RefreshLauncher => {
            crate::launcher::refresh(app, true);
            Ok(Value::Null)
        }
        Request::OpenLauncher => {
            crate::launcher::open(app);
            Ok(Value::Null)
        }
        Request::HideLauncher { restore_focus } => {
            crate::launcher::hide(app, restore_focus);
            Ok(Value::Null)
        }
        Request::ResizeLauncher { height } => {
            crate::launcher::resize(app, height)?;
            Ok(Value::Null)
        }
        Request::OpenInApp { route } => {
            crate::launcher::open_in_app(app, &route)?;
            Ok(Value::Null)
        }
        Request::GetWhiteboardStatus => {
            let prefs = locked("workerUnavailable")?.activity.preferences();
            crate::whiteboard::host::shortcut_status(app, prefs.whiteboard_shortcut, prefs.launcher_shortcut)
        }
        Request::SetLauncherShortcut { ref shortcut } | Request::SetWhiteboardShortcut { ref shortcut } => {
            let normalized = shortcut.normalized()?;
            let prefs = locked("workerUnavailable")?.activity.preferences();
            let screen = matches!(request, Request::SetWhiteboardShortcut { .. });
            let (previous, other) = if screen {
                (prefs.whiteboard_shortcut, prefs.launcher_shortcut)
            } else {
                (prefs.launcher_shortcut, prefs.whiteboard_shortcut)
            };
            if crate::shortcut::conflicts(&normalized, &other) {
                return Err(crate::platform::SHORTCUT_IN_USE);
            }
            let apply = if screen { crate::whiteboard::host::apply_shortcut } else { crate::launcher::apply_shortcut };
            apply(app, &normalized)?;
            if let Err(err) = update(app, controller, |p| {
                if screen {
                    p.whiteboard_shortcut = normalized.clone();
                } else {
                    p.launcher_shortcut = normalized.clone();
                }
            }) {
                let _ = apply(app, &previous);
                return Err(err);
            }
            json(normalized)
        }
        Request::SetLoginLaunch { enabled } => json(app.state::<crate::platform::System>().login_item.set(enabled)?),
        _ => Err("badRequest"),
    }
}

/// The journal in the words of a report, with the crashes of this run that the system wrote down.
async fn report_record(app: &AppHandle) -> Result<journal::report::Record, &'static str> {
    let system = app.state::<crate::platform::System>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        journal::note_crashes(system.crash_reports.as_ref());
        let version = system.device.system_major().map_or_else(String::new, |major| format!(" {major}"));
        journal::report::Record::now(&format!("{}{version} {}", std::env::consts::OS, std::env::consts::ARCH))
    })
    .await
    .map_err(journal::because("workerUnavailable"))
}

async fn report(app: &AppHandle, kind: journal::report::Kind, text: String, record: bool) -> Result<journal::report::Report, &'static str> {
    let text = text.trim().to_owned();
    if text.is_empty() || text.chars().count() > journal::report::MAX_TEXT {
        return Err("badRequest");
    }
    // The journal says nothing about an idea.
    let record = if record && kind == journal::report::Kind::Problem { Some(report_record(app).await?) } else { None };
    Ok(journal::report::Report { kind, text, record })
}

/// The preferences as one origin may read them. Every proxy app says whether it has its own command
/// (`custom`). A remote origin never gets the command text, because it can hold a secret.
pub(super) fn preferences_view(preferences: &Preferences, origin: Origin) -> Result<Value, &'static str> {
    let mut value = json(preferences)?;
    let apps = value
        .pointer_mut("/proxy/apps")
        .and_then(Value::as_array_mut)
        .ok_or_else(crate::journal::missing("workerUnavailable"))?;
    for app in apps {
        let Some(app) = app.as_object_mut() else {
            continue;
        };
        let custom = app.get("command").is_some_and(|command| !command.is_null());
        app.insert("custom".into(), Value::Bool(custom));
        if matches!(origin, Origin::Remote(_)) {
            app.insert("command".into(), Value::Null);
        }
    }
    // The settings of Meetings name an engine and a way out. Only the person here reads them.
    if let (Origin::Remote(_), Some(settings)) = (origin, value.get_mut("meetings")) {
        *settings = json(meetings::Settings::default())?;
        value["meetingModels"] = Value::Array(Vec::new());
    }
    // A provider server names where its key goes and holds headers. Another device reads what it is only.
    if let (Origin::Remote(_), Some(servers)) = (origin, value.get_mut("providers").and_then(Value::as_array_mut)) {
        for server in servers {
            let public: serde_json::Map<String, Value> = ["id", "name", "template", "icon", "port"]
                .into_iter()
                .filter_map(|field| Some((field.to_owned(), server.get(field)?.clone())))
                .collect();
            *server = Value::Object(public);
        }
    }
    Ok(value)
}
