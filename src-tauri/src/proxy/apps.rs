use super::{ProxySettings, Route};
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

    /// The command it runs. Keep it equal to `src/ai/proxy.ts`.
    pub fn command(self) -> &'static str {
        match self {
            Self::ClaudeApp => "open -a Claude",
            Self::ClaudeCode => "claude",
            Self::CodexApp => "open -b com.openai.codex",
            Self::CodexCode => "codex",
        }
    }

    /// A desktop app runs once. It cannot read a provider's address, and it cannot use a copied line.
    pub fn is_app(self) -> bool {
        matches!(self, Self::ClaudeApp | Self::CodexApp)
    }

    /// The bundle id of a desktop app, as `detect` finds it.
    pub fn bundle(self) -> Option<&'static str> {
        match self {
            Self::ClaudeApp => Some("com.anthropic.claudefordesktop"),
            Self::CodexApp => Some("com.openai.codex"),
            Self::ClaudeCode | Self::CodexCode => None,
        }
    }
}

/// The command of a built-in tool.
pub fn built_in(id: &str) -> Option<String> {
    BuiltIn::of(id).map(|built_in| built_in.command().to_owned())
}

/// How a desktop app opens through the Pass-through of another device: by its bundle id, with the
/// address of the keyless listener of its launch for its Chromium interface (`args`) and for the
/// processes it starts (`env`). `open` passes them only to an app that is not running yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopLaunch {
    pub bundle: &'static str,
    /// `NAME=value` items for `open --env`.
    pub env: Vec<String>,
    pub args: Vec<String>,
}

/// The bundle id of the desktop app of a built-in tool, as `detect` finds it.
pub fn desktop_bundle(id: &str) -> Option<&'static str> {
    BuiltIn::of(id)?.bundle()
}

pub fn desktop_launch(id: &str, port: u16) -> Option<DesktopLaunch> {
    let bundle = desktop_bundle(id)?;
    let proxy = format!("http://127.0.0.1:{port}");
    Some(DesktopLaunch {
        bundle,
        env: vec![format!("HTTPS_PROXY={proxy}"), format!("HTTP_PROXY={proxy}"), "NO_PROXY=localhost,127.0.0.1,::1".into()],
        args: vec![format!("--proxy-server={proxy}"), "--proxy-bypass-list=localhost;127.0.0.1;::1".into()],
    })
}

/// The line that opens the desktop app of `id` through a Pass-through, as `open_desktop` runs it, with
/// `<port>` for the port of its listener.
pub fn desktop_line(id: &str) -> Option<String> {
    let launch = desktop_launch(id, 0)?;
    let mut args = vec!["-b".to_owned(), launch.bundle.to_owned()];
    for item in launch.env {
        args.extend(["--env".to_owned(), item]);
    }
    args.push("--args".to_owned());
    args.extend(launch.args);
    let plan = crate::providers::launch::Plan { program: "open".into(), args, env: Vec::new() };
    Some(crate::providers::launch::shell_line(&plan).replace("127.0.0.1:0", "127.0.0.1:<port>"))
}

/// Opens desktop apps through the system and finds their processes.
#[cfg_attr(not(unix), allow(dead_code))]
pub struct SystemDesktop;

#[cfg(unix)]
impl crate::providers::Desktop for SystemDesktop {
    fn pid(&self, bundle: &str) -> Option<i32> {
        platform::running_pid(bundle)
    }

    fn open(&self, launch: &DesktopLaunch) -> Result<(), &'static str> {
        platform::open_desktop(launch)
    }

    fn quit(&self, bundle: &str, pid: i32) -> Result<(), &'static str> {
        platform::quit_app(bundle, pid)
    }
}

/// The command of a client whose route leaves from this Mac, as it runs.
pub fn plan_command(settings: &ProxySettings, id: &str) -> Result<String, &'static str> {
    command(settings, id)
}

/// The command of a client whose route leaves from this Mac.
fn command(settings: &ProxySettings, id: &str) -> Result<String, &'static str> {
    let app = settings
        .apps
        .iter()
        .find(|app| app.id == id)
        .ok_or("proxyLaunchFailed")?;
    match &app.route {
        Route::Plan => {}
        // A provider spends this device's key, so it opens through `LaunchWithProvider`, which only the person here sends.
        Route::Provider { .. } | Route::DeviceProvider { .. } | Route::HubProvider { .. } => {
            return Err("localOnly")
        }
        // The Pass-through of a device needs a relay of this launch, which `dispatch` starts.
        Route::DevicePlan { .. } | Route::HubPassThrough { .. } => return Err("passThroughNeedsLaunch"),
    }
    let command = app
        .command
        .clone()
        .or_else(|| built_in(id))
        .ok_or("proxyLaunchFailed")?;
    // A Pass-through reaches a client through HTTPS_PROXY now, so `{server}` names nothing.
    if command.contains("{server}") {
        return Err("proxyNamesServer");
    }
    Ok(command)
}

pub fn launch(settings: &ProxySettings, id: &str) -> Result<(), &'static str> {
    platform::launch(id, &command(settings, id)?)
}

/// Runs a command line in Terminal through a `.command` script named `name`.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn open_in_terminal(name: &str, command: &str) -> Result<(), &'static str> {
    if command.starts_with("open ") {
        return Err("proxyLaunchFailed");
    }
    platform::launch(name, command)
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
    platform::detect()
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
        hostname: platform::hostname(),
        addresses: address.iter().map(ToString::to_string).collect(),
    }
}

/// The process of the open application with this bundle id, while one runs. Also what Quit there of Devices reads.
pub fn running_app_pid(bundle: &str) -> Option<i32> {
    platform::running_pid(bundle)
}

/// Asks the application of this process to quit, as its Quit command does, only when it has this bundle id.
pub fn quit_running_app(bundle: &str, pid: i32) -> Result<(), &'static str> {
    platform::quit_app(bundle, pid)
}

#[cfg(target_os = "macos")]
mod platform {
    use super::Installs;
    use std::{
        env, fs,
        io::Read,
        os::unix::fs::PermissionsExt,
        path::PathBuf,
        process::Stdio,
        sync::OnceLock,
        thread,
        time::{Duration, Instant},
    };

    const PATH_MARKER: &str = "__LAZY_WORKER_PATH__";
    const SHELL_TIMEOUT: Duration = Duration::from_secs(5);

    fn home() -> Option<PathBuf> {
        env::var_os("HOME").map(PathBuf::from)
    }

    /// A shell that accepts `NAME=value command`. Other shells fall back to zsh.
    fn shell() -> String {
        env::var("SHELL")
            .ok()
            .filter(|shell| shell.ends_with("/zsh") || shell.ends_with("/bash"))
            .unwrap_or_else(|| "/bin/zsh".into())
    }

    pub fn hostname() -> Option<String> {
        let output = crate::spawn::command("/usr/sbin/scutil")
            .args(["--get", "LocalHostName"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let name = String::from_utf8(output.stdout).ok()?;
        let name = name.trim();
        (output.status.success() && !name.is_empty()).then(|| format!("{name}.local"))
    }

    /// An app started from Finder has a short PATH. The login shell has the one the user sees in a terminal.
    fn shell_path() -> Vec<PathBuf> {
        let Ok(mut child) = crate::spawn::command(shell())
            .args(["-ilc", &format!("printf '\\n{PATH_MARKER}%s\\n' \"$PATH\"")])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return Vec::new();
        };
        let mut stdout = child.stdout.take().expect("stdout is piped");
        let reader = thread::spawn(move || {
            let mut output = String::new();
            let _ = stdout.read_to_string(&mut output);
            output
        });
        let deadline = Instant::now() + SHELL_TIMEOUT;
        while matches!(child.try_wait(), Ok(None)) {
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
        let output = reader.join().unwrap_or_default();
        output
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix(PATH_MARKER))
            .map(|path| env::split_paths(path).collect())
            .unwrap_or_default()
    }

    fn search_path() -> &'static [PathBuf] {
        static PATH: OnceLock<Vec<PathBuf>> = OnceLock::new();
        PATH.get_or_init(|| {
            let mut directories = shell_path();
            if let Some(home) = home() {
                directories.extend(
                    [".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".volta/bin"]
                        .map(|directory| home.join(directory)),
                );
            }
            directories.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
            directories
        })
    }

    fn has_command(name: &str) -> bool {
        find_command(name).is_some()
    }

    fn find_command(name: &str) -> Option<PathBuf> {
        if name.is_empty() || name.contains('/') {
            return None;
        }
        search_path()
            .iter()
            .map(|directory| directory.join(name))
            .find(|path| path.is_absolute() && path.is_file())
    }

    /// Finds an app by its bundle identifier, because its file name can differ between releases.
    fn has_app(names: &[&str], identifier: &str) -> bool {
        let roots = [Some(PathBuf::from("/")), home()];
        roots.iter().flatten().any(|root| {
            names.iter().any(|name| {
                let info = root.join("Applications").join(name).join("Contents/Info.plist");
                plist::Value::from_file(info).is_ok_and(|value| {
                    value
                        .as_dictionary()
                        .and_then(|info| info.get("CFBundleIdentifier"))
                        .and_then(plist::Value::as_string)
                        == Some(identifier)
                })
            })
        })
    }

    pub fn detect() -> Installs {
        Installs {
            claude_code: has_command("claude"),
            claude_app: has_app(&["Claude.app"], "com.anthropic.claudefordesktop"),
            codex_code: has_command("codex"),
            codex_app: has_app(&["ChatGPT.app", "Codex.app"], "com.openai.codex"),
            claude_app_running: running_pid("com.anthropic.claudefordesktop").is_some(),
            codex_app_running: running_pid("com.openai.codex").is_some(),
            ..Installs::default()
        }
    }

    /// The process of an app with this bundle id that runs now.
    pub fn running_pid(bundle: &str) -> Option<i32> {
        use objc2_app_kit::NSRunningApplication;
        use objc2_foundation::NSString;
        NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(bundle))
            .iter()
            .filter(|app| !app.isTerminated())
            .map(|app| app.processIdentifier())
            .find(|pid| *pid > 0)
    }

    /// Asks the app of this process to quit, as its Quit menu does, only when it has this bundle id.
    /// The app may still ask the person something before it quits.
    pub fn quit_app(bundle: &str, pid: i32) -> Result<(), &'static str> {
        use objc2_app_kit::NSRunningApplication;
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid).ok_or("reopenNothing")?;
        if app.bundleIdentifier().map(|id| id.to_string()).as_deref() != Some(bundle) {
            return Err("reopenNothing");
        }
        if app.terminate() {
            Ok(())
        } else {
            Err("reopenQuitFailed")
        }
    }

    /// Opens the app by its bundle id with its environment and arguments, with no shell.
    pub fn open_desktop(launch: &super::DesktopLaunch) -> Result<(), &'static str> {
        let mut command = crate::spawn::command("/usr/bin/open");
        command.arg("-b").arg(launch.bundle);
        for item in &launch.env {
            command.arg("--env").arg(item);
        }
        command.arg("--args").args(&launch.args);
        match command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status() {
            Ok(status) if status.success() => Ok(()),
            _ => Err("proxyLaunchFailed"),
        }
    }

    pub fn launch(id: &str, command: &str) -> Result<(), &'static str> {
        // `open` starts an app by itself. Any other command needs a terminal to show its interface.
        if command.starts_with("open ") {
            let mut child = crate::spawn::command("/bin/sh")
                .args(["-c", command])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| "proxyLaunchFailed")?;
            return match child.wait() {
                Ok(status) if status.success() => Ok(()),
                _ => Err("proxyLaunchFailed"),
            };
        }

        let directory = env::temp_dir().join("lazy-worker");
        fs::create_dir_all(&directory).map_err(|_| "proxyLaunchFailed")?;
        let script = directory.join(format!("{id}.command"));
        // The interactive login shell gives the command the PATH the user has in a terminal.
        // Clearing the screen first leaves only the tool's own interface in the window.
        fs::write(
            &script,
            format!("#!{} -il\nprintf '\\033[3J\\033[H\\033[2J'\n{command}\n", shell()),
        )
            .and_then(|()| fs::set_permissions(&script, fs::Permissions::from_mode(0o700)))
            .map_err(|_| "proxyLaunchFailed")?;
        let opened = crate::spawn::command("/usr/bin/open")
            .args(["-a", "Terminal"])
            .arg(&script)
            .stdin(Stdio::null())
            .status();
        match opened {
            Ok(status) if status.success() => Ok(()),
            _ => Err("proxyLaunchFailed"),
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::Installs;

    pub fn hostname() -> Option<String> {
        None
    }

    pub fn detect() -> Installs {
        Installs::default()
    }

    pub fn launch(_id: &str, _command: &str) -> Result<(), &'static str> {
        Err("proxyLaunchUnsupported")
    }

    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn running_pid(_bundle: &str) -> Option<i32> {
        None
    }

    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn open_desktop(_launch: &super::DesktopLaunch) -> Result<(), &'static str> {
        Err("proxyLaunchUnsupported")
    }

    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn quit_app(_bundle: &str, _pid: i32) -> Result<(), &'static str> {
        Err("proxyLaunchUnsupported")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_from_this_mac_opens_the_built_in_tool_or_the_command_as_written() {
        let mut settings = ProxySettings::default();
        assert_eq!(command(&settings, "claude-app").unwrap(), "open -a Claude");
        assert_eq!(command(&settings, "codex-app").unwrap(), "open -b com.openai.codex");
        assert_eq!(command(&settings, "claude-code").unwrap(), "claude");
        assert_eq!(command(&settings, "codex-code").unwrap(), "codex");
        settings.apps[3].command = Some("codex --fast".into());
        assert_eq!(command(&settings, "codex-code").unwrap(), "codex --fast");
        // `{server}` stood for a typed Pass-through address, which no longer exists.
        settings.apps[3].command = Some("ALL_PROXY=http://{server} codex".into());
        assert_eq!(command(&settings, "codex-code"), Err("proxyNamesServer"));
        assert_eq!(command(&settings, "missing"), Err("proxyLaunchFailed"));
    }

    #[test]
    fn a_desktop_app_through_a_device_opens_by_bundle_id_with_the_loopback_proxy_of_its_launch() {
        let claude = desktop_launch("claude-app", 49152).unwrap();
        assert_eq!(claude.bundle, "com.anthropic.claudefordesktop");
        assert_eq!(claude.args, ["--proxy-server=http://127.0.0.1:49152", "--proxy-bypass-list=localhost;127.0.0.1;::1"]);
        assert_eq!(
            claude.env,
            ["HTTPS_PROXY=http://127.0.0.1:49152", "HTTP_PROXY=http://127.0.0.1:49152", "NO_PROXY=localhost,127.0.0.1,::1"]
        );
        assert_eq!(desktop_launch("codex-app", 1).unwrap().bundle, "com.openai.codex");
        assert_eq!(desktop_launch("codex-code", 1), None);
        assert_eq!(desktop_launch("custom-a", 1), None);
        // The bundle ids are the ones `detect` checks.
        assert_eq!(built_in("codex-app").unwrap(), format!("open -b {}", desktop_bundle("codex-app").unwrap()));
    }

    #[test]
    fn a_provider_or_another_device_does_not_open_as_a_plain_command() {
        let mut settings = ProxySettings::default();
        settings.apps[1].route = Route::Provider { server: "p-kimi".into() };
        assert_eq!(command(&settings, "claude-code"), Err("localOnly"));
        let device = "0123456789abcdef0123456789abcdef".to_owned();
        settings.apps[1].route = Route::DeviceProvider { device: device.clone(), server: "p-kimi".into() };
        assert_eq!(command(&settings, "claude-code"), Err("localOnly"));
        settings.apps[1].route = Route::DevicePlan { device };
        assert_eq!(command(&settings, "claude-code"), Err("passThroughNeedsLaunch"));
    }
}
