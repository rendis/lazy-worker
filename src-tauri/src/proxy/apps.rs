use super::{ProxySettings, Route};
use crate::platform::{self, AppId, AppLaunch, KnownApp, ProcessId};
use serde::Serialize;
use std::net::UdpSocket;

/// A built-in tool: Claude or Codex, as its desktop app or as its command-line program. Each one is a
/// client of its own, with its own id, route, Quick start, and models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltIn {
    ClaudeApp,
    ClaudeCode,
    CodexApp,
    CodexCode,
}

impl BuiltIn {
    /// In the order the Client view shows them, before the tools of the user's own.
    pub const ALL: [Self; 4] = [Self::ClaudeApp, Self::ClaudeCode, Self::CodexApp, Self::CodexCode];

    pub fn of(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|built_in| built_in.id() == id)
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeApp => "claude-app",
            Self::ClaudeCode => "claude-code",
            Self::CodexApp => "codex-app",
            Self::CodexCode => "codex-code",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeApp => "Claude App",
            Self::ClaudeCode => "Claude Code",
            Self::CodexApp => "Codex App",
            Self::CodexCode => "Codex Code",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::ClaudeApp | Self::ClaudeCode => "sparkles",
            Self::CodexApp | Self::CodexCode => "terminal",
        }
    }

    /// The official page that says how to install it. Fixed here: a request names the client, never an address.
    pub fn install_page(self) -> &'static str {
        match self {
            Self::ClaudeApp => "https://claude.ai/download",
            Self::ClaudeCode => "https://claude.com/product/claude-code",
            Self::CodexApp => "https://openai.com/codex",
            Self::CodexCode => "https://developers.openai.com/codex/cli",
        }
    }

    /// The command of a command-line tool. A desktop app has none: the system opens it.
    pub fn command(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode => Some("claude"),
            Self::CodexCode => Some("codex"),
            Self::ClaudeApp | Self::CodexApp => None,
        }
    }

    fn desktop(self) -> Option<KnownApp> {
        match self {
            Self::ClaudeApp => Some(KnownApp::ClaudeDesktop),
            Self::CodexApp => Some(KnownApp::CodexDesktop),
            Self::ClaudeCode | Self::CodexCode => None,
        }
    }

    /// A desktop app runs once. It cannot read a provider's address, and it cannot use a copied line.
    pub fn is_app(self) -> bool {
        self.desktop().is_some()
    }

    /// How this system names a desktop app, such as a bundle id.
    pub fn bundle(self) -> Option<&'static str> {
        self.desktop().map(platform::known_app)
    }
}

/// The name that this system gives to the desktop app of a built-in tool, as `detect` finds it.
pub fn desktop_bundle(id: &str) -> Option<&'static str> {
    BuiltIn::of(id)?.bundle()
}

/// How a desktop app opens through the Pass-through of another device: with the address of the keyless listener of its
/// launch for its Chromium interface (`args`) and for the processes it starts (`env`). Both reach only an app that is
/// not running yet.
pub fn desktop_launch(id: &str, port: u16) -> Option<AppLaunch> {
    let app = AppId::new(desktop_bundle(id)?);
    let proxy = format!("http://127.0.0.1:{port}");
    let env = [("HTTPS_PROXY", proxy.as_str()), ("HTTP_PROXY", &proxy), ("NO_PROXY", "localhost,127.0.0.1,::1")];
    Some(AppLaunch {
        app,
        env: env.map(|(name, value)| (name.to_owned(), value.to_owned())).to_vec(),
        args: vec![format!("--proxy-server={proxy}"), "--proxy-bypass-list=localhost;127.0.0.1;::1".into()],
    })
}

/// The line that opens the desktop app of `id` through a Pass-through, as the system runs it, with
/// `<port>` for the port of its listener.
pub fn desktop_line(id: &str) -> Option<String> {
    let line = platform::applications().line(&desktop_launch(id, 0)?).ok()?;
    Some(line.replace("127.0.0.1:0", "127.0.0.1:<port>"))
}

/// Opens desktop apps through the system and finds their processes.
pub struct SystemDesktop;

impl crate::providers::Desktop for SystemDesktop {
    fn pid(&self, bundle: &str) -> Option<i32> {
        running_app_pid(bundle)
    }

    fn open(&self, launch: &AppLaunch) -> Result<(), &'static str> {
        platform::applications().launch(launch).map_err(crate::journal::because("proxyLaunchFailed"))
    }

    fn quit(&self, bundle: &str, pid: i32) -> Result<(), &'static str> {
        quit_running_app(bundle, pid)
    }
}

/// What a client starts when its route leaves from this device.
enum Start {
    Desktop(AppLaunch),
    Line(String),
}

/// The command of a client whose route leaves from this Mac, as it runs.
pub fn plan_command(settings: &ProxySettings, id: &str) -> Result<String, &'static str> {
    match start(settings, id)? {
        Start::Desktop(launch) => platform::applications().line(&launch).map_err(crate::journal::because("proxyLaunchFailed")),
        Start::Line(line) => Ok(line),
    }
}

fn start(settings: &ProxySettings, id: &str) -> Result<Start, &'static str> {
    let app = settings
        .apps
        .iter()
        .find(|app| app.id == id)
        .ok_or_else(crate::journal::missing("proxyLaunchFailed"))?;
    match &app.route {
        Route::Plan => {}
        // A provider spends this device's key, so it opens through `LaunchWithProvider`, which only the person here sends.
        Route::Provider { .. } | Route::DeviceProvider { .. } | Route::HubProvider { .. } => {
            return Err("localOnly")
        }
        // The Pass-through of a device needs a relay of this launch, which `dispatch` starts.
        Route::DevicePlan { .. } | Route::HubPassThrough { .. } => return Err("passThroughNeedsLaunch"),
    }
    let built_in = BuiltIn::of(id);
    let command = match (&app.command, built_in.and_then(BuiltIn::bundle)) {
        (Some(command), _) => command.clone(),
        (None, Some(bundle)) => return Ok(Start::Desktop(AppLaunch { app: AppId::new(bundle), env: Vec::new(), args: Vec::new() })),
        (None, None) => built_in.and_then(BuiltIn::command).ok_or_else(crate::journal::missing("proxyLaunchFailed"))?.to_owned(),
    };
    // A Pass-through reaches a client through HTTPS_PROXY now, so `{server}` names nothing.
    if command.contains("{server}") {
        return Err("proxyNamesServer");
    }
    Ok(Start::Line(command))
}

pub fn launch(settings: &ProxySettings, id: &str) -> Result<(), &'static str> {
    let opened = match start(settings, id)? {
        Start::Desktop(launch) => platform::applications().launch(&launch),
        Start::Line(line) => platform::terminal().open_line(id, &line),
    };
    opened.map_err(crate::journal::because("proxyLaunchFailed"))
}

/// Runs the hand-off of a launch in a terminal, with the setup of the person, so the client is found.
pub fn open_in_terminal(name: &str, run: &crate::platform::Run) -> Result<(), &'static str> {
    crate::platform::terminal().open(name, run, crate::platform::Setup::Person).map_err(crate::journal::because("proxyLaunchFailed"))
}

#[derive(Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Installs {
    pub claude_code: bool,
    pub claude_app: bool,
    pub codex_code: bool,
    pub codex_app: bool,
    /// The desktop apps that run now. One opens once, so its Open waits until it quits.
    pub claude_app_running: bool,
    pub codex_app_running: bool,
    /// The same as `*_managed`, by the name that a window of 1.0.0-beta.56 that controls this device reads: without it,
    /// that window says that an app that runs through its route has to close and open again.
    pub claude_app_routed: bool,
    pub codex_app_routed: bool,
    /// Whether each of them was opened by Lazy Worker on its current saved route (direct or Pass-through).
    pub claude_app_managed: bool,
    pub codex_app_managed: bool,
}

pub fn detect() -> Installs {
    let (session, applications) = (platform::user_session(), platform::applications());
    let has = |built_in: BuiltIn| match (built_in.command(), built_in.bundle()) {
        (Some(command), _) => session.find_command(command).is_some(),
        (None, Some(bundle)) => applications.installed(&AppId::new(bundle)),
        (None, None) => false,
    };
    let runs = |built_in: BuiltIn| built_in.bundle().and_then(running_app_pid).is_some();
    Installs {
        claude_code: has(BuiltIn::ClaudeCode),
        claude_app: has(BuiltIn::ClaudeApp),
        codex_code: has(BuiltIn::CodexCode),
        codex_app: has(BuiltIn::CodexApp),
        claude_app_running: runs(BuiltIn::ClaudeApp),
        codex_app_running: runs(BuiltIn::CodexApp),
        ..Installs::default()
    }
}

#[derive(Serialize)]
pub struct Network {
    pub hostname: Option<String>,
    pub addresses: Vec<String>,
}

pub fn network() -> Network {
    // Connecting a UDP socket sends nothing. It only selects the outgoing interface.
    let address = UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| {
            socket.connect("192.0.2.1:9")?;
            socket.local_addr()
        })
        .ok()
        .map(|address| address.ip())
        .filter(|address| !address.is_loopback() && !address.is_unspecified());
    Network {
        hostname: crate::platform::device().local_hostname().map(|name| format!("{name}.local")),
        addresses: address.iter().map(ToString::to_string).collect(),
    }
}

/// The process of the open application with this id, while one runs. Also what Quit there of Devices reads.
pub fn running_app_pid(bundle: &str) -> Option<i32> {
    platform::applications().pid(&AppId::new(bundle)).and_then(|pid| i32::try_from(pid.0).ok())
}

/// Asks the application of this process to quit, as its Quit command does, only when it is that application.
pub fn quit_running_app(bundle: &str, pid: i32) -> Result<(), &'static str> {
    let pid = u32::try_from(pid).map_err(|_| "reopenNothing")?;
    platform::applications().quit(&AppId::new(bundle), ProcessId(pid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_from_this_device_opens_the_built_in_tool_or_the_command_as_written() {
        let mut settings = ProxySettings::default();
        let line = |settings: &ProxySettings, id: &str| match start(settings, id) {
            Ok(Start::Line(line)) => Ok(line),
            Ok(Start::Desktop(launch)) => {
                assert!(launch.env.is_empty() && launch.args.is_empty());
                Ok(launch.app.as_str().to_owned())
            }
            Err(code) => Err(code),
        };
        assert_eq!(line(&settings, "claude-app").unwrap(), desktop_bundle("claude-app").unwrap());
        assert_eq!(line(&settings, "codex-app").unwrap(), desktop_bundle("codex-app").unwrap());
        assert_eq!(line(&settings, "claude-code").unwrap(), "claude");
        assert_eq!(line(&settings, "codex-code").unwrap(), "codex");
        settings.apps[3].command = Some("codex --fast".into());
        assert_eq!(line(&settings, "codex-code").unwrap(), "codex --fast");
        // `{server}` stood for a typed Pass-through address, which no longer exists.
        settings.apps[3].command = Some("ALL_PROXY=http://{server} codex".into());
        assert_eq!(line(&settings, "codex-code"), Err("proxyNamesServer"));
        assert_eq!(line(&settings, "missing"), Err("proxyLaunchFailed"));
    }

    #[test]
    fn a_desktop_app_through_a_device_opens_with_the_loopback_proxy_of_its_launch() {
        let claude = desktop_launch("claude-app", 49152).unwrap();
        assert_eq!(claude.app.as_str(), platform::known_app(KnownApp::ClaudeDesktop));
        assert_eq!(claude.args, ["--proxy-server=http://127.0.0.1:49152", "--proxy-bypass-list=localhost;127.0.0.1;::1"]);
        let env = [("HTTPS_PROXY", "http://127.0.0.1:49152"), ("HTTP_PROXY", "http://127.0.0.1:49152"), ("NO_PROXY", "localhost,127.0.0.1,::1")];
        assert_eq!(claude.env, env.map(|(name, value)| (name.to_owned(), value.to_owned())));
        assert_eq!(desktop_launch("codex-app", 1).unwrap().app.as_str(), platform::known_app(KnownApp::CodexDesktop));
        assert_eq!(desktop_launch("codex-code", 1), None);
        assert_eq!(desktop_launch("custom-a", 1), None);
    }

    #[test]
    fn a_provider_or_another_device_does_not_open_as_a_plain_command() {
        let mut settings = ProxySettings::default();
        settings.apps[1].route = Route::Provider { server: "p-kimi".into() };
        assert_eq!(plan_command(&settings, "claude-code"), Err("localOnly"));
        let device = "0123456789abcdef0123456789abcdef".to_owned();
        settings.apps[1].route = Route::DeviceProvider { device: device.clone(), server: "p-kimi".into() };
        assert_eq!(plan_command(&settings, "claude-code"), Err("localOnly"));
        settings.apps[1].route = Route::DevicePlan { device };
        assert_eq!(plan_command(&settings, "claude-code"), Err("passThroughNeedsLaunch"));
    }
}
