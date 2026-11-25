mod apps;
mod server;

pub use apps::{check_server, detect, launch, network, open_in_terminal};
pub use server::{LogEntry, Peer};

use serde::{Deserialize, Serialize};
use server::Server;
use std::{net::IpAddr, time::Instant};

const DEFAULT_PORT: u16 = 8899;
const MAX_ALLOWED: usize = 64;
const MAX_APPS: usize = 32;
const MAX_COMMAND: usize = 2000;

#[derive(Clone, Copy, PartialEq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    #[default]
    Server,
    Client,
}

/// The form of a built-in tool: its desktop app or its command-line program.
#[derive(Clone, Copy, PartialEq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Variant {
    #[default]
    App,
    Code,
}

/// Where a client's requests go: who answers, and the computer they leave from.
/// Change it only through `SaveProxyApps`, which only the person at this device may send.
#[derive(Clone, Debug, PartialEq, Default, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Route {
    /// The tool's own plan, straight from this Mac.
    #[default]
    Plan,
    /// The tool's own plan, through the Pass-through at the typed server address of the Client view.
    /// Temporary: the Pass-through of a paired device, reached over SSH, replaces it.
    PassThrough,
    /// A provider server of this Mac.
    Provider { server: String },
    /// The tool's own plan, through the Pass-through of a paired device. Not offered yet.
    DevicePlan { device: String },
    /// A provider server of a paired device. Not offered yet.
    DeviceProvider { device: String, server: String },
}

impl Route {
    /// Keeps a route whose ids are well formed. Any other falls back to the plan from this Mac.
    fn sanitized(self) -> Self {
        let valid = match &self {
            Self::Plan | Self::PassThrough => true,
            Self::Provider { server } => is_slug(server),
            Self::DevicePlan { device } => is_device(device),
            Self::DeviceProvider { device, server } => is_device(device) && is_slug(server),
        };
        if valid { self } else { Self::Plan }
    }

    pub fn is_provider(&self) -> bool {
        matches!(self, Self::Provider { .. } | Self::DeviceProvider { .. })
    }
}

/// A device id, as `remote::identity::DeviceId::parse` accepts it.
fn is_device(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// How a client reached its own service before `Route`. Read for migration only.
#[derive(Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Connection {
    Direct,
    /// A client saved before this choice existed always went through the proxy.
    #[default]
    Proxy,
}

/// The models a client asks a provider for. An empty name keeps the one the provider server sets.
#[derive(Clone, Debug, PartialEq, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClientModels {
    pub opus: String,
    pub sonnet: String,
    pub haiku: String,
    /// The Codex model, or the `LW_MODEL` of a command of the user's own.
    pub model: String,
}

/// Letters, digits, and the few signs that model ids use, as `providers::settings::check_model` accepts.
fn is_model(text: &str) -> bool {
    text.len() <= 128
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-:/@[]~+".contains(&byte))
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyApp {
    pub id: String,
    pub name: String,
    pub icon: String,
    /// `None` keeps the built-in command. `{server}` stands for the server address.
    pub command: Option<String>,
    #[serde(default)]
    pub quick_start: bool,
    #[serde(default)]
    pub variant: Variant,
    #[serde(default)]
    pub route: Route,
    #[serde(default)]
    pub models: ClientModels,
}

impl ProxyApp {
    fn built_in(id: &str, name: &str, icon: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            icon: icon.into(),
            command: None,
            quick_start: false,
            variant: Variant::default(),
            route: Route::default(),
            models: ClientModels::default(),
        }
    }
}

/// A client as the preferences may hold it: with its route, or with the connection and provider
/// that came before the route. Only reading uses it, so the old fields are never written again.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedApp {
    id: String,
    name: String,
    icon: String,
    command: Option<String>,
    #[serde(default)]
    quick_start: bool,
    #[serde(default)]
    variant: Variant,
    #[serde(default)]
    route: Option<Route>,
    #[serde(default)]
    connection: Connection,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    models: ClientModels,
}

impl SavedApp {
    /// A provider answered on this Mac, and its connection is dropped. Otherwise Proxy went through
    /// the typed address, which counts only when it is one. Direct, or no address, is the plan from this Mac.
    fn into_app(self, has_server: bool) -> ProxyApp {
        let route = self.route.unwrap_or(match (self.provider, self.connection) {
            (Some(server), _) => Route::Provider { server },
            (None, Connection::Proxy) if has_server => Route::PassThrough,
            (None, _) => Route::Plan,
        });
        ProxyApp {
            id: self.id,
            name: self.name,
            icon: self.icon,
            command: self.command,
            quick_start: self.quick_start,
            variant: self.variant,
            route,
            models: self.models,
        }
    }
}

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxySettings {
    pub role: Role,
    pub port: u16,
    pub allowed: Vec<String>,
    pub server: String,
    pub apps: Vec<ProxyApp>,
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            role: Role::default(),
            port: DEFAULT_PORT,
            allowed: Vec::new(),
            server: String::new(),
            apps: vec![
                ProxyApp::built_in("claude", "Claude", "sparkles"),
                ProxyApp::built_in("codex", "Codex", "terminal"),
            ],
        }
    }
}

impl<'de> Deserialize<'de> for ProxySettings {
    /// Reads saved settings, and moves clients saved before `Route` to a route.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        struct Saved {
            role: Role,
            port: u16,
            allowed: Vec<String>,
            server: String,
            apps: Option<Vec<SavedApp>>,
        }
        impl Default for Saved {
            fn default() -> Self {
                Self { role: Role::default(), port: DEFAULT_PORT, allowed: Vec::new(), server: String::new(), apps: None }
            }
        }
        let saved = Saved::deserialize(deserializer)?;
        let has_server = apps::valid_server(saved.server.trim());
        Ok(Self {
            role: saved.role,
            port: saved.port,
            allowed: saved.allowed,
            server: saved.server,
            apps: match saved.apps {
                Some(apps) => apps.into_iter().map(|app| app.into_app(has_server)).collect(),
                None => Self::default().apps,
            },
        })
    }
}

fn is_slug(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

impl ProxySettings {
    /// Keeps only values the server and the launcher can use.
    pub fn sanitize(&mut self) {
        if self.port < 1024 {
            self.port = DEFAULT_PORT;
        }
        let mut allowed: Vec<String> = Vec::new();
        for address in self.allowed_addresses() {
            let address = address.to_string();
            if !allowed.contains(&address) && allowed.len() < MAX_ALLOWED {
                allowed.push(address);
            }
        }
        self.allowed = allowed;
        self.server = self.server.trim().chars().take(255).collect();

        let mut apps: Vec<ProxyApp> = Vec::new();
        for mut app in std::mem::take(&mut self.apps) {
            app.name = app.name.trim().chars().take(60).collect();
            app.command = app
                .command
                .map(|command| command.trim().to_owned())
                .filter(|command| !command.is_empty() && command.len() <= MAX_COMMAND);
            app.route = std::mem::take(&mut app.route).sanitized();
            // A desktop app may not read a provider's address, so a built-in tool needs its Code form for one.
            if app.route.is_provider() && app.variant == Variant::App && app.command.is_none() {
                app.route = Route::Plan;
            }
            let models = &mut app.models;
            for model in [&mut models.opus, &mut models.sonnet, &mut models.haiku, &mut models.model] {
                *model = model.trim().to_owned();
                if !is_model(model) {
                    model.clear();
                }
            }
            let usable = is_slug(&app.id)
                && is_slug(&app.icon)
                && !app.name.is_empty()
                && (app.command.is_some() || apps::built_in(&app.id, app.variant, false).is_some())
                && apps.iter().all(|other| other.id != app.id);
            if usable && apps.len() < MAX_APPS {
                apps.push(app);
            }
        }
        for built_in in Self::default().apps.into_iter().rev() {
            if apps.iter().all(|app| app.id != built_in.id) {
                apps.insert(0, built_in);
            }
        }
        self.apps = apps;
    }

    /// Forgets a provider server of this Mac that no longer exists, so a client falls back to its own plan.
    pub fn keep_providers(&mut self, exists: impl Fn(&str) -> bool) {
        for app in &mut self.apps {
            if matches!(&app.route, Route::Provider { server } if !exists(server)) {
                app.route = Route::Plan;
            }
        }
    }

    fn allowed_addresses(&self) -> Vec<IpAddr> {
        self.allowed
            .iter()
            .filter_map(|address| address.trim().parse::<IpAddr>().ok())
            .map(|address| address.to_canonical())
            .collect()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub mode: &'static str,
    pub supported: bool,
    pub seconds_left: Option<u64>,
    pub elapsed_seconds: Option<u64>,
    pub error: Option<&'static str>,
}

struct Session {
    server: Server,
    started_at: Instant,
}

pub struct Proxy {
    session: Option<Session>,
    error: Option<&'static str>,
}

impl Proxy {
    pub fn new() -> Self {
        Self {
            session: None,
            error: None,
        }
    }

    pub fn status(&mut self) -> Status {
        if self
            .session
            .as_ref()
            .is_some_and(|session| !session.server.is_running())
        {
            self.session = None;
            self.error = Some("proxyExited");
        }
        Status {
            mode: if self.session.is_some() { "manual" } else { "off" },
            supported: true,
            seconds_left: None,
            elapsed_seconds: self
                .session
                .as_ref()
                .map(|session| session.started_at.elapsed().as_secs()),
            error: self.error,
        }
    }

    pub fn set_active(&mut self, active: bool, settings: &ProxySettings) {
        if !active {
            self.session = None;
            self.error = None;
        } else if self.status().mode == "off" {
            self.start(settings, Instant::now());
        }
    }

    /// Applies saved settings to a running server. A new port needs a new listener.
    pub fn apply_settings(&mut self, settings: &ProxySettings) {
        let Some(session) = &self.session else {
            return;
        };
        if session.server.port() == settings.port {
            session.server.set_allowed(settings.allowed_addresses());
            return;
        }
        let started_at = session.started_at;
        self.session = None;
        self.start(settings, started_at);
    }

    pub fn peers(&self) -> Vec<Peer> {
        self.session
            .as_ref()
            .map(|session| session.server.peers())
            .unwrap_or_default()
    }

    pub fn log(&self) -> Vec<LogEntry> {
        self.session
            .as_ref()
            .map(|session| session.server.log())
            .unwrap_or_default()
    }

    fn start(&mut self, settings: &ProxySettings, started_at: Instant) {
        match Server::start(settings.port, settings.allowed_addresses()) {
            Ok(server) => {
                self.error = None;
                self.session = Some(Session { server, started_at });
            }
            Err(error) => self.error = Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn old_preferences_get_the_default_proxy_settings() {
        let settings: ProxySettings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.port, 8899);
        assert!(settings.role == Role::Server);
        assert_eq!(
            settings.apps.iter().map(|app| app.id.as_str()).collect::<Vec<_>>(),
            ["claude", "codex"]
        );
    }

    #[test]
    fn sanitizing_drops_what_the_server_and_launcher_cannot_use() {
        let mut settings: ProxySettings = serde_json::from_str(
            r#"{
                "port": 80,
                "allowed": ["192.168.1.33", "not an address", "192.168.1.33", "::ffff:10.0.0.2"],
                "server": "  studio.local:8899 ",
                "apps": [
                    {"id": "custom-a", "name": " Gemini ", "icon": "bot", "command": " gemini "},
                    {"id": "custom-b", "name": "No command", "icon": "bot", "command": "  "},
                    {"id": "Bad Id", "name": "Bad", "icon": "bot", "command": "x"},
                    {"id": "codex", "name": "Codex", "icon": "terminal", "command": null, "quickStart": true, "variant": "code"}
                ]
            }"#,
        )
        .unwrap();
        settings.sanitize();
        assert_eq!(settings.port, 8899);
        assert_eq!(settings.allowed, ["192.168.1.33", "10.0.0.2"]);
        assert_eq!(settings.server, "studio.local:8899");
        let apps: Vec<_> = settings
            .apps
            .iter()
            .map(|app| (app.id.as_str(), app.name.as_str(), app.command.as_deref(), app.quick_start))
            .collect();
        assert_eq!(
            apps,
            [
                ("claude", "Claude", None, false),
                ("custom-a", "Gemini", Some("gemini"), false),
                ("codex", "Codex", None, true),
            ]
        );
        assert!(settings.apps[0].variant == Variant::App);
        assert!(settings.apps[2].variant == Variant::Code);
    }

    fn routes(settings: &ProxySettings) -> Vec<Route> {
        settings.apps.iter().map(|app| app.route.clone()).collect()
    }

    const DEVICE: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn clients_saved_before_the_route_move_to_one() {
        let saved = |server: &str| {
            serde_json::from_value::<ProxySettings>(serde_json::json!({
                "server": server,
                "apps": [
                    {"id": "claude", "name": "Claude", "icon": "sparkles", "command": null, "connection": "direct"},
                    {"id": "codex", "name": "Codex", "icon": "terminal", "command": null, "connection": "proxy"},
                    {"id": "custom-a", "name": "Old", "icon": "bot", "command": "aider"},
                    {"id": "custom-b", "name": "Kimi", "icon": "bot", "command": "aider", "variant": "code",
                     "connection": "proxy", "provider": "p-kimi"},
                    {"id": "custom-c", "name": "Kimi", "icon": "bot", "command": "aider", "variant": "code",
                     "connection": "direct", "provider": "p-kimi"}
                ]
            }))
            .unwrap()
        };
        let provider = Route::Provider { server: "p-kimi".into() };
        // Direct is the plan from this Mac. Proxy, or no choice at all, goes through the typed address.
        // A provider keeps answering on this Mac, and its connection is dropped.
        assert_eq!(
            routes(&saved("studio.local:8899")),
            [Route::Plan, Route::PassThrough, Route::PassThrough, provider.clone(), provider.clone()]
        );
        // Without a usable address, nothing went through a Pass-through, so the plan leaves from this Mac.
        assert_eq!(routes(&saved("studio.local")), [Route::Plan, Route::Plan, Route::Plan, provider.clone(), provider]);
        // The old fields are read, never written again.
        let written = serde_json::to_value(saved("studio.local:8899")).unwrap();
        let codex = &written["apps"][1];
        assert_eq!(codex["route"], serde_json::json!({"kind": "passThrough"}));
        assert!(codex.get("connection").is_none() && codex.get("provider").is_none());
        // A saved route wins over old fields.
        let settings: ProxySettings = serde_json::from_value(serde_json::json!({
            "apps": [{"id": "claude", "name": "Claude", "icon": "sparkles", "command": null,
                      "connection": "proxy", "provider": "p-kimi", "route": {"kind": "plan"}}]
        }))
        .unwrap();
        assert_eq!(settings.apps[0].route, Route::Plan);
        // New preferences start from this Mac.
        assert_eq!(routes(&ProxySettings::default()), [Route::Plan, Route::Plan]);
    }

    #[test]
    fn a_client_keeps_a_valid_route_and_valid_models_only() {
        let mut settings: ProxySettings = serde_json::from_value(serde_json::json!({
            "apps": [
                {"id": "claude", "name": "Claude", "icon": "sparkles", "command": null, "variant": "code",
                 "route": {"kind": "provider", "server": "p-0a1b2c3d4e5f"},
                 "models": {"opus": " kimi-k3[1m] ", "sonnet": "bad model; rm", "haiku": "", "model": "x"}},
                {"id": "codex", "name": "Codex", "icon": "terminal", "command": null, "variant": "code",
                 "route": {"kind": "provider", "server": "Not A Slug"}},
                {"id": "custom-a", "name": "A", "icon": "bot", "command": "aider", "route": {"kind": "devicePlan", "device": DEVICE}},
                {"id": "custom-b", "name": "B", "icon": "bot", "command": "aider",
                 "route": {"kind": "deviceProvider", "device": DEVICE, "server": "p-kimi"}},
                {"id": "custom-c", "name": "C", "icon": "bot", "command": "aider", "route": {"kind": "devicePlan", "device": "studio; rm"}},
                {"id": "custom-d", "name": "D", "icon": "bot", "command": "aider",
                 "route": {"kind": "deviceProvider", "device": DEVICE, "server": "../key"}}
            ]
        }))
        .unwrap();
        settings.sanitize();
        let claude = &settings.apps[0];
        assert_eq!(claude.route, Route::Provider { server: "p-0a1b2c3d4e5f".into() });
        assert_eq!(
            claude.models,
            ClientModels { opus: "kimi-k3[1m]".into(), sonnet: String::new(), haiku: String::new(), model: "x".into() }
        );
        assert_eq!(
            routes(&settings)[1..],
            [
                Route::Plan,
                Route::DevicePlan { device: DEVICE.into() },
                Route::DeviceProvider { device: DEVICE.into(), server: "p-kimi".into() },
                Route::Plan,
                Route::Plan,
            ]
        );
        // A provider that is gone leaves its clients on their plan. One of another device stays.
        settings.keep_providers(|id| id == "p-other");
        assert_eq!(settings.apps[0].route, Route::Plan);
        assert!(settings.apps[3].route.is_provider());
    }

    #[test]
    fn a_desktop_app_cannot_keep_a_provider_route() {
        let mut settings = ProxySettings::default();
        settings.apps[0].route = Route::Provider { server: "p-kimi".into() };
        settings.apps[1].variant = Variant::Code;
        settings.apps[1].route = Route::Provider { server: "p-kimi".into() };
        settings.sanitize();
        assert_eq!(routes(&settings), [Route::Plan, Route::Provider { server: "p-kimi".into() }]);
    }

    #[test]
    fn a_busy_port_is_reported_and_a_new_port_restarts_the_server() {
        let busy = TcpListener::bind(("::", 0))
            .or_else(|_| TcpListener::bind(("0.0.0.0", 0)))
            .unwrap();
        let mut settings = ProxySettings {
            port: busy.local_addr().unwrap().port(),
            ..ProxySettings::default()
        };
        let mut proxy = Proxy::new();
        proxy.set_active(true, &settings);
        let status = proxy.status();
        assert_eq!((status.mode, status.error), ("off", Some("proxyPortInUse")));

        // Another test can take a port between its release and its reuse, so each step may retry.
        let free_port = || {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            listener.local_addr().unwrap().port()
        };
        for _ in 0..5 {
            settings.port = free_port();
            proxy.set_active(true, &settings);
            if proxy.status().mode == "manual" {
                break;
            }
        }
        assert_eq!(proxy.status().mode, "manual");
        for _ in 0..5 {
            settings.port = free_port();
            proxy.apply_settings(&settings);
            if proxy.status().mode == "manual" {
                break;
            }
            proxy.set_active(true, &settings);
        }
        let status = proxy.status();
        assert_eq!((status.mode, status.error), ("manual", None));
        proxy.set_active(false, &settings);
        assert_eq!(proxy.status().mode, "off");
    }
}
