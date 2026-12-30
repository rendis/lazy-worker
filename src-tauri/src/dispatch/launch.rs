//! Opening, copying and previewing the client of a route: the plan, a provider server, or the Pass-through of a device.

use super::*;

/// What a route's line is for: opening the client in Terminal, copying it for any terminal, or showing it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Open,
    Copy,
    Preview,
}

impl Mode {
    /// The delivery of a launch. A copy holds a token of its own, for `app`, while `scope` lasts. An
    /// opened one is written down with the saved `route` of `app`, so a restart can say it lost its way out.
    fn delivery(self, app: &str, scope: crate::providers::Scope, route: &proxy::Route) -> crate::providers::Delivery<'static> {
        use crate::providers::{Copied, Delivery, Owner};
        match self {
            Self::Open => Delivery::Open(&proxy::open_in_terminal, Some(Owner { client: app.to_owned(), route: route.clone() })),
            Self::Copy => Delivery::Copy(Copied::new(app, scope)),
            Self::Preview => Delivery::Preview,
        }
    }
}

/// The line of a client's route. `keyed` says that it holds a key of its own when copied.
pub(super) struct RouteLine {
    pub(super) shown: String,
    pub(super) secret: Option<crate::providers::Secret>,
    pub(super) session: Option<String>,
    pub(super) keyed: bool,
}

impl From<crate::providers::Line> for RouteLine {
    fn from(line: crate::providers::Line) -> Self {
        Self { shown: line.shown, secret: line.secret, session: line.session, keyed: true }
    }
}

/// The line that the saved route of the client `id` runs, to show or to copy. The plan from this Mac
/// is the command itself. Every other route needs a listener of its own and a key, which a copy gets.
pub(super) async fn route_line(
    app: &AppHandle,
    controller: &Controller,
    preferences: &Preferences,
    providers: crate::providers::Providers,
    id: &str,
    mode: Mode,
) -> Result<RouteLine, &'static str> {
    let settings = &preferences.proxy;
    let client_app = settings.apps.iter().find(|entry| entry.id == id).ok_or_else(crate::journal::missing("proxyLaunchFailed"))?;
    let line = match client_app.route.clone() {
        proxy::Route::Plan => {
            let command = proxy::plan_command(settings, id)?;
            RouteLine { shown: command, secret: None, session: None, keyed: false }
        }
        route @ (proxy::Route::DevicePlan { .. } | proxy::Route::HubPassThrough { .. }) => {
            let through = Through::of(&route).ok_or_else(crate::journal::missing("proxyLaunchFailed"))?;
            pass_through_route(app, controller, settings, id, through, mode, None).await?.ok_or_else(crate::journal::missing("proxyLaunchFailed"))?
        }
        proxy::Route::Provider { .. } | proxy::Route::DeviceProvider { .. } | proxy::Route::HubProvider { .. } => {
            provider_route(app, preferences, providers, id, None, mode).await?.ok_or_else(crate::journal::missing("proxyLaunchFailed"))?.into()
        }
    };
    Ok(line)
}

/// Opens, copies, or shows the client `id` with the provider server of its saved route, through a gateway and a token of its own.
pub(super) async fn provider_route(
    app: &AppHandle,
    preferences: &Preferences,
    providers: crate::providers::Providers,
    id: &str,
    model: Option<String>,
    mode: Mode,
) -> Result<Option<crate::providers::Line>, &'static str> {
    use crate::providers::{launch::Client, Scope};
    use crate::remote::service::Service;
    let blocking = |work: Box<dyn FnOnce() -> Result<Option<crate::providers::Line>, &'static str> + Send>| async move {
        tauri::async_runtime::spawn_blocking(work).await.map_err(crate::journal::because("workerUnavailable"))?
    };
    let client_app = preferences.proxy.apps.iter().find(|app| app.id == id).ok_or_else(crate::journal::missing("proxyLaunchFailed"))?;
    let id = id.to_owned();
    let client = match (proxy::BuiltIn::of(&client_app.id), &client_app.command) {
        // The desktop apps may not read a per-process environment, so a provider needs a command-line tool.
        (Some(proxy::BuiltIn::ClaudeApp | proxy::BuiltIn::CodexApp), _) => return Err("providerNeedsCode"),
        (Some(proxy::BuiltIn::ClaudeCode), _) => Client::ClaudeCode,
        (Some(proxy::BuiltIn::CodexCode), _) => Client::Codex,
        // A provider leaves from this Mac, so nothing fills in a Pass-through address.
        (None, Some(command)) if command.contains("{server}") => return Err("proxyNamesServer"),
        (None, Some(command)) => Client::Other(command.clone()),
        (None, None) => return Err("proxyLaunchFailed"),
    };
    let chosen = client_app.models.clone();
    let saved_route = client_app.route.clone();
    let find = |server: &str| preferences.providers.iter().find(|saved| saved.id == server).cloned().ok_or("providerInvalid");
    match client_app.route.clone() {
        proxy::Route::Provider { server } => {
            let mut server = find(&server)?;
            let model = with_client_models(&mut server, &chosen, &client, model)?;
            blocking(Box::new(move || {
                let shell = crate::actions::login_shell();
                providers.launch(&server, &client, model.as_deref(), None, &shell.to_string_lossy(), mode.delivery(&id, Scope::Here, &saved_route))
            }))
            .await
        }
        // The device says whether this Mac has Control there now, which lets it use its servers. Its key stays there.
        proxy::Route::DeviceProvider { device, server } => {
            let app = app.clone();
            blocking(Box::new(move || {
                let service = app.state::<Service>();
                let answer = service.forward(&device, &serde_json::json!({ "command": "getSharedProviders" }))?;
                let shared: super::providers::SharedProviders = serde_json::from_value(answer).map_err(|_| "remoteFailed")?;
                if !shared.control {
                    return Err("providerNotShared");
                }
                let mut stand_in = shared
                    .servers
                    .iter()
                    .find(|shared| shared.id == server)
                    .ok_or("providerNotShared")?
                    .stand_in()?;
                let model = with_client_models(&mut stand_in, &chosen, &client, model)?;
                let streams = service.device_streams()?;
                let shell = crate::actions::login_shell();
                let delivery = mode.delivery(&id, Scope::Device(device.clone()), &saved_route);
                providers.launch_device(&device, &stand_in, &client, model.as_deref(), &shell.to_string_lossy(), delivery, streams)
            }))
            .await
        }
        // The hub said what it shares, with the model names. Its key stays there, or at the device `via`
        // that serves it, which the hub bridges.
        proxy::Route::HubProvider { hub, server, via } => {
            let app = app.clone();
            blocking(Box::new(move || {
                use crate::remote::stream::Service as Shared;
                let service = app.state::<Service>();
                let shared = service.hub_share(&hub).ok_or("hubNotShared")?;
                let servers = match &via {
                    None => &shared.providers,
                    Some(via) => &shared.bridged_from(via).ok_or("hubNotShared")?.providers,
                };
                let mut stand_in = servers.iter().find(|shared| shared.id == server).ok_or("hubNotShared")?.stand_in()?;
                let model = with_client_models(&mut stand_in, &chosen, &client, model)?;
                let shell = crate::actions::login_shell();
                let shared_service = match &via {
                    None => Shared::Provider(server.clone()),
                    Some(via) => Shared::bridged(via, Shared::Provider(server.clone())),
                };
                let scope = Scope::Hub { hub: hub.clone(), service: shared_service.argument() };
                let delivery = mode.delivery(&id, scope, &saved_route);
                providers.launch_device(&hub, &stand_in, &client, model.as_deref(), &shell.to_string_lossy(), delivery, service.hub_streams_via(via)?)
            }))
            .await
        }
        proxy::Route::Plan | proxy::Route::DevicePlan { .. } | proxy::Route::HubPassThrough { .. } => {
            Err("providerInvalid")
        }
    }
}

/// How a client leaves through a Pass-through over SSH: the Code form or a command of the user's own
/// takes the proxy key of its launch. A desktop app cannot.
enum PassThroughForm {
    Keyed(crate::providers::launch::Client),
    Desktop,
}

/// The form and the name of the client `id` for a launch through a Pass-through over SSH.
fn pass_through_form(settings: &proxy::ProxySettings, id: &str) -> Result<(PassThroughForm, String), &'static str> {
    use crate::providers::launch::Client;
    let client_app = settings.apps.iter().find(|entry| entry.id == id).ok_or_else(crate::journal::missing("proxyLaunchFailed"))?;
    let form = match (proxy::BuiltIn::of(&client_app.id), &client_app.command) {
        // `open` gives the proxy to the app itself.
        (Some(proxy::BuiltIn::ClaudeApp | proxy::BuiltIn::CodexApp), _) => PassThroughForm::Desktop,
        (Some(proxy::BuiltIn::ClaudeCode), _) => PassThroughForm::Keyed(Client::ClaudeCode),
        (Some(proxy::BuiltIn::CodexCode), _) => PassThroughForm::Keyed(Client::Codex),
        (None, Some(command)) if command.contains("{server}") => return Err("proxyNamesServer"),
        (None, Some(command)) => PassThroughForm::Keyed(Client::Other(command.clone())),
        (None, None) => return Err("proxyLaunchFailed"),
    };
    Ok((form, client_app.name.clone()))
}

/// Where a client's own plan leaves through a Pass-through over SSH.
pub(super) enum Through {
    /// A paired device that this Mac controls.
    Device(String),
    /// The hub that controls this device, over the links it opened here: this device never
    /// connects to the hub. With a second id, the Pass-through of that other device, which the hub
    /// bridges.
    Hub(String, Option<String>),
}

impl Through {
    /// The place of a saved route that leaves through a Pass-through over SSH.
    pub(super) fn of(route: &proxy::Route) -> Option<Self> {
        match route {
            proxy::Route::DevicePlan { device } => Some(Self::Device(device.clone())),
            proxy::Route::HubPassThrough { hub, via } => Some(Self::Hub(hub.clone(), via.clone())),
            _ => None,
        }
    }

    /// Whether the place allows this Pass-through now and has it on. A device is asked; a hub said what it shares. The
    /// link of a hub may be down: the streams of the launch wait for it.
    pub(super) fn check(&self, service: &crate::remote::service::Service) -> Result<(), &'static str> {
        match self {
            Self::Hub(hub, via) => service.hub_pass_through_service(hub, via.as_deref()).map(drop),
            Self::Device(device) => {
                let answer = service.forward(device, &serde_json::json!({ "command": "getSharedProviders" }))?;
                let shared: super::providers::SharedProviders = serde_json::from_value(answer).map_err(|_| "remoteFailed")?;
                if !shared.use_pass_through.unwrap_or(shared.control) {
                    return Err("passThroughNeedsControl");
                }
                if !shared.pass_through {
                    return Err("passThroughOffOn");
                }
                Ok(())
            }
        }
    }

    /// The name that this device knows the place by.
    pub(super) fn name(&self, service: &crate::remote::service::Service) -> String {
        match self {
            Self::Device(device) => service.device(device).map(|found| found.name).unwrap_or_else(|| device.clone()),
            Self::Hub(hub, via) => via
                .as_ref()
                .and_then(|via| service.hub_share(hub)?.bridged_from(via).map(|bridged| bridged.name.clone()))
                .or_else(|| service.peer_name(hub))
                .unwrap_or_else(|| hub.clone()),
        }
    }
}

/// Opens, copies, or shows a client whose plan leaves through the Pass-through of a device or of the
/// hub. A device says whether this Mac has Control there and whether its Pass-through is on, and a
/// hub said what it shares. A desktop app cannot pass the proxy key of a launch, so it gets the
/// keyless listener, which only opening gives. A preview asks nobody.
pub(super) async fn pass_through_route(
    app: &AppHandle,
    controller: &Controller,
    settings: &proxy::ProxySettings,
    id: &str,
    through: Through,
    mode: Mode,
    permit: Option<super::app_guard::LaunchPermit>,
) -> Result<Option<RouteLine>, &'static str> {
    let (app, settings, id) = (app.clone(), settings.clone(), id.to_owned());
    let providers = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.providers.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let service = app.state::<crate::remote::service::Service>();
        if mode != Mode::Preview {
            through.check(&service)?;
        }
        let opened = open_through(&service, &providers, &settings, &id, through, mode, permit)?;
        // The client opened, so the bell no longer says that it could not.
        if let (Mode::Open, Some(entry)) = (mode, settings.apps.iter().find(|entry| entry.id == id)) {
            inbox::end(&app, "proxyStartupFailed", |params| params.get("name") == Some(&entry.name));
        }
        Ok(opened)
    })
    .await
    .map_err(crate::journal::because("proxyLaunchFailed"))?
}

/// The work of `pass_through_route` once the place was asked (`Through::check`). It blocks.
pub(super) fn open_through(
    service: &crate::remote::service::Service,
    providers: &crate::providers::Providers,
    settings: &proxy::ProxySettings,
    id: &str,
    through: Through,
    mode: Mode,
    permit: Option<super::app_guard::LaunchPermit>,
) -> Result<Option<RouteLine>, &'static str> {
    use crate::providers::Scope;
    use crate::remote::stream::Service as Shared;
    let (form, name) = pass_through_form(settings, id)?;
    let saved_route = settings.apps.iter().find(|entry| entry.id == id).map(|entry| entry.route.clone()).ok_or_else(crate::journal::missing("proxyLaunchFailed"))?;
    let (place, streams, scope) = match through {
        Through::Hub(hub, via) => {
            let shared_service = via.as_deref().map_or(Shared::PassThrough, |via| Shared::bridged(via, Shared::PassThrough));
            let scope = Scope::Hub { hub: hub.clone(), service: shared_service.argument() };
            (hub, service.hub_streams_via(via)?, scope)
        }
        Through::Device(device) => {
            let scope = Scope::Device(device.clone());
            (device, service.device_streams()?, scope)
        }
    };
    match (form, mode) {
        (PassThroughForm::Keyed(client), _) => {
            let shell = crate::actions::login_shell();
            let line = providers.launch_pass_through(&place, &client, &shell.to_string_lossy(), mode.delivery(id, scope, &saved_route), streams)?;
            Ok(line.map(RouteLine::from))
        }
        (PassThroughForm::Desktop, Mode::Open) => {
            let guarded = permit.map(|p| {
                let flag = p.grace_flag();
                (Box::new(p) as Box<dyn Send>, flag)
            });
            providers
                .launch_pass_through_app(
                    &place,
                    crate::providers::Owner { client: id.to_owned(), route: saved_route },
                    &name,
                    std::sync::Arc::new(proxy::SystemDesktop),
                    streams,
                    guarded,
                )
                .map(|()| None)
        }
        (PassThroughForm::Desktop, Mode::Preview) => {
            let shown = proxy::desktop_line(id).ok_or_else(crate::journal::missing("proxyLaunchFailed"))?;
            Ok(Some(RouteLine { shown, secret: None, session: None, keyed: false }))
        }
        // The keyless listener of a desktop app lives with that app's process, so a line cannot hold it.
        (PassThroughForm::Desktop, Mode::Copy) => Err("copyNeedsCode"),
    }
}

/// Where a launch from before a restart leaves through, as a new launch reaches it: a device that
/// this Mac still controls, or a hub that still has Control here. The device or the hub checks
/// Control and its share again on each connection.
pub(crate) fn restore_place(
    service: &crate::remote::service::Service,
    route: &proxy::Route,
) -> Result<(String, std::sync::Arc<dyn crate::providers::DeviceStreams>), &'static str> {
    match route {
        proxy::Route::DevicePlan { device } => {
            service.device(device).ok_or("restartRouteGone")?;
            Ok((device.clone(), service.device_streams()?))
        }
        proxy::Route::HubPassThrough { hub, via } => {
            if !service.hub_controls(hub) {
                return Err("restartRouteGone");
            }
            Ok((hub.clone(), service.hub_streams_via(via.clone())?))
        }
        _ => Err("restartRouteChanged"),
    }
}

/// Startup Quick start for the clients that leave through the Pass-through of a paired device. It
/// opens each as Start selected does, and puts a failure, such as a device that is offline, in the bell.
pub(crate) async fn quick_start_through_devices(app: AppHandle, clients: Vec<(String, String)>) {
    use crate::remote::service::Service;
    /// How long it waits for the hub to say what it shares.
    const HUB_SHARE_WAIT: std::time::Duration = std::time::Duration::from_secs(60);
    let controller = app.state::<Controller>().inner().clone();
    for (id, device) in clients {
        let Ok(settings) = controller.lock().map(|tools| tools.activity.preferences().proxy) else {
            return;
        };
        let Some(entry) = settings.apps.iter().find(|entry| entry.id == id) else { continue };
        let Some(through) = Through::of(&entry.route) else { continue };
        if matches!(through, Through::Hub(..)) {
            // The hub tells this device what it shares once it reaches it, a moment after launch.
            let deadline = std::time::Instant::now() + HUB_SHARE_WAIT;
            while app.state::<Service>().hub_share(&device).is_none() && std::time::Instant::now() < deadline {
                // It holds no thread of the runtime.
                let _ = tauri::async_runtime::spawn_blocking(|| std::thread::sleep(std::time::Duration::from_millis(500))).await;
            }
        }
        let place = through.name(&app.state::<Service>());
        let Err(code) = pass_through_route(&app, &controller, &settings, &id, through, Mode::Open, None).await else {
            continue;
        };
        inbox::record(&app, startup_failure(&entry.name, &place, code), inbox::Alert::No, inbox::Repeat::Replace);
    }
}

/// The bell entry of a client that startup Quick start could not open: its name, and why as the detail.
pub(super) fn startup_failure(name: &str, device: &str, code: &str) -> inbox::NewEntry {
    inbox::NewEntry {
        kind: inbox::Kind::Error,
        key: "proxyStartupFailed".into(),
        params: [("name".to_owned(), name.to_owned()), ("device".to_owned(), device.to_owned()), ("detail".to_owned(), code.to_owned())].into(),
        route: Some("proxy".into()),
        live: false,
    }
}

/// Puts the models a client chose over the ones its provider server sets. An empty name keeps the
/// server's. Answers the model of a command of the user's own: the one the request names, else the saved one.
pub(super) fn with_client_models(
    server: &mut ProviderServer,
    chosen: &proxy::ClientModels,
    client: &crate::providers::launch::Client,
    model: Option<String>,
) -> Result<Option<String>, &'static str> {
    use crate::providers::launch::Client;
    let pairs: Vec<(&mut String, &String)> = match client {
        Client::ClaudeCode => vec![
            (&mut server.models.opus, &chosen.opus),
            (&mut server.models.sonnet, &chosen.sonnet),
            (&mut server.models.haiku, &chosen.haiku),
        ],
        Client::Codex => vec![(&mut server.models.codex, &chosen.model)],
        Client::Other(_) => Vec::new(),
    };
    for (model, chosen) in pairs {
        if !chosen.is_empty() {
            crate::providers::check_model(chosen)?;
            model.clone_from(chosen);
        }
    }
    let model = model.filter(|model| !model.is_empty()).or_else(|| Some(chosen.model.clone()).filter(|model| !model.is_empty()));
    Ok(if matches!(client, Client::Other(_)) { model } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_client_choice_of_models_goes_over_the_servers_own() {
        use crate::providers::launch::Client;
        let mut server: ProviderServer = serde_json::from_value(json!({
            "id": "p-0a1b2c3d4e5f", "template": "kimi", "name": "Kimi", "icon": "kimi", "port": 8900,
            "anthropicUrl": "https://api.moonshot.ai/anthropic", "responsesUrl": "https://api.moonshot.ai/v1",
            "models": {"opus": "kimi-k3", "sonnet": "kimi-k3", "haiku": "kimi-k3", "codex": "kimi-k3"}
        }))
        .unwrap();
        let chosen = proxy::ClientModels { opus: "kimi-k3.1-pro".into(), sonnet: String::new(), haiku: String::new(), model: "kimi-mini".into() };
        let mut claude = server.clone();
        assert_eq!(with_client_models(&mut claude, &chosen, &Client::ClaudeCode, None), Ok(None));
        assert_eq!((claude.models.opus.as_str(), claude.models.sonnet.as_str()), ("kimi-k3.1-pro", "kimi-k3"));
        let mut codex = server.clone();
        assert_eq!(with_client_models(&mut codex, &chosen, &Client::Codex, None), Ok(None));
        assert_eq!(codex.models.codex, "kimi-mini");
        // A command of the user's own takes the model of the request, else the saved one.
        let other = Client::Other("aider".into());
        assert_eq!(with_client_models(&mut server, &chosen, &other, Some("typed".into())), Ok(Some("typed".into())));
        assert_eq!(with_client_models(&mut server, &chosen, &other, None), Ok(Some("kimi-mini".into())));
        let bad = proxy::ClientModels { opus: "bad model".into(), ..chosen };
        assert_eq!(with_client_models(&mut server, &bad, &Client::ClaudeCode, None), Err("providerModelInvalid"));
    }

    #[test]
    fn a_client_that_startup_quick_start_could_not_open_through_a_device_goes_to_the_bell() {
        let entry = startup_failure("Claude", "Studio", "passThroughOffOn");
        assert_eq!((entry.kind, entry.key.as_str(), entry.route.as_deref()), (inbox::Kind::Error, "proxyStartupFailed", Some("proxy")));
        assert_eq!(entry.params.get("name").map(String::as_str), Some("Claude"));
        assert_eq!(entry.params.get("device").map(String::as_str), Some("Studio"));
        assert_eq!(entry.params.get("detail").map(String::as_str), Some("passThroughOffOn"));
    }
}
