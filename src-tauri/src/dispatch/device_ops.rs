//! Devices: pairing, who may control this one, screen sharing, the shell, applications and the hub.

use super::*;

/// A window of an application of another device that this one shows now.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppMirrorView {
    id: String,
    bundle_id: String,
}

/// What "Prioritize smoothness" says: the choice, and whether its one-time step is done.
#[derive(Serialize)]
struct SmoothView {
    on: bool,
    ready: bool,
}

fn smooth_view(app: &AppHandle, on: bool) -> SmoothView {
    SmoothView { on, ready: app.state::<crate::platform::System>().link_priority.ready() }
}

pub(super) async fn run(
    request: Request,
    origin: Origin,
    app: &AppHandle,
    controller: &Controller,
) -> Result<Value, &'static str> {
    let locked = |code: &'static str| controller.lock().map_err(move |_| code);
    if cfg!(feature = "local-preview")
        && matches!(request, Request::EnableRemoteAccess | Request::DisableRemoteAccess | Request::EnableScreenSharing)
    {
        return Err("previewControlDisabled");
    }
    match request {
        Request::GetSession => {
            #[cfg(unix)]
            return session(app, origin).await;
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::OpenRemoteWindow { id } => {
            #[cfg(unix)]
            return crate::remote::window::open(app, &id).map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::GrantShell { id, minutes } => {
            #[cfg(unix)]
            return json(app.state::<crate::remote::service::Service>().grant_shell(&id, minutes)?);
            #[cfg(not(unix))]
            {
                let _ = (id, minutes);
                Err("unsupported")
            }
        }
        Request::RevokeShell { id } => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().revoke_shell(&id)
            })
            .await
            .map_err(|_| "workerUnavailable")?
            .map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::DismissKeysWarning { id } => {
            #[cfg(unix)]
            return app
                .state::<crate::remote::service::Service>()
                .dismiss_warning(id)
                .map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::GetScreenSharing => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::screen::status)
                    .await
                    .map_err(|_| "workerUnavailable")?,
            );
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::EnableScreenSharing => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::screen::enable)
                    .await
                    .map_err(|_| "screenChangeFailed")??,
            );
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::OpenFullDiskAccess => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking(crate::remote::files::open_full_disk_access)
                .await
                .map_err(|_| "privacySettingsFailed")?
                .map(|()| Value::Null);
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::OpenScreenSharingSettings => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking(crate::remote::screen::open_settings)
                .await
                .map_err(|_| "sharingSettingsFailed")?
                .map(|()| Value::Null);
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::OpenScreen { id } => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().open_screen(&id)
            })
            .await
            .map_err(|_| "screenOpenFailed")?
            .map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::GetAppMirrorStatus => {
            let system = app.state::<crate::platform::System>().app_mirror.clone();
            json(tauri::async_runtime::spawn_blocking(move || system.status()).await.map_err(|_| "workerUnavailable")?)
        }
        Request::RequestAppMirrorAccess { permission } => {
            let system = app.state::<crate::platform::System>().inner().clone();
            let status = tauri::async_runtime::spawn_blocking(move || {
                let mut status = system.app_mirror.request(permission);
                // The prompt shows once. A permission that is still off is changed in System Settings, so lead there.
                if status.supported && !permission.allowed(&status) {
                    let pane = match permission {
                        crate::platform::MirrorPermission::ScreenRecording => crate::platform::Pane::ScreenRecording,
                        crate::platform::MirrorPermission::Accessibility => crate::platform::Pane::Accessibility,
                    };
                    let _ = system.settings.open(pane);
                    status = system.app_mirror.status();
                }
                status
            })
            .await
            .map_err(|_| "workerUnavailable")?;
            json(status)
        }
        request @ (Request::UseApplication { .. }
        | Request::GetAppMirrors
        | Request::EndAppMirror { .. }
        | Request::GetAppMirrorQuickStart
        | Request::SetAppMirrorQuickStart { .. }
        | Request::GetSmoothMirror
        | Request::SetSmoothMirror { .. }
        | Request::SetMirrorAutoClose { .. }) => {
            #[cfg(unix)]
            return match request {
                Request::UseApplication { id, bundle_id } => tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || {
                        let viewer = app.state::<crate::platform::System>().app_mirror.clone();
                        let handle = app.clone();
                        let changed: std::sync::Arc<dyn Fn() + Send + Sync> =
                            std::sync::Arc::new(move || drop(tauri::Emitter::emit_to(&handle, "main", crate::remote::mirror::CHANGED_EVENT, ())));
                        app.state::<crate::remote::service::Service>().use_application(&id, &bundle_id, viewer, crate::remote::service::waiting_words(&app), changed)
                    }
                })
                .await
                .map_err(|_| "appMirrorFailed")?
                .map(|()| Value::Null),
                // Ending waits for the viewer, and may bring the side links back, which runs a system command.
                Request::EndAppMirror { id, bundle_id } => tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || app.state::<crate::remote::service::Service>().end_app_mirror(&id, &bundle_id)
                })
                .await
                .map_err(|_| "appMirrorFailed")?
                .map(|()| Value::Null),
                Request::GetAppMirrorQuickStart => json(
                    app.state::<crate::remote::service::Service>()
                        .app_quick_start()?
                        .into_iter()
                        .map(|mark| AppMirrorView { id: mark.id, bundle_id: mark.bundle_id })
                        .collect::<Vec<_>>(),
                ),
                Request::SetAppMirrorQuickStart { id, bundle_id, on } => {
                    app.state::<crate::remote::service::Service>().set_app_quick_start(&id, &bundle_id, on).map(|()| Value::Null)
                }
                Request::GetSmoothMirror => {
                    let on = locked("workerUnavailable")?.activity.preferences().smooth_mirror;
                    json(smooth_view(app, on))
                }
                Request::SetSmoothMirror { on } => {
                    // Only the person here gets here (`LocalOnly`). Turning it on first does the one-time step,
                    // which asks for the administrator; a refusal leaves the choice off. Turning it off needs none.
                    if on {
                        let link = app.state::<crate::platform::System>().link_priority.clone();
                        // A prompt that the person closed is their answer and no failure, as for remote access.
                        tauri::async_runtime::spawn_blocking(move || link.authorize())
                            .await
                            .map_err(|_| "smoothMirrorNotAllowed")?
                            .map_err(|code| if code == crate::platform::LINK_PRIORITY_CANCELED { "adminCanceled" } else { "smoothMirrorNotAllowed" })?;
                    }
                    update(app, controller, |preferences| preferences.smooth_mirror = on)?;
                    // Holding or freeing the links runs a system command and waits for it.
                    let handle = app.clone();
                    let _ = tauri::async_runtime::spawn_blocking(move || handle.state::<crate::remote::service::Service>().set_smooth_wanted(on)).await;
                    json(smooth_view(app, on))
                }
                Request::SetMirrorAutoClose { mode } => {
                    let answer = update(app, controller, |preferences| preferences.mirror_auto_close = mode)?;
                    let handle = app.clone();
                    let minutes = mode.minutes();
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        handle.state::<crate::remote::service::Service>().set_mirror_auto_close(minutes);
                    })
                    .await;
                    Ok(answer)
                }
                _ => json(
                    app.state::<crate::remote::service::Service>()
                        .app_mirrors()
                        .into_iter()
                        .map(|(id, bundle_id)| AppMirrorView { id, bundle_id })
                        .collect::<Vec<_>>(),
                ),
            };
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
        Request::OpenShell { id } => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().open_shell(&id)
            })
            .await
            .map_err(|_| "terminalFailed")?
            .map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::ShellCommand { id, copy } => {
            #[cfg(unix)]
            return {
                let line = tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || app.state::<crate::remote::service::Service>().shell_command(&id)
                })
                .await
                .map_err(|_| "terminalFailed")??;
                answer_line(line, copy)
            };
            #[cfg(not(unix))]
            {
                let _ = (id, copy);
                Err("unsupported")
            }
        }
        Request::GetTailnetAddress => {
            #[cfg(unix)]
            return json(crate::remote::authorized_keys::tailnet_address(&crate::proxy::own_interfaces()).map(|address| address.to_string()));
            #[cfg(not(unix))]
            json(None::<String>)
        }
        Request::CheckDevice { id } => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().check_device(&id)
            })
            .await
            .map_err(|_| "workerUnavailable")?
            .map(Value::Bool);
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::RemoteCall { id, request } => {
            let parsed: Request =
                serde_json::from_value(request.clone()).map_err(|_| "badRequest")?;
            if !parsed.may_be_called_remotely() {
                return Err("notPermitted");
            }
            forward(app, &id, request, parsed.may_wait_for_person()).await
        }
        Request::ListApplications => {
            let system = app.state::<crate::platform::System>().app_mirror.clone();
            let app = app.clone();
            json(
                tauri::async_runtime::spawn_blocking(move || {
                    let mut listed = apps::list(&system.badges(), |id| system.runs_commands(id))?;
                    // The desktop app of an AI client says where it leaves this device when it opens.
                    if let Some(routes) = app.try_state::<apps::Routes>() {
                        listed.iter_mut().for_each(|entry| entry.route = routes.0.note(&entry.bundle_id));
                    }
                    Ok::<_, &'static str>(listed)
                })
                .await
                .map_err(|_| "workerUnavailable")??,
            )
        }
        Request::GetAppIcon { bundle_id } => json(serde_json::json!({
            "png": tauri::async_runtime::spawn_blocking(move || apps::icon_base64(&bundle_id))
                .await
                .map_err(|_| "appIconFailed")??,
        })),
        Request::OpenApplication { bundle_id } => {
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                // The desktop app of an AI client opens as Open of Open my apps does: by its saved route.
                let routed = app.try_state::<apps::Routes>().map(|routes| routes.0.open(&bundle_id)).transpose()?.unwrap_or(false);
                if routed { Ok(()) } else { apps::open(&bundle_id) }
            })
                .await
                .map_err(|_| "appOpenFailed")?
                .map(|()| Value::Null)
        }
        Request::QuitApplication { bundle_id } => tauri::async_runtime::spawn_blocking(move || apps::quit_open(&bundle_id))
            .await
            .map_err(|_| "appQuitFailed")?
            .map(|()| Value::Null),
        Request::GetCachedIcon { id, bundle_id, version } => {
            #[cfg(unix)]
            {
                let app = app.clone();
                let path = tauri::async_runtime::spawn_blocking(move || {
                    app.state::<crate::remote::service::Service>()
                        .cached_icon(&id, &bundle_id, &version)
                })
                .await
                .map_err(|_| "workerUnavailable")??;
                json(serde_json::json!({ "path": path }))
            }
            #[cfg(not(unix))]
            {
                let _ = (id, bundle_id, version);
                Err("unsupported")
            }
        }
        Request::SetHubShare { id, share } => {
            #[cfg(unix)]
            {
                let app = app.clone();
                return tauri::async_runtime::spawn_blocking(move || {
                    app.state::<crate::remote::service::Service>().set_hub_share(&id, &share).map(|()| Value::Null)
                })
                .await
                .map_err(|_| "workerUnavailable")?;
            }
            #[cfg(not(unix))]
            {
                let _ = (id, share);
                Err("unsupported")
            }
        }
        Request::SetHubShares { shares } => {
            #[cfg(unix)]
            {
                // Only the device that controls this one sends it, never the person here.
                let hub = origin.peer().ok_or("notPermitted")?.to_owned();
                let service = app.state::<crate::remote::service::Service>();
                let outcome = service.set_hub_shares(&hub, shares);
                let entry = crate::remote::log::Entry::new(Some(&hub), None, "hubSharesSet", outcome.as_ref().err().copied().unwrap_or("ok"));
                service.record(entry);
                if outcome.is_ok() {
                    // The route lists show the group of the hub at once, with no refresh.
                    let _ = tauri::Emitter::emit_to(app, "main", crate::remote::hub_channels::CHANGED_EVENT, ());
                    if let Some(guard) = app.try_state::<super::AppGuard>() {
                        guard.check_pending();
                    }
                    if let Ok(tools) = controller.lock() {
                        let summaries = tools.meetings.summaries();
                        std::thread::spawn(move || summaries.resume());
                    }
                }
                outcome.map(|_| Value::Null)
            }
            #[cfg(not(unix))]
            {
                let _ = shares;
                Err("unsupported")
            }
        }
        Request::GetHubShares => {
            #[cfg(unix)]
            {
                use crate::remote::stream::Service as Shared;
                let service = app.state::<crate::remote::service::Service>();
                let list: Vec<Value> = service
                    .hub_shares()
                    .into_iter()
                    .map(|(hub, name, shares)| {
                        // Whether the hub serves each service now, so the list can say "not ready".
                        let ready: serde_json::Map<String, Value> = std::iter::once(Shared::PassThrough)
                            .filter(|_| shares.pass_through)
                            .chain(shares.providers.iter().map(|server| Shared::Provider(server.id.clone())))
                            // A service the hub bridges from another device it controls, by its name `via:<device>:<service>`.
                            .chain(shares.bridged.iter().flat_map(|bridged| {
                                let device = bridged.device.clone();
                                std::iter::once(Shared::bridged(&device, Shared::PassThrough))
                                    .filter(|_| bridged.pass_through)
                                    .chain(bridged.providers.iter().map(move |server| Shared::bridged(&device, Shared::Provider(server.id.clone()))))
                                    .collect::<Vec<_>>()
                            }))
                            .map(|shared| (shared.argument(), Value::Bool(service.hub_ready(&hub, &shared))))
                            .collect();
                        serde_json::json!({ "hub": hub, "name": name, "shares": shares, "ready": ready })
                    })
                    .collect();
                Ok(Value::Array(list))
            }
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::CheckHubPassThrough { hub, again } => {
            #[cfg(unix)]
            {
                let providers = locked("workerUnavailable")?.providers.clone();
                let app = app.clone();
                return tauri::async_runtime::spawn_blocking(move || {
                    let service = app.state::<crate::remote::service::Service>();
                    if !service.hub_share(&hub).is_some_and(|shares| shares.pass_through) {
                        return Err("hubNotShared");
                    }
                    json(providers.check_hub_pass_through(&hub, again, service.hub_streams()?)?)
                })
                .await
                .map_err(|_| "workerUnavailable")?;
            }
            #[cfg(not(unix))]
            {
                let _ = (hub, again);
                Err("unsupported")
            }
        }
        Request::SetPinnedApps { id, bundle_ids } => {
            #[cfg(unix)]
            return app
                .state::<crate::remote::service::Service>()
                .set_pinned(&id, &bundle_ids)
                .map(|()| Value::Null);
            #[cfg(not(unix))]
            {
                let _ = (id, bundle_ids);
                Err("unsupported")
            }
        }
        Request::GetDevices => {
            let provider_ids = locked("workerUnavailable")?.activity.preferences().providers.into_iter().map(|server| server.id).collect();
            #[cfg(unix)]
            let stores = {
                let service = app.state::<crate::remote::service::Service>();
                devices::Stores {
                    controllers: service.controllers(),
                    socket: service.socket(),
                    pairing: service.pairing_state(),
                    devices: service.remote_devices(),
                    leaving: service.leaving_devices(),
                    warnings: service.warnings(),
                    home: service.home(),
                    providers: provider_ids,
                }
            };
            #[cfg(not(unix))]
            let stores = devices::Stores {
                controllers: Vec::new(),
                socket: devices::Socket::unavailable("unsupported"),
                pairing: devices::Pairing::closed(),
                devices: Vec::new(),
                leaving: Vec::new(),
                warnings: Vec::new(),
                home: None,
                providers: provider_ids,
            };
            json(
                tauri::async_runtime::spawn_blocking(move || {
                    #[cfg(unix)]
                    let access = crate::remote::access::status();
                    #[cfg(not(unix))]
                    let access = devices::RemoteAccess::unavailable();
                    devices::overview(stores, access)
                })
                .await
                .map_err(|_| "workerUnavailable")?,
            )
        }
        Request::DisableRemoteAccess => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::access::disable_remote_access)
                    .await
                    .map_err(|_| "remoteAccessChangeFailed")??,
            );
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::EnableRemoteAccess => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::access::enable_remote_access)
                    .await
                    .map_err(|_| "remoteAccessChangeFailed")??,
            );
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::OpenSharingSettings => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking(crate::remote::access::open_sharing_settings)
                .await
                .map_err(|_| "sharingSettingsFailed")?
                .map(|()| Value::Null);
            #[cfg(not(unix))]
            Err("unsupported")
        }
        request @ (Request::DiscoverDevices | Request::GetRemoteLog) => {
            #[cfg(unix)]
            return match request {
                Request::GetRemoteLog => json(app.state::<crate::remote::service::Service>().log()?),
                _ => json(
                    tauri::async_runtime::spawn_blocking(crate::remote::discovery::discover)
                        .await
                        .map_err(|_| "workerUnavailable")??,
                ),
            };
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
        Request::SetPeerPermissions { id, level } => {
            #[cfg(unix)]
            {
                let lost = app
                    .state::<crate::remote::service::Service>()
                    .set_permissions(&id, level)?;
                // A device that lost Actions keeps no schedule and no run.
                if lost.contains(&Capability::Actions) {
                    crate::actions::forget_peer(app, Some(&id));
                }
                // A device that lost the mailbox finds nothing waiting for it any more.
                if lost.contains(&Capability::Mailbox) {
                    if let Some(mailbox) = app.try_state::<crate::remote::mailbox::Shared>() {
                        mailbox.revoke_peer(&id);
                    }
                }
                if lost.contains(&Capability::Hub) {
                    let _ = tauri::Emitter::emit_to(app, "main", crate::remote::hub_channels::CHANGED_EVENT, ());
                }
                Ok(Value::Null)
            }
            #[cfg(not(unix))]
            {
                let _ = (id, level);
                Err("unsupported")
            }
        }
        // A device removed here, or a device that controlled this one and ends its own access from there.
        request @ (Request::RemovePeer { .. } | Request::LeaveDevice) => {
            #[cfg(unix)]
            {
                let leaving = matches!(request, Request::LeaveDevice);
                let id = match request {
                    Request::RemovePeer { id } => id,
                    _ => origin.peer().ok_or("notPermitted")?.to_owned(),
                };
                let app = app.clone();
                let remove = move || {
                    let name = app.state::<crate::remote::service::Service>().peer_name(&id);
                    let removed = app.state::<crate::remote::service::Service>().remove_peer(&id);
                    // A device that ended its own access says so once in the bell. Its name came from that device.
                    if let (true, Ok(()), Some(name)) = (leaving, &removed, name) {
                        inbox::record(
                            &app,
                            inbox::NewEntry {
                                kind: inbox::Kind::Info,
                                key: "peerLeft".into(),
                                params: [("name".to_owned(), inbox::preview(&name))].into(),
                                route: Some("devices".into()),
                                live: false,
                            },
                            inbox::Alert::No,
                            inbox::Repeat::Allow,
                        );
                    }
                    // The schedules of a device go with its access, even when its line could not be removed.
                    crate::actions::forget_peer(&app, Some(&id));
                    // So does its mailbox.
                    crate::remote::mailbox::forget(&app, &crate::remote::mailbox::Party::Peer(id.clone()));
                    let _ = tauri::Emitter::emit_to(&app, "main", crate::remote::hub_channels::CHANGED_EVENT, ());
                    if leaving {
                        let _ = tauri::Emitter::emit_to(&app, "main", "peers-changed", ());
                    }
                    removed
                };
                if leaving {
                    // The answer goes first: removing the device ends the session that carries it.
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(300));
                        let _ = remove();
                    });
                    return Ok(Value::Null);
                }
                return tauri::async_runtime::spawn_blocking(remove).await.map_err(|_| "workerUnavailable")?.map(|()| Value::Null);
            }
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
        // Opening a window and changing what it grants share one arm: both reach the pairing of the service.
        request @ (Request::OpenPairing { .. } | Request::SetPairingPermissions { .. }) => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || {
                    let service = app.state::<crate::remote::service::Service>();
                    match request {
                        Request::OpenPairing { level } => json(service.open_pairing(level)?),
                        Request::SetPairingPermissions { level } => {
                            service.set_pairing_permissions(level).map(|()| Value::Null)
                        }
                        _ => Err("workerUnavailable"),
                    }
                }
            })
            .await
            .map_err(|_| "workerUnavailable")?;
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
        Request::ClosePairing => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().close_pairing()
            })
            .await
            .map_err(|_| "workerUnavailable")?
            .map(|()| Value::Null);
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::PairDevice { user, host, port, code } => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || {
                        app.state::<crate::remote::service::Service>()
                            .pair_device(&user, &host, port, &code)
                    }
                })
                .await
                .map_err(|_| "workerUnavailable")??,
            );
            #[cfg(not(unix))]
            {
                let _ = (user, host, port, code);
                Err("unsupported")
            }
        }
        // Forgetting a device, and bringing back or dropping one forgotten while it was out of reach.
        request @ (Request::ForgetDevice { .. } | Request::UndoForgetDevice { .. } | Request::DropForgetDevice { .. }) => {
            #[cfg(unix)]
            return json(
                tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || {
                        let service = app.state::<crate::remote::service::Service>();
                        let id = match request {
                            Request::UndoForgetDevice { id } => return service.undo_forget(&id).map(|()| None),
                            Request::DropForgetDevice { id } => return service.drop_forget(&id).map(|()| None),
                            Request::ForgetDevice { id } => id,
                            _ => return Err("workerUnavailable"),
                        };
                        let forgotten = service.forget_device(&id);
                        // The window of a device that is forgotten has nothing left to talk to.
                        crate::remote::window::close(&app, &id);
                        // So are the transfers that were on their way to it, and its mailbox.
                        crate::remote::mailbox::forget(&app, &crate::remote::mailbox::Party::Device(id.clone()));
                        app.state::<crate::remote::transfers::Transfers>().stop_device(&id);
                        forgotten.map(Some)
                    }
                })
                .await
                .map_err(|_| "workerUnavailable")??,
            );
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
        Request::CutAllAccess => {
            #[cfg(unix)]
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || {
                    let peers: Vec<String> = app.state::<crate::remote::service::Service>().controllers().into_iter().map(|peer| peer.id).collect();
                    let cut = app.state::<crate::remote::service::Service>().cut_all();
                    crate::actions::forget_peer(&app, None);
                    for peer in peers {
                        crate::remote::mailbox::forget(&app, &crate::remote::mailbox::Party::Peer(peer));
                    }
                    let _ = tauri::Emitter::emit_to(&app, "main", crate::remote::hub_channels::CHANGED_EVENT, ());
                    cut
                }
            })
            .await
            .map_err(|_| "workerUnavailable")?
            .map(|()| Value::Null);
            #[cfg(not(unix))]
            Err("unsupported")
        }
        _ => Err("badRequest"),
    }
}

/// Who answers, what the caller may do here, and the version. It runs commands that name this
/// device, so it stays off the main thread.
#[cfg(unix)]
async fn session(app: &AppHandle, origin: Origin) -> Result<Value, &'static str> {
    let permissions = match origin {
        Origin::Local => Permissions {
            granted: Level::Full.granted(),
            screen: true,
            files: None,
            peer: None,
        },
        Origin::Remote(permissions) => permissions,
    };
    // The shell of the caller, as the device that answers granted it. This device has no shell on itself.
    let shell = origin
        .peer()
        .and_then(|peer| app.state::<crate::remote::service::Service>().shell_of(peer));
    let (own, version) = (
        app.state::<crate::remote::service::Service>().own_device(),
        app.package_info().version.to_string(),
    );
    let own = tauri::async_runtime::spawn_blocking(own)
        .await
        .map_err(|_| "workerUnavailable")??;
    // The update that waits here, and the seconds until this device restarts by itself to install it.
    let update = app.try_state::<crate::update_note::UpdateNote>().map_or(Value::Null, |note| note.value());
    json(serde_json::json!({
        "device": { "id": own.id.as_str(), "name": own.name, "kind": own.kind },
        // `capabilities` names what the level grants. The four switches stay for an older device
        // that controls this one: `control` is the Tools capability.
        "permissions": {
            "control": permissions.granted.allows(Capability::Tools),
            "applications": permissions.granted.allows(Capability::Applications),
            "actions": permissions.granted.allows(Capability::Actions),
            "screen": permissions.screen,
            "capabilities": Capability::ALL.into_iter().filter(|capability| permissions.granted.allows(*capability)).collect::<Vec<_>>(),
        },

        "shell": shell,
        "version": version,
        "update": update,
        "protocol": PROTOCOL,
    }))
}
