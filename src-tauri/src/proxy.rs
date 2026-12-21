mod apps;
mod server;

pub use apps::{desktop_bundle, BuiltIn, desktop_launch, desktop_line, detect, launch, network, open_in_terminal, plan_command, quit_running_app, running_app_pid, DesktopLaunch, Installs, SystemDesktop};
pub use server::{LogEntry, Peer, Streams};
pub(crate) use server::interfaces::own_interfaces;

use serde::{Deserialize, Serialize};
use server::Server;
use std::time::Instant;

const DEFAULT_PORT: u16 = 8899;
const MAX_APPS: usize = 32;
const MAX_COMMAND: usize = 2000;

#[derive(Clone, Copy, PartialEq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    /// "Share with my devices".
    Server,
    /// "Open my apps", what most people come for, so a new installation opens it.
    #[default]
    Client,
}

/// The form a built-in Claude or Codex had before each form became a client of its own. Read for
/// migration only.
#[derive(Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Variant {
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
    /// A provider server of this Mac.
    Provider { server: String },
    /// The tool's own plan, through the Pass-through of a paired device, over SSH.
    DevicePlan { device: String },
    /// A provider server of a paired device, over SSH.
    DeviceProvider { device: String, server: String },
    /// The tool's own plan, through the Pass-through that the hub, the device that controls this
    /// one, shares with it, over the link the hub opens here. With `via`, the Pass-through of that
    /// other device the hub controls, which the hub bridges.
    HubPassThrough {
        hub: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via: Option<String>,
    },
    /// A provider server that the hub shares with this device, the same way. Its key stays there, or
    /// at the device `via` that serves it.
    HubProvider {
        hub: String,
        server: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via: Option<String>,
    },
}

impl Route {
    /// True when its ids are well formed, as `sanitized` keeps it.
    pub fn well_formed(&self) -> bool {
        self.clone().sanitized() == *self
    }

    /// Keeps a route whose ids are well formed. Any other falls back to the plan from this Mac.
    fn sanitized(self) -> Self {
        let valid = match &self {
            Self::Plan => true,
            Self::Provider { server } => is_slug(server),
            Self::DevicePlan { device } => is_device(device),
            Self::DeviceProvider { device, server } => is_device(device) && is_slug(server),
            Self::HubPassThrough { hub, via } => is_device(hub) && is_via(hub, via),
            Self::HubProvider { hub, server, via } => is_device(hub) && is_slug(server) && is_via(hub, via),
        };
        if valid { self } else { Self::Plan }
    }
}

/// A device id, as `remote::identity::DeviceId::parse` accepts it.
fn is_device(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// No other device, or another device than the hub, which the hub bridges.
fn is_via(hub: &str, via: &Option<String>) -> bool {
    via.as_deref().is_none_or(|via| is_device(via) && via != hub)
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
    /// When on, opening this desktop app outside Lazy Worker while its saved route uses Pass-through closes and reopens it through Lazy Worker.
    #[serde(default)]
    pub enforce_app_launch: bool,
    #[serde(default)]
    pub route: Route,
    #[serde(default)]
    pub models: ClientModels,
}

impl ProxyApp {
    fn built_in(built_in: BuiltIn) -> Self {
        Self {
            id: built_in.id().into(),
            name: built_in.name().into(),
            icon: built_in.icon().into(),
            command: None,
            quick_start: false,
            enforce_app_launch: false,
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
    enforce_app_launch: bool,
    /// The form of a built-in Claude or Codex saved before each form had its own id.
    #[serde(default)]
    variant: Variant,
    /// Read as it came, because a route saved before step 4 may be `passThrough`, and one of a test
    /// build may be `hubClaudePlan`.
    #[serde(default)]
    route: Option<serde_json::Value>,
    #[serde(default)]
    connection: Connection,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    models: ClientModels,
}

impl SavedApp {
    /// A provider answered on this Mac, and its connection is dropped. A client that went through
    /// a typed Pass-through address, which is gone, leaves from this Mac and says so once: the second
    /// value is true. Proxy counted only with a usable address. Direct, or no address, is the plan too.
    fn into_app(self, has_server: bool) -> (ProxyApp, bool) {
        let (route, moved) = match self.route {
            Some(value) if value.get("kind").and_then(|kind| kind.as_str()) == Some("passThrough") => (Route::Plan, true),
            // The Claude sign-in that a hub shared is gone. Its client leaves through that hub's Pass-through.
            Some(value) if value.get("kind").and_then(|kind| kind.as_str()) == Some("hubClaudePlan") => {
                let hub = value.get("hub").and_then(|hub| hub.as_str()).unwrap_or_default().to_owned();
                (Route::HubPassThrough { hub, via: None }.sanitized(), false)
            }
            Some(value) => (serde_json::from_value(value).unwrap_or_default(), false),
            None => match (self.provider, self.connection) {
                (Some(server), _) => (Route::Provider { server }, false),
                (None, Connection::Proxy) if has_server => (Route::Plan, true),
                (None, _) => (Route::Plan, false),
            },
        };
        // A built-in Claude or Codex becomes the client of its saved form, with its route and options.
        let id = match (self.id.as_str(), self.variant) {
            ("claude", Variant::App) => BuiltIn::ClaudeApp.id().into(),
            ("claude", Variant::Code) => BuiltIn::ClaudeCode.id().into(),
            ("codex", Variant::App) => BuiltIn::CodexApp.id().into(),
            ("codex", Variant::Code) => BuiltIn::CodexCode.id().into(),
            _ => self.id,
        };
        let app = ProxyApp {
            id,
            name: self.name,
            icon: self.icon,
            command: self.command,
            quick_start: self.quick_start,
            enforce_app_launch: self.enforce_app_launch,
            route,
            models: self.models,
        };
        (app, moved)
    }
}

/// A server address of the Client view, before step 4. Read for migration only.
fn valid_server(server: &str) -> bool {
    server.rsplit_once(':').is_some_and(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok_and(|port| port != 0))
}

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxySettings {
    pub role: Role,
    /// The loopback port of this Mac's Pass-through.
    pub port: u16,
    pub apps: Vec<ProxyApp>,
    /// Whether a device with Control over this Mac may turn its Pass-through and provider servers on
    /// or off. On by default. Only the person here changes it (`SetRemotePower`).
    pub remote_power: bool,
    /// True once, when loading moved a client off the typed Pass-through address that step 4 removed.
    /// The app then says so in the bell and saves the preferences. Never saved.
    #[serde(skip)]
    pub moved: bool,
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            role: Role::default(),
            port: DEFAULT_PORT,
            remote_power: true,
            moved: false,
            apps: BuiltIn::ALL.into_iter().map(ProxyApp::built_in).collect(),
        }
    }
}

impl<'de> Deserialize<'de> for ProxySettings {
    /// Reads saved settings, and moves clients saved before `Route` to a route. The address list
    /// and the typed server address of the LAN listener are gone: their old values are ignored.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        struct Saved {
            role: Role,
            port: u16,
            server: String,
            apps: Option<Vec<SavedApp>>,
            remote_power: bool,
        }
        impl Default for Saved {
            fn default() -> Self {
                Self { role: Role::default(), port: DEFAULT_PORT, server: String::new(), apps: None, remote_power: true }
            }
        }
        let saved = Saved::deserialize(deserializer)?;
        let has_server = valid_server(saved.server.trim());
        let mut moved = false;
        let apps = match saved.apps {
            Some(apps) => apps
                .into_iter()
                .map(|app| {
                    let (app, was_moved) = app.into_app(has_server);
                    moved |= was_moved;
                    app
                })
                .collect(),
            None => Self::default().apps,
        };
        let mut settings = Self { role: saved.role, port: saved.port, apps, remote_power: saved.remote_power, moved };
        // Each form of a built-in tool is a client of its own, so the form that was not saved starts from its defaults.
        settings.arrange_built_ins();
        Ok(settings)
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
    /// Puts the built-in tools first, in their order, each with its own name and icon. A missing one
    /// starts from its defaults. The tools of the user's own follow in their saved order.
    fn arrange_built_ins(&mut self) {
        let mut saved = std::mem::take(&mut self.apps);
        let mut apps: Vec<ProxyApp> = BuiltIn::ALL
            .into_iter()
            .map(|built_in| match saved.iter().position(|app| app.id == built_in.id()) {
                Some(at) => {
                    let app = saved.remove(at);
                    ProxyApp { name: built_in.name().into(), icon: built_in.icon().into(), ..app }
                }
                None => ProxyApp::built_in(built_in),
            })
            .collect();
        apps.extend(saved);
        self.apps = apps;
    }

    /// Keeps only values the server and the launcher can use.
    pub fn sanitize(&mut self) {
        if self.port < 1024 {
            self.port = DEFAULT_PORT;
        }

        self.arrange_built_ins();
        let mut kept: Vec<ProxyApp> = Vec::new();
        for mut app in std::mem::take(&mut self.apps) {
            let built_in = BuiltIn::of(&app.id);
            app.name = app.name.trim().chars().take(60).collect();
            app.command = app
                .command
                .map(|command| command.trim().to_owned())
                .filter(|command| !command.is_empty() && command.len() <= MAX_COMMAND);
            // A built-in tool runs as it ships, so its line is the one its route runs. Only a tool of the user's own has a command.
            if built_in.is_some() {
                app.command = None;
            }
            app.route = std::mem::take(&mut app.route).sanitized();
            // A desktop app may not read a provider's address, so a provider needs a command-line tool.
            // The Pass-through of a device is the exception: a keyless listener of the launch serves it.
            if !matches!(app.route, Route::Plan | Route::DevicePlan { .. } | Route::HubPassThrough { .. })
                && built_in.is_some_and(BuiltIn::is_app)
            {
                app.route = Route::Plan;
            }
            if !built_in.is_some_and(BuiltIn::is_app) {
                app.enforce_app_launch = false;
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
                && (app.command.is_some() || built_in.is_some())
                && kept.iter().all(|other| other.id != app.id);
            if usable && kept.len() < MAX_APPS {
                kept.push(app);
            }
        }
        self.apps = kept;
    }

    /// The clients that startup Quick start opens: those it opens as a command, and apart, with their
    /// device, those that leave through the Pass-through of a paired device or of the hub, which need
    /// the remote service.
    pub fn quick_start_clients(&self) -> (Vec<String>, Vec<(String, String)>) {
        let mut here = Vec::new();
        let mut through_devices = Vec::new();
        for app in self.apps.iter().filter(|app| app.quick_start) {
            match &app.route {
                Route::DevicePlan { device: through } | Route::HubPassThrough { hub: through, .. } => {
                    through_devices.push((app.id.clone(), through.clone()));
                }
                _ => here.push(app.id.clone()),
            }
        }
        (here, through_devices)
    }

    /// Forgets a provider server of this Mac that no longer exists, so a client falls back to its own plan.
    pub fn keep_providers(&mut self, exists: impl Fn(&str) -> bool) {
        for app in &mut self.apps {
            if matches!(&app.route, Route::Provider { server } if !exists(server)) {
                app.route = Route::Plan;
            }
        }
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

    /// What serves the streams of paired devices, while the Pass-through runs. Off serves nobody.
    pub fn streams(&mut self) -> Option<Streams> {
        if self.status().mode == "off" {
            return None;
        }
        self.session.as_ref().map(|session| session.server.streams())
    }

    fn start(&mut self, settings: &ProxySettings, started_at: Instant) {
        match Server::start(settings.port) {
            Ok(server) => {
                self.error = None;
                self.session = Some(Session { server, started_at });
            }
            Err(error) => self.error = Some(error),
        }
    }
}

/// A Pass-through for the tests of other modules. `any_target` lets it reach an upstream of the test
/// on this machine, which the app's own Pass-through always refuses.
#[cfg(test)]
pub struct TestPassThrough(Server);

#[cfg(test)]
impl TestPassThrough {
    pub fn start(any_target: bool) -> Self {
        let policy = if any_target { server::Policy::any_target() } else { server::Policy::internet() };
        Self(Server::start_with(0, policy).unwrap())
    }

    pub fn streams(&self) -> Streams {
        self.0.streams()
    }

    pub fn log(&self) -> Vec<LogEntry> {
        self.0.log()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn ids(settings: &ProxySettings) -> Vec<&str> {
        settings.apps.iter().map(|app| app.id.as_str()).collect()
    }

    const BUILT_INS: [&str; 4] = ["claude-app", "claude-code", "codex-app", "codex-code"];

    #[test]
    fn old_preferences_get_the_default_proxy_settings() {
        let settings: ProxySettings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.port, 8899);
        assert!(settings.role == Role::Client);
        assert_eq!(ids(&settings), BUILT_INS);
        assert_eq!(
            settings.apps.iter().map(|app| app.name.as_str()).collect::<Vec<_>>(),
            ["Claude App", "Claude Code", "Codex App", "Codex Code"]
        );
    }

    #[test]
    fn a_saved_claude_or_codex_becomes_the_client_of_its_form_and_the_other_form_starts_from_defaults() {
        let settings: ProxySettings = serde_json::from_value(serde_json::json!({
            "apps": [
                {"id": "custom-a", "name": "Aider", "icon": "bot", "command": "aider"},
                {"id": "codex", "name": "Codex", "icon": "terminal", "command": null, "quickStart": true, "variant": "code",
                 "route": {"kind": "provider", "server": "p-kimi"}, "models": {"model": "kimi-k3"}},
                {"id": "claude", "name": "Claude", "icon": "sparkles", "command": null, "quickStart": true,
                 "route": {"kind": "devicePlan", "device": DEVICE}}
            ]
        }))
        .unwrap();
        // The built-in tools come first in their order, and a tool of the user's own keeps its place after them.
        assert_eq!(ids(&settings), [&BUILT_INS[..], &["custom-a"]].concat());
        // Claude was saved before the form existed, so it was the App. Codex was the Code form.
        let claude_app = &settings.apps[0];
        assert_eq!((claude_app.name.as_str(), claude_app.quick_start), ("Claude App", true));
        assert_eq!(claude_app.route, Route::DevicePlan { device: DEVICE.into() });
        let codex_code = &settings.apps[3];
        assert_eq!((codex_code.name.as_str(), codex_code.quick_start), ("Codex Code", true));
        assert_eq!(codex_code.route, Route::Provider { server: "p-kimi".into() });
        assert_eq!(codex_code.models.model, "kimi-k3");
        for fresh in [&settings.apps[1], &settings.apps[2]] {
            assert!(!fresh.quick_start && fresh.route == Route::Plan && fresh.command.is_none());
        }
        // The old form is read, never written again, and a second read keeps the same clients.
        let written = serde_json::to_value(&settings).unwrap();
        assert!(written["apps"].as_array().unwrap().iter().all(|app| app.get("variant").is_none()));
        let again: ProxySettings = serde_json::from_value(written).unwrap();
        assert_eq!(ids(&again), ids(&settings));
        assert_eq!(routes(&again), routes(&settings));
    }

    #[test]
    fn sanitizing_drops_what_the_server_and_launcher_cannot_use() {
        let mut settings: ProxySettings = serde_json::from_str(
            r#"{
                "port": 80,
                "allowed": ["192.168.1.33"],
                "server": "studio.local:8899",
                "apps": [
                    {"id": "custom-a", "name": " Gemini ", "icon": "bot", "command": " gemini "},
                    {"id": "custom-b", "name": "No command", "icon": "bot", "command": "  "},
                    {"id": "Bad Id", "name": "Bad", "icon": "bot", "command": "x"},
                    {"id": "codex-code", "name": "Renamed", "icon": "bot", "command": null, "quickStart": true},
                    {"id": "claude", "name": "Old", "icon": "bot", "command": "x"}
                ]
            }"#,
        )
        .unwrap();
        settings.sanitize();
        assert_eq!(settings.port, 8899);
        // The address list and the typed server address are gone, and are never written again.
        let written = serde_json::to_value(&settings).unwrap();
        assert!(written.get("allowed").is_none() && written.get("server").is_none() && written.get("moved").is_none());
        let apps: Vec<_> = settings
            .apps
            .iter()
            .map(|app| (app.id.as_str(), app.name.as_str(), app.icon.as_str(), app.command.as_deref(), app.quick_start))
            .collect();
        // A built-in tool keeps its own name and icon, and runs as it ships.
        assert_eq!(
            apps,
            [
                ("claude-app", "Claude App", "sparkles", None, false),
                ("claude-code", "Claude Code", "sparkles", None, false),
                ("codex-app", "Codex App", "terminal", None, false),
                ("codex-code", "Codex Code", "terminal", None, true),
                ("custom-a", "Gemini", "bot", Some("gemini"), false),
            ]
        );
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
        // The typed Pass-through address is gone, so every plan leaves from this Mac. A client that
        // went through it says so once. A provider keeps answering on this Mac.
        let with_address = saved("studio.local:8899");
        let plans = [Route::Plan, Route::Plan, Route::Plan, Route::Plan, Route::Plan];
        assert_eq!(routes(&with_address), [&plans[..], &[provider.clone(), provider.clone()]].concat());
        assert!(with_address.moved);
        // Without a usable address, nothing went through a Pass-through, so nothing moved.
        let without = saved("studio.local");
        assert_eq!(routes(&without), [&plans[..], &[provider.clone(), provider]].concat());
        assert!(!without.moved);
        // The old fields are read, never written again.
        let written = serde_json::to_value(saved("studio.local:8899")).unwrap();
        let codex = &written["apps"][2];
        assert_eq!(codex["id"], "codex-app");
        assert_eq!(codex["route"], serde_json::json!({"kind": "plan"}));
        assert!(codex.get("connection").is_none() && codex.get("provider").is_none());
        // A saved route wins over old fields.
        let settings: ProxySettings = serde_json::from_value(serde_json::json!({
            "apps": [{"id": "claude", "name": "Claude", "icon": "sparkles", "command": null,
                      "connection": "proxy", "provider": "p-kimi", "route": {"kind": "plan"}}]
        }))
        .unwrap();
        assert_eq!(settings.apps[0].route, Route::Plan);
        // New preferences start from this Mac.
        assert_eq!(routes(&ProxySettings::default()), [Route::Plan, Route::Plan, Route::Plan, Route::Plan]);
    }

    #[test]
    fn a_saved_pass_through_route_moves_to_the_plan_once_and_an_unknown_route_falls_back() {
        let settings: ProxySettings = serde_json::from_value(serde_json::json!({
            "server": "studio.local:8899",
            "apps": [
                {"id": "claude", "name": "Claude", "icon": "sparkles", "command": null, "route": {"kind": "passThrough"}},
                {"id": "codex", "name": "Codex", "icon": "terminal", "command": null, "route": {"kind": "somethingNew"}},
                {"id": "custom-a", "name": "A", "icon": "bot", "command": "aider", "route": {"kind": "devicePlan", "device": DEVICE}}
            ]
        }))
        .unwrap();
        assert_eq!(
            routes(&settings),
            [Route::Plan, Route::Plan, Route::Plan, Route::Plan, Route::DevicePlan { device: DEVICE.into() }]
        );
        assert!(settings.moved);
        // Saved again, it reads as the plan with nothing left to say.
        let again: ProxySettings = serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
        assert!(!again.moved);
        assert_eq!(routes(&again), routes(&settings));
    }

    #[test]
    fn a_client_keeps_a_valid_route_and_valid_models_only() {
        let mut settings: ProxySettings = serde_json::from_value(serde_json::json!({
            "apps": [
                {"id": "claude-code", "name": "Claude Code", "icon": "sparkles", "command": null,
                 "route": {"kind": "provider", "server": "p-0a1b2c3d4e5f"},
                 "models": {"opus": " kimi-k3[1m] ", "sonnet": "bad model; rm", "haiku": "", "model": "x"}},
                {"id": "codex-code", "name": "Codex Code", "icon": "terminal", "command": null,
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
        let claude = &settings.apps[1];
        assert_eq!(claude.route, Route::Provider { server: "p-0a1b2c3d4e5f".into() });
        assert_eq!(
            claude.models,
            ClientModels { opus: "kimi-k3[1m]".into(), sonnet: String::new(), haiku: String::new(), model: "x".into() }
        );
        assert_eq!(
            routes(&settings)[3..],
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
        assert_eq!(settings.apps[1].route, Route::Plan);
        assert!(matches!(settings.apps[5].route, Route::DeviceProvider { .. }));
    }

    #[test]
    fn a_desktop_app_cannot_keep_a_provider_route_but_keeps_a_device_pass_through() {
        let mut settings = ProxySettings::default();
        for app in &mut settings.apps {
            app.route = Route::Provider { server: "p-kimi".into() };
        }
        settings.sanitize();
        let provider = Route::Provider { server: "p-kimi".into() };
        assert_eq!(routes(&settings), [Route::Plan, provider.clone(), Route::Plan, provider]);
        // The Pass-through of a device serves a desktop app through a keyless listener of its launch.
        for app in &mut settings.apps {
            app.route = Route::DevicePlan { device: DEVICE.into() };
        }
        settings.sanitize();
        assert!(routes(&settings).iter().all(|route| *route == Route::DevicePlan { device: DEVICE.into() }));
    }

    #[test]
    fn a_route_to_the_hub_is_kept_only_with_valid_ids_and_a_desktop_app_keeps_only_its_pass_through() {
        let mut settings: ProxySettings = serde_json::from_value(serde_json::json!({
            "apps": [
                {"id": "claude-app", "name": "Claude App", "icon": "sparkles", "command": null, "route": {"kind": "hubPassThrough", "hub": DEVICE}},
                {"id": "codex-app", "name": "Codex App", "icon": "terminal", "command": null, "route": {"kind": "hubProvider", "hub": DEVICE, "server": "p-kimi"}},
                {"id": "codex-code", "name": "Codex Code", "icon": "terminal", "command": null, "route": {"kind": "hubProvider", "hub": DEVICE, "server": "p-kimi"}},
                {"id": "custom-a", "name": "A", "icon": "bot", "command": "aider", "route": {"kind": "hubProvider", "hub": DEVICE, "server": "p-kimi"}},
                {"id": "custom-b", "name": "B", "icon": "bot", "command": "aider", "route": {"kind": "hubPassThrough", "hub": "studio; rm"}},
                {"id": "custom-c", "name": "C", "icon": "bot", "command": "aider", "route": {"kind": "hubProvider", "hub": DEVICE, "server": "../key"}}
            ]
        }))
        .unwrap();
        settings.sanitize();
        let hub_provider = Route::HubProvider { hub: DEVICE.into(), server: "p-kimi".into(), via: None };
        assert_eq!(
            routes(&settings),
            [
                // A desktop app leaves through the hub's Pass-through with a keyless listener of its launch.
                Route::HubPassThrough { hub: DEVICE.into(), via: None },
                Route::Plan,
                // A desktop app cannot read a provider's address.
                Route::Plan,
                hub_provider.clone(),
                hub_provider,
                Route::Plan,
                Route::Plan,
            ]
        );
        settings.apps[0].quick_start = true;
        assert_eq!(settings.quick_start_clients(), (vec![], vec![("claude-app".to_owned(), DEVICE.to_owned())]));
        // A provider of this Mac that goes leaves a route to the hub alone.
        settings.keep_providers(|_| false);
        assert!(matches!(settings.apps[3].route, Route::HubProvider { .. }));
    }

    #[test]
    fn a_route_through_the_hub_to_another_device_needs_a_valid_id_that_is_not_the_hub() {
        const OTHER: &str = "fedcba9876543210fedcba9876543210";
        let bridged = Route::HubProvider { hub: DEVICE.into(), server: "p-kimi".into(), via: Some(OTHER.into()) };
        assert!(bridged.well_formed());
        assert_eq!(serde_json::to_value(&bridged).unwrap()["via"], OTHER);
        // A route saved before bridging has no `via`, and one without it writes none.
        let own: Route = serde_json::from_value(serde_json::json!({"kind": "hubPassThrough", "hub": DEVICE})).unwrap();
        assert_eq!(own, Route::HubPassThrough { hub: DEVICE.into(), via: None });
        assert!(serde_json::to_value(&own).unwrap().get("via").is_none());
        for via in [DEVICE, "studio; rm", "", "FEDCBA9876543210FEDCBA9876543210"] {
            assert!(!Route::HubPassThrough { hub: DEVICE.into(), via: Some(via.into()) }.well_formed(), "{via:?}");
            assert!(!Route::HubProvider { hub: DEVICE.into(), server: "p-kimi".into(), via: Some(via.into()) }.well_formed(), "{via:?}");
        }
    }

    #[test]
    fn a_saved_hub_sign_in_route_reads_as_the_pass_through_of_that_hub() {
        let settings: ProxySettings = serde_json::from_value(serde_json::json!({
            "apps": [
                {"id": "claude-code", "name": "Claude Code", "icon": "terminal", "command": null, "route": {"kind": "hubClaudePlan", "hub": DEVICE}},
                {"id": "custom-a", "name": "A", "icon": "bot", "command": "aider", "route": {"kind": "hubClaudePlan", "hub": "studio; rm"}}
            ]
        }))
        .unwrap();
        let hub = Route::HubPassThrough { hub: DEVICE.into(), via: None };
        assert_eq!(routes(&settings), [Route::Plan, hub.clone(), Route::Plan, Route::Plan, Route::Plan]);
        assert!(!settings.moved);
        // Saved again, it stays.
        let again: ProxySettings = serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
        assert_eq!(routes(&again), routes(&settings));
    }

    #[test]
    fn a_built_in_tool_runs_as_it_ships() {
        let mut settings = ProxySettings::default();
        settings.apps.push(ProxyApp { id: "custom-a".into(), name: "A".into(), icon: "bot".into(), command: Some("aider".into()), ..ProxyApp::built_in(BuiltIn::ClaudeCode) });
        // A command saved for a built-in tool before it became copy only is dropped.
        settings.apps[3].command = Some("codex --fast".into());
        settings.sanitize();
        assert_eq!((settings.apps[3].command.as_deref(), settings.apps[4].command.as_deref()), (None, Some("aider")));
        assert_eq!(apps::plan_command(&settings, "claude-code").unwrap(), "claude");
        settings.apps[1].route = Route::HubProvider { hub: DEVICE.into(), server: "p-kimi".into(), via: None };
        assert_eq!(apps::plan_command(&settings, "claude-code"), Err("localOnly"));
        assert_eq!(
            desktop_line("claude-app").unwrap(),
            "open -b com.anthropic.claudefordesktop --env HTTPS_PROXY=http://127.0.0.1:<port> --env HTTP_PROXY=http://127.0.0.1:<port> \
             --env NO_PROXY=localhost,127.0.0.1,::1 --args --proxy-server=http://127.0.0.1:<port> '--proxy-bypass-list=localhost;127.0.0.1;::1'"
        );
    }

    #[test]
    fn a_route_is_kept_while_its_target_is_off_offline_or_gone() {
        // Nothing here knows whether a device is online or a server of another device is on. The saved
        // choice stays, so the card can say what is wrong and work again when the target comes back.
        let kept = [
            Route::DevicePlan { device: DEVICE.into() },
            Route::DeviceProvider { device: DEVICE.into(), server: "p-kimi".into() },
            Route::HubProvider { hub: DEVICE.into(), server: "p-gone".into(), via: None },
        ];
        for route in kept {
            let mut settings = ProxySettings::default();
            settings.apps[1].route = route.clone();
            settings.sanitize();
            // A provider of this Mac that goes leaves a route to another device alone.
            settings.keep_providers(|_| false);
            let saved: ProxySettings = serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
            assert_eq!(saved.apps[1].route, route, "{route:?}");
        }
        // A server of this Mac that is off stays chosen. Only a deleted one is forgotten.
        let mut settings = ProxySettings::default();
        settings.apps[1].route = Route::Provider { server: "p-off".into() };
        settings.keep_providers(|id| id == "p-off");
        assert_eq!(settings.apps[1].route, Route::Provider { server: "p-off".into() });
    }

    #[test]
    fn remote_power_is_on_by_default_and_kept_when_turned_off() {
        assert!(ProxySettings::default().remote_power);
        let old: ProxySettings = serde_json::from_str(r#"{"port": 9000}"#).unwrap();
        assert!(old.remote_power, "preferences saved before the switch allow it");
        let settings = ProxySettings { remote_power: false, ..ProxySettings::default() };
        let saved: ProxySettings = serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
        assert!(!saved.remote_power);
    }

    #[test]
    fn startup_quick_start_opens_a_client_through_a_device_apart_from_the_others() {
        let mut settings = ProxySettings::default();
        settings.apps[0].quick_start = true;
        settings.apps[0].route = Route::DevicePlan { device: DEVICE.into() };
        settings.apps[3].quick_start = true;
        assert_eq!(settings.quick_start_clients(), (vec!["codex-code".to_owned()], vec![("claude-app".to_owned(), DEVICE.to_owned())]));
        settings.apps[0].quick_start = false;
        assert_eq!(settings.quick_start_clients(), (vec!["codex-code".to_owned()], vec![]));
    }

    #[test]
    fn a_busy_port_is_reported_and_a_new_port_restarts_the_server() {
        let busy = TcpListener::bind(("127.0.0.1", 0)).unwrap();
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
