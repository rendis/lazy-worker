//! Provider servers: their keys, gateways and models, and what a paired device reads of them.

use super::*;

/// Runs a provider request. Keys go to the Keychain and come back as `hasKey` only.
pub(super) async fn run(request: Request, origin: Origin, app: &AppHandle, controller: &Controller) -> Result<Value, &'static str> {
    use super::launch::{provider_route, route_line, Mode};
    use crate::providers;
    use crate::remote::service::Service;
    let (preferences, providers) = {
        let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
        (tools.activity.preferences(), tools.providers.clone())
    };
    let find = |id: &str| {
        preferences
            .providers
            .iter()
            .find(|server| server.id == id)
            .cloned()
            .ok_or("providerInvalid")
    };
    let blocking = |work: Box<dyn FnOnce() -> Result<Value, &'static str> + Send>| async move {
        tauri::async_runtime::spawn_blocking(work)
            .await
            .map_err(crate::journal::because("workerUnavailable"))?
    };
    match request {
        Request::GetProviderTemplates => json(providers::TEMPLATES),
        Request::GetProviderServers => {
            let servers = preferences.providers;
            blocking(Box::new(move || {
                if matches!(origin, Origin::Remote(_)) {
                    return json(providers.public(&servers));
                }
                let statuses = providers.statuses(&servers);
                let mut list = Vec::new();
                for (server, status) in servers.iter().zip(statuses) {
                    let mut value = json(server)?;
                    if let Some(object) = value.as_object_mut() {
                        object.insert("on".into(), Value::Bool(status.on));
                        object.insert("hasKey".into(), Value::Bool(providers.has_key(&server.id).unwrap_or(false)));
                        object.insert("sessions".into(), json(status.sessions)?);
                        object.insert("error".into(), json(status.error)?);
                        object.insert("elapsedSeconds".into(), json(status.elapsed_seconds)?);
                    }
                    list.push(value);
                }
                Ok(Value::Array(list))
            }))
            .await
        }
        Request::SuggestProviderPort => {
            let (servers, proxy_port) = (preferences.providers, preferences.proxy.port);
            blocking(Box::new(move || json(providers::suggest_port(&servers, proxy_port)))).await
        }
        Request::SaveProviderServer { server } => {
            let (saved, list) = {
                let mut tools = controller.lock().map_err(crate::journal::because("saveFailed"))?;
                let mut preferences = tools.activity.preferences();
                let proxy_port = preferences.proxy.port;
                let saved = providers::save(&mut preferences.providers, server, proxy_port)?;
                let list = preferences.providers.clone();
                tools.activity.save_preferences(preferences)?;
                (saved, list)
            };
            providers.apply(&list);
            app.state::<Service>().hub_changed();
            json(saved)
        }
        Request::DeleteProviderServer { id } => {
            {
                let mut tools = controller.lock().map_err(crate::journal::because("saveFailed"))?;
                let mut preferences = tools.activity.preferences();
                let before = preferences.providers.len();
                preferences.providers.retain(|server| server.id != id);
                if preferences.providers.len() == before {
                    return Err("providerInvalid");
                }
                // A client that used it falls back to its own plan.
                preferences.proxy.keep_providers(|provider| provider != id);
                tools.activity.save_preferences(preferences)?;
            }
            app.state::<Service>().hub_changed();
            blocking(Box::new(move || providers.delete_server(&id).map(|()| Value::Null))).await
        }
        Request::SetProviderKey { id, key } => {
            find(&id)?;
            blocking(Box::new(move || providers.set_key(&id, &key).map(|()| Value::Null))).await
        }
        Request::HasProviderKey { id } => {
            find(&id)?;
            blocking(Box::new(move || providers.has_key(&id).map(Value::Bool))).await
        }
        Request::DeleteProviderKey { id } => {
            find(&id)?;
            blocking(Box::new(move || providers.delete_key(&id).map(|()| Value::Null))).await
        }
        Request::TestProvider { server, key } => {
            // The draft is checked like a saved server, except for its port, which a Test does not use.
            let mut draft = server.clone();
            draft.id = String::new();
            draft.port = providers::FIRST_PORT;
            let draft = draft.validated(&[], &[])?;
            let saved = preferences.providers.iter().find(|saved| saved.id == server.id).cloned();
            blocking(Box::new(move || json(providers.test(&draft, saved.as_ref(), key.as_deref())?))).await
        }
        Request::SetProviderActive { id, active } => {
            let server = find(&id)?;
            let servers = preferences.providers.clone();
            let peer = origin.peer().map(str::to_owned);
            let app = app.clone();
            blocking(Box::new(move || {
                let outcome = if active { providers.start(&server) } else { let _: () = providers.stop(&server.id);
                Ok(()) };
                // A device that turns a gateway of this Mac on or off leaves a security event.
                if let Some(peer) = peer {
                    app.state::<Service>().record(gateway_event(&peer, &server.id, active, outcome.err().unwrap_or("ok")));
                }
                outcome?;
                json(providers.statuses(&servers))
            }))
            .await
        }
        Request::GetProviderLog => json(providers.log()),
        Request::LaunchWithProvider { id, model } => {
            provider_route(app, &preferences, providers, &id, model, Mode::Open).await.map(|_| Value::Null)
        }
        Request::PreviewProxyCommand { id } => {
            let line = route_line(app, controller, &preferences, providers, &id, Mode::Preview).await?;
            json(serde_json::json!({ "line": line.shown, "keyed": line.keyed }))
        }
        Request::CopyProxyCommand { id } => {
            let line = route_line(app, controller, &preferences, providers, &id, Mode::Copy).await?;
            // The full line goes to the pasteboard only, marked so that clipboard managers keep no copy.
            // The answer shows it with its key masked.
            let shown = line.shown.clone();
            let session = line.session.clone();
            blocking(Box::new(move || {
                match line.secret.as_ref().and_then(crate::providers::Secret::as_str) {
                    Some(full) => crate::clipboard::write_concealed(full)?,
                    None => crate::clipboard::write(&line.shown)?,
                }
                Ok(Value::Null)
            }))
            .await?;
            json(serde_json::json!({ "line": shown, "session": session }))
        }
        Request::GetProxyCopies => json(providers.copies()),
        Request::RevokeProxyCopy { id } => providers.revoke_copy(&id).map(|()| Value::Null),
        Request::GetSharedProviders => {
            // Providers covers the provider servers here, and Pass-through its Pass-through. The origin
            // comes from the peers store on each request.
            let (control, use_pass_through) = match origin {
                Origin::Local => (true, true),
                Origin::Remote(permissions) => (
                    permissions.granted.allows(Capability::Providers),
                    permissions.granted.allows(Capability::PassThrough),
                ),
            };
            let mut servers = preferences.providers;
            // A server that the person here keeps back from this device is not in its list.
            if let Some(peer) = origin.peer() {
                let service = app.state::<Service>();
                servers.retain(|server| !service.keeps_provider_back(peer, &server.id));
            }
            let pass_through = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.proxy.status().mode != "off";
            blocking(Box::new(move || {
                let remote_power = preferences.proxy.remote_power;
            json(SharedProviders { servers: providers.shared(&servers, control), pass_through, control, use_pass_through: Some(use_pass_through), remote_power })
            }))
            .await
        }
        Request::ListProviderModels { id } => {
            if origin.peer().is_some_and(|peer| app.state::<Service>().keeps_provider_back(peer, &id)) {
                return Err("notPermitted");
            }
            let server = find(&id)?;
            blocking(Box::new(move || json(providers.list_models(&server)?))).await
        }
        Request::CheckPassThrough { device, again } => {
            let app = app.clone();
            blocking(Box::new(move || {
                let service = app.state::<Service>();
                // Only a device that this Mac controls, so the kept checks stay bounded.
                service.device(&device).ok_or("notPaired")?;
                json(providers.check_pass_through(&device, again, service.device_streams()?)?)
            }))
            .await
        }
        _ => Err("badRequest"),
    }
}

/// What a paired device reads of the provider servers of this one: every server, and whether it has
/// Control here, which lets it use them and turn their gateways on or off.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SharedProviders {
    pub(super) servers: Vec<crate::providers::SharedServer>,
    pub(super) pass_through: bool,
    /// Whether the asking device may use the provider servers there (Providers). A device that
    /// answers without this field says nothing about it.
    #[serde(default)]
    pub(super) control: bool,
    /// Whether the asking device may use the Pass-through there. An older device answers without it,
    /// and then its Control covers both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) use_pass_through: Option<bool>,

    /// Whether the person there lets a device with Control turn its servers on or off. A device that
    /// answers without this field allows it, as it did before the switch.
    #[serde(default = "allowed")]
    pub(super) remote_power: bool,
}

fn allowed() -> bool {
    true
}

/// The security event of a device that turned a gateway of this Mac on or off, with the server id.
pub(super) fn gateway_event(peer: &str, server: &str, active: bool, outcome: &str) -> crate::remote::log::Entry {
    crate::remote::log::Entry::new(Some(peer), None, if active { "providerGatewayOn" } else { "providerGatewayOff" }, outcome)
        .with_detail(server)
}
