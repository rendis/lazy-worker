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
            return session(app, origin).await;
        }
        Request::OpenRemoteWindow { id } => {
            crate::remote::window::open(app, &id).map(|()| Value::Null)
        }
        Request::GrantShell { id, minutes } => {
            json(app.state::<crate::remote::service::Service>().grant_shell(&id, minutes)?)
        }
        Request::RevokeShell { id } => {
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().revoke_shell(&id)
            })
            .await
            .map_err(crate::journal::because("workerUnavailable"))?
            .map(|()| Value::Null);
        }
        Request::DismissKeysWarning { id } => {
            app
                .state::<crate::remote::service::Service>()
                .dismiss_warning(id)
                .map(|()| Value::Null)
        }
        Request::GetScreenSharing => {
            json(
                tauri::async_runtime::spawn_blocking(crate::remote::screen::status)
                    .await
                    .map_err(crate::journal::because("workerUnavailable"))?,
            )
        }
        Request::EnableScreenSharing => {
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::screen::enable)
                    .await
                    .map_err(|_| "screenChangeFailed")??,
            );
        }
        Request::DisableScreenSharing => {
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::screen::disable)
                    .await
                    .map_err(|_| "screenChangeFailed")??,
            );
        }
        Request::OpenFullDiskAccess => {
            return tauri::async_runtime::spawn_blocking(crate::remote::files::open_full_disk_access)
                .await
                .map_err(|_| "privacySettingsFailed")?
                .map(|()| Value::Null);
        }
        Request::OpenScreenSharingSettings => {
            return tauri::async_runtime::spawn_blocking(crate::remote::screen::open_settings)
                .await
                .map_err(|_| "sharingSettingsFailed")?
                .map(|()| Value::Null);
        }
        Request::OpenScreen { id } => {
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().open_screen(&id)
            })
            .await
            .map_err(|_| "screenOpenFailed")?
            .map(|()| Value::Null);
        }
        Request::GetAppMirrorStatus => {
            let system = app.state::<crate::platform::System>().app_mirror.clone();
            json(tauri::async_runtime::spawn_blocking(move || system.status()).await.map_err(crate::journal::because("workerUnavailable"))?)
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
            .map_err(crate::journal::because("workerUnavailable"))?;
            json(status)
        }
        Request::GetOldDisplays => {
            let system = app.state::<crate::platform::System>().app_mirror.clone();
            return json(tauri::async_runtime::spawn_blocking(move || system.old_displays()).await.map_err(crate::journal::because("workerUnavailable"))??);
        }
        Request::ForgetOldDisplays => {
            let system = app.state::<crate::platform::System>().app_mirror.clone();
            tauri::async_runtime::spawn_blocking(move || system.forget_old_displays()).await.map_err(crate::journal::because("workerUnavailable"))??;
            Ok(Value::Null)
        }
        request @ (Request::UseApplication { .. }
        | Request::GetAppMirrors
        | Request::EndAppMirror { .. }
        | Request::GetAppMirrorQuickStart
        | Request::SetAppMirrorQuickStart { .. }
        | Request::GetSmoothMirror
        | Request::SetSmoothMirror { .. }
        | Request::SetMirrorAutoClose { .. }) => {
            match request {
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
                    if !app.state::<crate::platform::System>().capabilities.link_priority {
                        return Err("unsupported");
                    }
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
            }
        }
        Request::OpenShell { id } => {
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().open_shell(&id)
            })
            .await
            .map_err(|_| "terminalFailed")?
            .map(|()| Value::Null);
        }
        Request::ShellCommand { id, copy } => {
            {
                let line = tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || app.state::<crate::remote::service::Service>().shell_command(&id)
                })
                .await
                .map_err(|_| "terminalFailed")??;
                answer_line(line, copy)
            }
        }
        Request::GetTailnetAddress => {
            json(crate::remote::authorized_keys::tailnet_address(&crate::platform::device().interfaces()).map(|address| address.to_string()))
        }
        Request::CheckDevice { id } => {
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().check_device(&id)
            })
            .await
            .map_err(crate::journal::because("workerUnavailable"))?
            .map(Value::Bool);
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
                .map_err(crate::journal::because("workerUnavailable"))??,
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
            let app = app.clone();
            let path = tauri::async_runtime::spawn_blocking(move || {
                app.state::<crate::remote::service::Service>()
                    .cached_icon(&id, &bundle_id, &version)
            })
            .await
            .map_err(crate::journal::because("workerUnavailable"))??;
            json(serde_json::json!({ "path": path }))
        }
        Request::SetHubShare { id, share } => {
            let app = app.clone();
            return tauri::async_runtime::spawn_blocking(move || {
                app.state::<crate::remote::service::Service>().set_hub_share(&id, &share).map(|()| Value::Null)
            })
            .await
            .map_err(crate::journal::because("workerUnavailable"))?;
        }
        Request::SetHubShares { shares } => {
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
        Request::GetHubShares => {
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
        Request::CheckHubPassThrough { hub, again } => {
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
            .map_err(crate::journal::because("workerUnavailable"))?;
        }
        Request::SetPinnedApps { id, bundle_ids } => {
            app
                .state::<crate::remote::service::Service>()
                .set_pinned(&id, &bundle_ids)
                .map(|()| Value::Null)
        }
        Request::GetDevices => {
            let provider_ids = locked("workerUnavailable")?.activity.preferences().providers.into_iter().map(|server| server.id).collect();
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
            let can = app.state::<crate::platform::System>().capabilities;
            json(
                tauri::async_runtime::spawn_blocking(move || {
                    let access = crate::remote::access::status();
                    devices::overview(stores, access, &can)
                })
                .await
                .map_err(crate::journal::because("workerUnavailable"))?,
            )
        }
        Request::DisableRemoteAccess => {
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::access::disable_remote_access)
                    .await
                    .map_err(|_| "remoteAccessChangeFailed")??,
            );
        }
        Request::EnableRemoteAccess => {
            return json(
                tauri::async_runtime::spawn_blocking(crate::remote::access::enable_remote_access)
                    .await
                    .map_err(|_| "remoteAccessChangeFailed")??,
            );
        }
        Request::InstallSshClient => {
            return tauri::async_runtime::spawn_blocking(crate::platform::ssh_tools::install)
                .await
                .map_err(|_| "sshClientInstallFailed")?
                .map(|()| Value::Null);
        }
        Request::OpenSharingSettings => {
            return tauri::async_runtime::spawn_blocking(crate::remote::access::open_sharing_settings)
                .await
                .map_err(|_| "sharingSettingsFailed")?
                .map(|()| Value::Null);
        }
        request @ (Request::DiscoverDevices | Request::GetRemoteLog) => {
            match request {
                Request::GetRemoteLog => json(app.state::<crate::remote::service::Service>().log()?),
                _ => json(
                    tauri::async_runtime::spawn_blocking(crate::remote::discovery::discover)
                        .await
                        .map_err(crate::journal::because("workerUnavailable"))??,
                ),
            }
        }
        Request::SetPeerPermissions { id, level } => {
            app.state::<crate::remote::service::Service>()
                .change_permissions(&id, level, |lost| access_lost(app, &id, lost))?;
            Ok(Value::Null)
        }
        // A device removed here, or a device that controlled this one and ends its own access from there.
        request @ (Request::RemovePeer { .. } | Request::LeaveDevice) => {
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
                            params: [("name".to_owned(), inbox::preview(&name)), (inbox::ITEM_PARAM.to_owned(), id.clone())].into(),
                            route: Some("devices".into()),
                            live: false,
                        },
                        inbox::Alert::No,
                        inbox::Repeat::Replace,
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
            return tauri::async_runtime::spawn_blocking(remove).await.map_err(crate::journal::because("workerUnavailable"))?.map(|()| Value::Null);
        }
        // Opening a window and changing what it grants share one arm: both reach the pairing of the service.
        request @ (Request::OpenPairing { .. } | Request::SetPairingPermissions { .. }) => {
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
            .map_err(crate::journal::because("workerUnavailable"))?;
        }
        Request::ClosePairing => {
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || app.state::<crate::remote::service::Service>().close_pairing()
            })
            .await
            .map_err(crate::journal::because("workerUnavailable"))?
            .map(|()| Value::Null);
        }
        Request::PairDevice { user, host, port, code, dials } => {
            return json(
                tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || {
                        let service = app.state::<crate::remote::service::Service>();
                        match dials {
                            Some(id) => service.pair_held(&id, &host, &code),
                            None => service.pair_device(&user, &host, port, &code),
                        }
                    }
                })
                .await
                .map_err(crate::journal::because("workerUnavailable"))??,
            );
        }
        Request::PairBack { id, level } => {
            let service = app.clone();
            tauri::async_runtime::spawn_blocking(move || service.state::<crate::remote::service::Service>().pair_back(&id, level))
                .await
                .map_err(crate::journal::because("workerUnavailable"))??;
            let _ = tauri::Emitter::emit_to(app, "main", crate::remote::hub_channels::CHANGED_EVENT, ());
            Ok(Value::Null)
        }
        Request::GetPairBackKey => {
            let (app, peer) = (app.clone(), origin.peer().ok_or("notPermitted")?.to_owned());
            return json(
                tauri::async_runtime::spawn_blocking(move || app.state::<crate::remote::service::Service>().pair_back_key(&peer))
                    .await
                    .map_err(crate::journal::because("workerUnavailable"))??,
            );
        }
        Request::AcceptPairBack { offer } => {
            let (handle, peer) = (app.clone(), origin.peer().ok_or("notPermitted")?.to_owned());
            let name = tauri::async_runtime::spawn_blocking({
                let peer = peer.clone();
                move || handle.state::<crate::remote::service::Service>().accept_pair_back(&peer, &offer)
            })
            .await
            .map_err(crate::journal::because("workerUnavailable"))??;
            // Nobody touched this device, so the bell says what changed.
            inbox::record(
                app,
                inbox::NewEntry {
                    kind: inbox::Kind::Info,
                    key: "pairedBack".into(),
                    params: [("name".to_owned(), inbox::preview(&name)), (inbox::ITEM_PARAM.to_owned(), peer)].into(),
                    route: Some("devices".into()),
                    live: false,
                },
                inbox::Alert::No,
                inbox::Repeat::Replace,
            );
            let _ = tauri::Emitter::emit_to(app, "main", "peers-changed", ());
            Ok(Value::Null)
        }
        // Forgetting a device, and bringing back or dropping one forgotten while it was out of reach.
        request @ (Request::ForgetDevice { .. } | Request::UndoForgetDevice { .. } | Request::DropForgetDevice { .. }) => {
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
                        let controlled_here = service.peer_name(&id).is_some();
                        let forgotten = service.forget_device(&id);
                        // It no longer controls this device either: what its access left here goes, as when it is removed.
                        if controlled_here && service.peer_name(&id).is_none() {
                            crate::actions::forget_peer(&app, Some(&id));
                            crate::remote::mailbox::forget(&app, &crate::remote::mailbox::Party::Peer(id.clone()));
                            let _ = tauri::Emitter::emit_to(&app, "main", crate::remote::hub_channels::CHANGED_EVENT, ());
                        }
                        // The window of a device that is forgotten has nothing left to talk to.
                        crate::remote::window::close(&app, &id);
                        // So are the transfers that were on their way to it, and its mailbox.
                        crate::remote::mailbox::forget(&app, &crate::remote::mailbox::Party::Device(id.clone()));
                        app.state::<crate::remote::transfers::Transfers>().stop_device(&id);
                        forgotten.map(Some)
                    }
                })
                .await
                .map_err(crate::journal::because("workerUnavailable"))??,
            );
        }
        Request::CutAllAccess => {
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
            .map_err(crate::journal::because("workerUnavailable"))?
            .map(|()| Value::Null);
        }
        _ => Err("badRequest"),
    }
}

/// Ends what a device started here with the capabilities that it lost.
pub(crate) fn access_lost(app: &AppHandle, id: &str, lost: &[Capability]) {
    // A device that lost Actions keeps no schedule and no run.
    if lost.contains(&Capability::Actions) {
        crate::actions::forget_peer(app, Some(id));
    }
    // A device that lost the mailbox finds nothing waiting for it any more.
    if lost.contains(&Capability::Mailbox) {
        if let Some(mailbox) = app.try_state::<crate::remote::mailbox::Shared>() {
            mailbox.revoke_peer(id);
        }
    }
    if lost.contains(&Capability::Hub) {
        let _ = tauri::Emitter::emit_to(app, "main", crate::remote::hub_channels::CHANGED_EVENT, ());
    }
}

/// Who answers, what the caller may do here, and the version. It runs commands that name this
/// device, so it stays off the main thread.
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
        .map_err(crate::journal::because("workerUnavailable"))??;
    let system = app.state::<crate::platform::System>().facts();
    let can = system.can;
    let offered = |capability: &Capability| capability.exists(&can);
    // The update that waits here, and the seconds until this device restarts by itself to install it.
    let update = app.try_state::<crate::update_note::UpdateNote>().map_or(Value::Null, |note| note.value());
    json(serde_json::json!({
        "device": { "id": own.id.as_str(), "name": own.name, "kind": own.kind },
        // `capabilities` names what the level grants. The four switches stay for an older device
        // that controls this one: `control` is the Tools capability.
        "permissions": {
            "control": permissions.granted.allows(Capability::Tools),
            "applications": permissions.granted.allows(Capability::Applications) && can.applications,
            "actions": permissions.granted.allows(Capability::Actions),
            "screen": permissions.screen && can.screen_sharing,
            "capabilities": Capability::ALL.into_iter().filter(|capability| permissions.granted.allows(*capability) && offered(capability)).collect::<Vec<_>>(),
        },
        // What this system can offer at all, so the other device says what is missing here instead of asking for it.
        // A version before this field offers everything.
        "offers": {
            "capabilities": Capability::ALL.into_iter().filter(offered).collect::<Vec<_>>(),
            "files": can.remote_files,
        },
        // What the window of this device leaves out there, as the panel here does.
        "system": system,
        "shell": shell,
        "version": version,
        "update": update,
        "protocol": PROTOCOL,
    }))
}
