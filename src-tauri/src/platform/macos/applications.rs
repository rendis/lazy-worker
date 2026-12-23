//! The macOS adapter of `Applications`: Launch Services through `/usr/bin/open`, and the workspace for the open ones. An
//! app is named by its bundle identifier.

mod scan;

use crate::platform::{AppId, AppLaunch, Applications, Code, InstalledApp, Io, KnownApp, ProcessId, Run, RunningApp};
use super::{activity_helper, user_session};
use block2::RcBlock;
use objc2::{msg_send, rc::autoreleasepool, runtime::AnyObject, ClassType};
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
use objc2_foundation::NSString;
use std::{
    collections::HashSet,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr::NonNull,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const FAILED: Code = "appOpenFailed";
const ICON_FAILED: Code = "appIconFailed";
/// The helper has this long to draw one icon, and may write this much.
const ICON_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_ICON: usize = 512 * 1024;

pub fn known_app(app: KnownApp) -> &'static str {
    match app {
        KnownApp::ClaudeDesktop => "com.anthropic.claudefordesktop",
        KnownApp::CodexDesktop => "com.openai.codex",
    }
}

/// The names that the bundle of a known app has had. Its identifier says which one it is, because the name of the file
/// can differ between releases.
const BUNDLES: [&str; 3] = ["Claude.app", "ChatGPT.app", "Codex.app"];

/// The arguments of `open`. It passes the variables and arguments only to an app that is not running yet.
fn open_arguments(launch: &AppLaunch) -> Vec<String> {
    let mut args = vec!["-b".to_owned(), launch.app.as_str().to_owned()];
    for (name, value) in &launch.env {
        args.extend(["--env".to_owned(), format!("{name}={value}")]);
    }
    if !launch.args.is_empty() {
        args.push("--args".to_owned());
        args.extend(launch.args.iter().cloned());
    }
    args
}

struct LaunchWatch {
    center: usize,
    token: usize,
}

// SAFETY: Objective-C notification center and observer token pointers are only unsubscribed via `removeObserver:` on drop.
unsafe impl Send for LaunchWatch {}
unsafe impl Sync for LaunchWatch {}

impl Drop for LaunchWatch {
    fn drop(&mut self) {
        // SAFETY: `center` is NSWorkspace's process-lifetime notification center; `token` was retained on registration.
        unsafe {
            let center = self.center as *mut AnyObject;
            let token = self.token as *mut AnyObject;
            if !center.is_null() && !token.is_null() {
                let _: () = msg_send![center, removeObserver: token];
                let _: () = msg_send![token, release];
            }
        }
    }
}

pub fn adapter() -> Arc<dyn Applications> {
    Arc::new(Workspace)
}

struct Workspace;

/// The line that asks the helper for the icon of a bundle.
fn icon_command(mut helper: Command, bundle: &Path) -> Command {
    helper.arg("--app-icon").arg(bundle);
    helper
}

/// Starts a program with nothing to read or write, and tells whether it went well.
fn succeeds(command: &mut Command) -> bool {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success())
}

/// Runs a program and returns what it writes to standard output. The program has `timeout` to end,
/// and more than `cap` bytes of output, or a failure status, is an error.
fn run_limited(
    mut command: Command,
    timeout: Duration,
    cap: usize,
) -> Result<Vec<u8>, &'static str> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| ICON_FAILED)?;
    let stdout = child.stdout.take().ok_or(ICON_FAILED)?;
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(cap as u64 + 1).read_to_end(&mut bytes).map(|_| bytes)
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let bytes = reader.join().map_err(|_| ICON_FAILED)?;
    match (status, bytes) {
        (Some(status), Ok(bytes)) if status.success() && !bytes.is_empty() && bytes.len() <= cap => {
            Ok(bytes)
        }
        _ => Err(ICON_FAILED),
    }
}

impl Applications for Workspace {
    fn installed(&self, app: &AppId) -> bool {
        let home = user_session::adapter().home();
        [Some(PathBuf::from("/")), home].iter().flatten().any(|root| {
            BUNDLES.iter().any(|name| {
                plist::Value::from_file(root.join("Applications").join(name).join("Contents/Info.plist")).is_ok_and(|value| {
                    value.as_dictionary().and_then(|info| info.get("CFBundleIdentifier")).and_then(plist::Value::as_string) == Some(app.as_str())
                })
            })
        })
    }
    fn scan(&self) -> Result<Vec<InstalledApp>, Code> {
        Ok(scan::scan(user_session::adapter().home().as_deref()))
    }
    fn running(&self) -> HashSet<AppId> {
        NSWorkspace::sharedWorkspace()
            .runningApplications()
            .iter()
            .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
            .filter_map(|app| Some(AppId::new(app.bundleIdentifier()?.to_string())))
            .collect()
    }
    fn running_apps(&self) -> Vec<RunningApp> {
        let own = std::process::id();
        let mut apps: Vec<RunningApp> = NSWorkspace::sharedWorkspace()
            .runningApplications()
            .iter()
            .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
            .filter_map(|app| {
                let pid = u32::try_from(app.processIdentifier()).ok().filter(|pid| *pid > 0 && *pid != own)?;
                let id = app.bundleIdentifier()?.to_string();
                let name = app.localizedName().map(|name| name.to_string()).filter(|name| !name.trim().is_empty()).unwrap_or_else(|| id.clone());
                Some(RunningApp { id: AppId::new(id), name, pid: ProcessId(pid) })
            })
            .collect();
        apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.pid.0.cmp(&b.pid.0)));
        apps
    }
    fn pid(&self, app: &AppId) -> Option<ProcessId> {
        NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(app.as_str()))
            .iter()
            .filter(|app| !app.isTerminated())
            .filter_map(|app| u32::try_from(app.processIdentifier()).ok())
            .find(|pid| *pid > 0)
            .map(ProcessId)
    }
    fn open(&self, path: &Path) -> Result<(), Code> {
        // `open` could read a path that is not absolute as an option.
        let opened = path.is_absolute() && succeeds(crate::spawn::command("/usr/bin/open").arg(path));
        opened.then_some(()).ok_or(FAILED)
    }
    fn launch(&self, launch: &AppLaunch) -> Result<(), Code> {
        succeeds(crate::spawn::command("/usr/bin/open").args(open_arguments(launch))).then_some(()).ok_or(FAILED)
    }
    fn line(&self, launch: &AppLaunch) -> Result<String, Code> {
        let args = open_arguments(launch).into_iter().map(Into::into).collect();
        user_session::adapter().render_line(&Run { program: "open".into(), args, env: Vec::new(), cwd: None, io: Io::Detached })
    }
    /// The app may still ask the person something before it quits.
    fn quit(&self, app: &AppId, pid: ProcessId) -> Result<(), Code> {
        let running = i32::try_from(pid.0).ok().and_then(NSRunningApplication::runningApplicationWithProcessIdentifier).ok_or("reopenNothing")?;
        if running.bundleIdentifier().map(|id| id.to_string()).as_deref() != Some(app.as_str()) {
            return Err("reopenNothing");
        }
        running.terminate().then_some(()).ok_or("reopenQuitFailed")
    }
    /// The helper always draws 128 x 128.
    fn icon_png(&self, path: &Path, _: u32) -> Result<Vec<u8>, Code> {
        run_limited(icon_command(activity_helper::command().map_err(|_| ICON_FAILED)?, path), ICON_TIMEOUT, MAX_ICON)
    }
    fn watch_launches(
        &self,
        bundles: Vec<AppId>,
        on_launch: Arc<dyn Fn(AppId, ProcessId) + Send + Sync>,
    ) -> Result<Box<dyn Send + Sync>, Code> {
        let watched: Arc<HashSet<AppId>> = Arc::new(bundles.into_iter().collect());
        // SAFETY: `NSWorkspace.sharedWorkspace().notificationCenter` lives for the process lifetime. The block reads
        // `NSWorkspaceApplicationKey` from `notification.userInfo` and dispatches matching launches to a worker thread.
        unsafe {
            let center: *mut AnyObject = msg_send![&NSWorkspace::sharedWorkspace(), notificationCenter];
            if center.is_null() {
                return Err(crate::platform::UNSUPPORTED);
            }
            let name = NSString::from_str("NSWorkspaceDidLaunchApplicationNotification");
            let block = RcBlock::new(move |notification: NonNull<AnyObject>| {
                autoreleasepool(|_| {
                    let user_info: *mut AnyObject = msg_send![notification.as_ptr(), userInfo];
                    if user_info.is_null() {
                        return;
                    }
                    let key = NSString::from_str("NSWorkspaceApplicationKey");
                    let raw: *mut AnyObject = msg_send![user_info, objectForKey: &*key];
                    if raw.is_null() {
                        return;
                    }
                    let is_running_app: bool = msg_send![raw, isKindOfClass: NSRunningApplication::class()];
                    if !is_running_app {
                        return;
                    }
                    let Some(app) = (raw as *mut NSRunningApplication).as_ref() else { return };
                    let Some(pid) = u32::try_from(app.processIdentifier()).ok().filter(|pid| *pid > 0) else { return };
                    let Some(bundle) = app.bundleIdentifier().map(|id| AppId::new(id.to_string())) else { return };
                    if watched.contains(&bundle) {
                        let on_launch = on_launch.clone();
                        let _ = std::thread::Builder::new()
                            .name("app-launch-watch".into())
                            .spawn(move || on_launch(bundle, ProcessId(pid)));
                    }
                });
            });
            let token: *mut AnyObject = msg_send![
                center,
                addObserverForName: &*name,
                object: std::ptr::null::<AnyObject>(),
                queue: std::ptr::null::<AnyObject>(),
                usingBlock: &*block
            ];
            if token.is_null() {
                return Err(crate::platform::UNSUPPORTED);
            }
            let _: *mut AnyObject = msg_send![token, retain];
            Ok(Box::new(LaunchWatch {
                center: center as usize,
                token: token as usize,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_opens_by_its_identifier_with_its_variables_and_arguments() {
        let plain = AppLaunch { app: AppId::new("com.openai.codex"), env: vec![], args: vec![] };
        assert_eq!(adapter().line(&plain).unwrap(), "open -b com.openai.codex");
        let full = AppLaunch { env: vec![("A".into(), "b c".into()), ("B".into(), "1".into())], args: vec!["--x=1".into(), "--y=1;2".into()], ..plain };
        assert_eq!(adapter().line(&full).unwrap(), "open -b com.openai.codex --env 'A=b c' --env B=1 --args --x=1 '--y=1;2'");
        assert!(!adapter().installed(&AppId::new("com.example.not-installed")));
    }

    #[test]
    fn a_program_that_is_slow_or_noisy_or_fails_gives_no_icon() {
        let sh = |script: &str| {
            let mut command = crate::spawn::command("/bin/sh");
            command.args(["-c", script]);
            command
        };
        let quick = Duration::from_secs(5);
        assert_eq!(run_limited(sh("printf abc"), quick, 10), Ok(b"abc".to_vec()));
        assert_eq!(run_limited(sh("printf abcdefghijkl"), quick, 10), Err(ICON_FAILED));
        assert_eq!(run_limited(sh("printf abc; exit 1"), quick, 10), Err(ICON_FAILED));
        assert_eq!(run_limited(sh("exit 0"), quick, 10), Err(ICON_FAILED));
        let started = Instant::now();
        assert_eq!(
            run_limited(sh("sleep 5"), Duration::from_millis(200), 10),
            Err(ICON_FAILED)
        );
        assert!(started.elapsed() < Duration::from_secs(3));
        // A program that fills the pipe and never ends is cut at the time limit too.
        assert_eq!(
            run_limited(sh("yes"), Duration::from_millis(300), 1024),
            Err(ICON_FAILED)
        );
    }

    #[test]
    fn a_path_that_open_could_read_as_an_option_is_refused() {
        assert_eq!(adapter().open(Path::new("-a")), Err(FAILED));
        assert_eq!(adapter().open(Path::new("Safari.app")), Err(FAILED));
    }

    /// Reads this Mac only. It opens nothing.
    #[test]
    fn this_mac_lists_its_applications_reads_the_open_state_and_draws_an_icon() {
        assert!(!adapter().scan().unwrap().is_empty());
        let _ = adapter().running();
        let calculator = Path::new("/System/Applications/Calculator.app");
        if !calculator.exists() {
            return;
        }
        let architecture = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
        let helper = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("binaries/activity-helper-{architecture}-apple-darwin"));
        let png = run_limited(icon_command(crate::spawn::command(helper), calculator), ICON_TIMEOUT, MAX_ICON).expect("the helper draws an icon");
        let decoder = png::Decoder::new(std::io::Cursor::new(&png)).read_info().unwrap();
        assert_eq!((decoder.info().width, decoder.info().height), (128, 128));
    }
}
