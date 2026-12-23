//! The Windows adapter of `Applications`. The two known apps come as a package of Windows, named by its package family,
//! or, for Claude, also as a program that its own installer puts in the folder of the person. Remote control of
//! applications stays with the unsupported adapter: nothing controls a Windows device.

use super::{
    processes::{self, Entry},
    registry, user_session,
};
use crate::platform::{
    unsupported, AppId, AppLaunch, Applications, Code, InstalledApp, Io, KnownApp, ProcessId, Run, RunningApp, UserSession,
};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::Stdio,
    ptr::{null, null_mut},
    sync::{
        mpsc::{channel, RecvTimeoutError, Sender},
        Arc,
    },
    thread,
    time::Duration,
};
use windows_sys::{
    core::BOOL,
    Win32::{
        Foundation::{ERROR_SUCCESS, FILETIME, HWND, LPARAM},
        Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
        Storage::{
            FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
            Packaging::Appx::GetPackageFamilyName,
        },
        System::RestartManager::{RmEndSession, RmRegisterResources, RmShutdown, RmStartSession, CCH_RM_SESSION_KEY, RM_UNIQUE_PROCESS},
        UI::WindowsAndMessaging::{EnumWindows, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER},
    },
};

const FAILED: Code = "appOpenFailed";
/// How often the watch looks for a launch. Windows tells a program of new processes only with the rights of an
/// administrator.
const WATCH_EVERY: Duration = Duration::from_secs(1);

pub fn known_app(app: KnownApp) -> &'static str {
    match app {
        KnownApp::ClaudeDesktop => CLAUDE.family,
        KnownApp::CodexDesktop => CODEX.family,
    }
}

/// How Windows has a known app.
struct Known {
    /// The family of its package, which also names the app here.
    family: &'static str,
    /// The command that its package adds. Only a start through it keeps the identity of the package and also gives the
    /// app variables and arguments.
    alias: &'static str,
    /// Its program inside the package.
    program: &'static str,
    /// The entry of its own installer in the list of installed programs, and the program that starts it.
    installer: Option<(&'static str, &'static str)>,
}

const CLAUDE: Known = Known {
    family: "Claude_pzs8sxrjxfjjc",
    alias: "claude-desktop.exe",
    program: "claude.exe",
    installer: Some(("AnthropicClaude", "claude.exe")),
};
const CODEX: Known = Known { family: "OpenAI.Codex_2p2nqsd0c76g0", alias: "chatgpt-desktop.exe", program: "chatgpt.exe", installer: None };

fn known(app: &AppId) -> Option<&'static Known> {
    [&CLAUDE, &CODEX].into_iter().find(|known| known.family == app.as_str())
}

impl Known {
    /// The folder where its own installer put it.
    fn folder(&self) -> Option<PathBuf> {
        let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}", self.installer?.0);
        Some(PathBuf::from(registry::read_text(registry::USER, &key, "InstallLocation")?)).filter(|folder| folder.is_absolute())
    }

    /// What starts it: the command of the package, or the program that its installer left.
    fn starter(&self) -> Option<PathBuf> {
        let alias = std::env::var_os("LOCALAPPDATA").map(|folder| Path::new(&folder).join(r"Microsoft\WindowsApps").join(self.family).join(self.alias));
        // The command is a link that only Windows can follow, so it is looked at and not opened.
        alias.filter(|alias| alias.is_absolute() && alias.symlink_metadata().is_ok()).or_else(|| {
            let program = self.folder()?.join(self.installer?.1);
            program.is_file().then_some(program)
        })
    }

    /// Whether this process is the app, and not a tool that came with it or another program of the same name.
    fn is(&self, entry: &Entry) -> bool {
        if !entry.name.eq_ignore_ascii_case(self.program) {
            return false;
        }
        let Some(path) = processes::program(entry.pid) else { return false };
        // `app\claude.exe` in a package, and `app-1.2.3\claude.exe` after its own installer.
        let Some(folder) = path.parent() else { return false };
        let name = folder.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        (name == "app" && family_of(entry.pid).as_deref() == Some(self.family))
            || (name.starts_with("app-") && self.folder().is_some_and(|home| folder.parent().is_some_and(|parent| same(parent, &home))))
    }

    /// Its first process. The app starts others of the same program for its windows.
    fn main(&self, entries: &[Entry]) -> Option<ProcessId> {
        let own: Vec<&Entry> = entries.iter().filter(|entry| self.is(entry)).collect();
        own.iter().find(|entry| !own.iter().any(|other| other.pid == processes::parent(entry).0)).map(|entry| ProcessId(entry.pid))
    }
}

fn same(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b)
}

/// The family of the package a process belongs to.
fn family_of(pid: u32) -> Option<String> {
    let process = processes::open_to_ask(pid)?;
    let mut buffer = [0u16; 256];
    let mut length = buffer.len() as u32;
    // SAFETY: the handle is open and the buffer is valid for the length that the call is told.
    let status = unsafe { GetPackageFamilyName(process.0, &mut length, buffer.as_mut_ptr()) };
    // The length counts the zero at the end.
    (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buffer[..(length as usize).saturating_sub(1)]))
}

/// Asks one process to end, as an installer of Windows does before it replaces a program. An app that lives in the tray
/// only hides when its window is closed, and this is the request it obeys. Nothing is forced.
fn ask_to_end(pid: u32, started: (u64, u64)) -> Result<(), Code> {
    let refused: Code = "reopenQuitFailed";
    let ticks = started.0 * 10_000_000 + started.1;
    let process = RM_UNIQUE_PROCESS {
        dwProcessId: pid,
        ProcessStartTime: FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 },
    };
    let mut session = 0;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: the session is a valid out pointer and the key has the size that the call asks for.
    if unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) } != ERROR_SUCCESS {
        return Err(refused);
    }
    // SAFETY: the session is open, `process` outlives the calls, and the lists of files and services are empty.
    let ended = unsafe {
        RmRegisterResources(session, 0, null(), 1, &process, 0, null()) == ERROR_SUCCESS && RmShutdown(session, 0, None) == ERROR_SUCCESS
    };
    // SAFETY: the session is open and not used after this.
    unsafe { RmEndSession(session) };
    ended.then_some(()).ok_or(refused)
}

/// The processes with a window that a person sees in the taskbar.
fn with_windows() -> HashSet<u32> {
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> BOOL {
        let (mut hidden, mut pid) = (0u32, 0);
        // SAFETY: the window is the one the system gives, and the attribute has the size that the call is told.
        let shown = unsafe {
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, (&raw mut hidden).cast(), size_of::<u32>() as u32);
            IsWindowVisible(window) != 0 && GetWindowTextLengthW(window) > 0 && GetWindow(window, GW_OWNER).is_null()
        };
        if shown && hidden == 0 {
            // SAFETY: `found` is the set that `with_windows` gave to this very call.
            unsafe {
                GetWindowThreadProcessId(window, &mut pid);
                (*(found as *mut HashSet<u32>)).insert(pid);
            }
        }
        1
    }
    let mut found = HashSet::new();
    // SAFETY: the callback runs only during this call, while the set is alive.
    unsafe { EnumWindows(Some(each), (&raw mut found) as LPARAM) };
    found
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// The name that a program gives itself, which the Task Manager shows.
fn description(program: &Path) -> Option<String> {
    let path = wide(program);
    // SAFETY: the path ends with a zero, and no handle is asked for.
    let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), null_mut()) };
    let mut data = vec![0u8; size as usize];
    // SAFETY: the path ends with a zero and the buffer has the size that the call is told.
    if size == 0 || unsafe { GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let value = |name: &str| {
        let (name, mut at, mut length) = (registry::wide(name), null_mut(), 0u32);
        // SAFETY: the block is the one the call above filled, the name ends with a zero, and both out pointers are valid.
        let found = unsafe { VerQueryValueW(data.as_ptr().cast(), name.as_ptr(), &mut at, &mut length) } != 0;
        // SAFETY: the value is inside `data`, which is alive, and has `length` units.
        (found && !at.is_null()).then(|| unsafe { std::slice::from_raw_parts(at.cast::<u16>().cast_const(), length as usize) }.to_vec())
    };
    // The first language of the program, as a language and a code page. Its length is in bytes.
    let language = value(r"\VarFileInfo\Translation").filter(|units| units.len() >= 2)?;
    let text = value(&format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", language[0], language[1]))?;
    let text = OsString::from_wide(text.split(|unit| *unit == 0).next()?).to_string_lossy().trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Ends its thread when it is dropped.
struct Watch(#[allow(dead_code)] Sender<()>);

struct Desktop {
    rest: Arc<dyn Applications>,
}

pub fn adapter() -> Arc<dyn Applications> {
    Arc::new(Desktop { rest: unsupported::system().applications })
}

impl Applications for Desktop {
    fn installed(&self, app: &AppId) -> bool {
        known(app).and_then(Known::starter).is_some()
    }

    fn scan(&self) -> Vec<InstalledApp> {
        self.rest.scan()
    }

    fn running(&self) -> HashSet<AppId> {
        self.rest.running()
    }

    fn running_apps(&self) -> Vec<RunningApp> {
        let mut apps: Vec<RunningApp> = with_windows()
            .into_iter()
            .filter(|pid| *pid != std::process::id())
            .filter_map(|pid| {
                let program = processes::program(pid)?;
                let name = description(&program).or_else(|| Some(program.file_stem()?.to_string_lossy().into_owned()))?;
                Some(RunningApp { id: AppId::new(program.to_string_lossy().to_lowercase()), name, pid: ProcessId(pid) })
            })
            .collect();
        apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.pid.0.cmp(&b.pid.0)));
        apps
    }

    fn pid(&self, app: &AppId) -> Option<ProcessId> {
        known(app)?.main(&processes::snapshot())
    }

    fn open(&self, path: &Path) -> Result<(), Code> {
        self.rest.open(path)
    }

    fn launch(&self, launch: &AppLaunch) -> Result<(), Code> {
        let starter = known(&launch.app).and_then(Known::starter).ok_or(FAILED)?;
        let mut command = crate::spawn::command(starter);
        command.args(&launch.args).envs(launch.env.iter().map(|(name, value)| (name, value)));
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop).map_err(|_| FAILED)
    }

    fn line(&self, launch: &AppLaunch) -> Result<String, Code> {
        let known = known(&launch.app).ok_or(FAILED)?;
        // The command of the package is on the path of the person, so its name alone starts it.
        let program = known.starter().filter(|path| !path.ends_with(known.alias)).unwrap_or_else(|| known.alias.into());
        let args = launch.args.iter().map(Into::into).collect();
        user_session::Session.render_line(&Run { program, args, env: launch.env.clone(), cwd: None, io: Io::Detached })
    }

    fn quit(&self, app: &AppId, pid: ProcessId) -> Result<(), Code> {
        let started = processes::open_to_ask(pid.0).as_ref().and_then(processes::started).ok_or("reopenNothing")?;
        if self.pid(app) != Some(pid) {
            return Err("reopenNothing");
        }
        ask_to_end(pid.0, started)
    }

    fn icon_png(&self, path: &Path, max_px: u32) -> Result<Vec<u8>, Code> {
        self.rest.icon_png(path, max_px)
    }

    fn watch_launches(
        &self,
        bundles: Vec<AppId>,
        on_launch: Arc<dyn Fn(AppId, ProcessId) + Send + Sync>,
    ) -> Result<Box<dyn Send + Sync>, Code> {
        let look = move || -> HashMap<AppId, ProcessId> {
            let entries = processes::snapshot();
            bundles.iter().filter_map(|app| Some((app.clone(), known(app)?.main(&entries)?))).collect()
        };
        let (keep, ended) = channel();
        // An app that already runs was not launched now.
        let mut before = look();
        thread::Builder::new()
            .name("app-launches".into())
            .spawn(move || {
                while ended.recv_timeout(WATCH_EVERY) == Err(RecvTimeoutError::Timeout) {
                    let now = look();
                    for (app, pid) in now.iter().filter(|(app, pid)| before.get(app) != Some(pid)) {
                        on_launch(app.clone(), *pid);
                    }
                    before = now;
                }
            })
            .map_err(|_| crate::platform::UNSUPPORTED)?;
        Ok(Box::new(Watch(keep)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_has_the_name_it_gives_itself() {
        let notepad = super::super::ssh_tools::system_folder().join("cmd.exe");
        assert_eq!(description(&notepad).as_deref(), Some("Windows Command Processor"));
        assert_eq!(description(Path::new(r"C:\no\such.exe")), None);
    }

    #[test]
    fn a_line_starts_a_package_by_its_command() {
        let launch = AppLaunch {
            app: AppId::new(CODEX.family),
            env: vec![("HTTPS_PROXY".into(), "http://127.0.0.1:1".into())],
            args: vec!["--proxy-server=http://127.0.0.1:1".into()],
        };
        assert_eq!(adapter().line(&launch).unwrap(), "$env:HTTPS_PROXY='http://127.0.0.1:1'; chatgpt-desktop.exe '--proxy-server=http://127.0.0.1:1'");
        let other = AppLaunch { app: AppId::new("other"), ..launch };
        assert!(adapter().line(&other).is_err() && adapter().launch(&other).is_err());
        assert!(!adapter().installed(&other.app) && adapter().pid(&other.app).is_none());
    }

    /// Needs a desktop with both apps installed, and starts and ends them.
    #[test]
    #[ignore]
    fn the_known_apps_open_with_a_proxy_are_seen_and_quit() {
        let apps = adapter();
        for known in [&CLAUDE, &CODEX] {
            let app = AppId::new(known.family);
            assert!(apps.installed(&app) && apps.pid(&app).is_none(), "{}: installed and closed", known.alias);
            let (sender, launched) = channel();
            let sender = std::sync::Mutex::new(sender);
            let watch = apps.watch_launches(vec![app.clone()], Arc::new(move |app, pid| drop(sender.lock().unwrap().send((app, pid))))).unwrap();
            let launch = AppLaunch { app: app.clone(), env: vec![("NO_PROXY".into(), "localhost".into())], args: vec!["--proxy-bypass-list=localhost".into()] };
            apps.launch(&launch).unwrap();
            let (seen, pid) = launched.recv_timeout(Duration::from_secs(30)).unwrap();
            assert_eq!((seen, apps.pid(&app)), (app.clone(), Some(pid)));
            let arguments = crate::platform::windows::processes::adapter().arguments(pid).unwrap();
            assert!(arguments.iter().any(|arg| arg == "--proxy-bypass-list=localhost"), "{arguments:?}");
            thread::sleep(Duration::from_secs(12));
            assert!(apps.running_apps().iter().any(|open| open.pid == pid), "{:?}", apps.running_apps());
            assert_eq!(apps.quit(&app, ProcessId(std::process::id())), Err("reopenNothing"));
            apps.quit(&app, pid).unwrap();
            thread::sleep(Duration::from_secs(3));
            assert_eq!(apps.pid(&app), None);
            drop(watch);
        }
    }
}
