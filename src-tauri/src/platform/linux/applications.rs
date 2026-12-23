//! The Linux adapter of `Applications`: the desktop entries of the person, through GIO. An app is named by the id of its
//! entry without the ending, such as `org.gnome.Calculator`.
//!
//! No desktop of Linux tells a program which applications are open, so an open one is known by its process: the program
//! of a known app, the entry that GIO notes in the environment of what it starts, or the program that an entry names.

use super::{main_thread, processes};
use crate::platform::{
    launch_watch, unix, AppId, AppLaunch, Applications, Code, InstalledApp, Io, KnownApp, ProcessId, ProcessInfo,
    Run, RunningApp,
};
use gtk::{
    gio::{AppInfo, AppLaunchContext, DesktopAppInfo},
    glib,
    prelude::*,
    IconLookupFlags, IconTheme,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    thread,
};

const FAILED: Code = "appOpenFailed";
const ICON_FAILED: Code = "appIconFailed";

/// A desktop app that a built-in client opens.
struct Known {
    id: &'static str,
    /// The command that its package puts on the path of the person.
    command: &'static str,
    /// Its program. The helpers beside it have other names, and its windows run it again as children.
    program: &'static str,
}

const CLAUDE: Known = Known { id: "com.anthropic.Claude", command: "claude-desktop", program: "/usr/lib/claude-desktop/claude-desktop" };
const CODEX: Known = Known { id: "chatgpt", command: "chatgpt", program: "/usr/lib/chatgpt/ChatGPT" };
const KNOWN: [&Known; 2] = [&CLAUDE, &CODEX];

pub fn known_app(app: KnownApp) -> &'static str {
    match app {
        KnownApp::ClaudeDesktop => CLAUDE.id,
        KnownApp::CodexDesktop => CODEX.id,
    }
}

fn known(app: &AppId) -> Option<&'static Known> {
    KNOWN.into_iter().find(|known| known.id == app.as_str())
}

pub fn adapter() -> Arc<dyn Applications> {
    Arc::new(Entries)
}

struct Entries;

/// The id of the entry in this file.
fn id_of(file: &Path) -> Option<AppId> {
    (file.extension()? == "desktop").then(|| Some(AppId::new(file.file_stem()?.to_str()?)))?
}

/// The entries that the desktop shows to the person, except the ones that need a terminal.
fn entries() -> Vec<(AppId, PathBuf, DesktopAppInfo)> {
    AppInfo::all()
        .into_iter()
        .filter(AppInfoExt::should_show)
        .filter_map(|app| app.downcast::<DesktopAppInfo>().ok())
        .filter(|app| !app.boolean("Terminal"))
        .filter_map(|app| {
            let file = app.filename()?;
            Some((id_of(&file)?, file, app))
        })
        .collect()
}

/// The programs that only one entry names, with the app of each. A script or a runner of packages stands for no app: its
/// process is another program.
fn programs(entries: &[(AppId, PathBuf, DesktopAppInfo)]) -> HashMap<PathBuf, AppId> {
    let mut found: HashMap<PathBuf, Option<AppId>> = HashMap::new();
    for (id, _, entry) in entries {
        let Some(command) = glib::find_program_in_path(entry.executable()) else { continue };
        let Ok(program) = fs::canonicalize(&command) else { continue };
        if program.file_name() == command.file_name() {
            found.entry(program).and_modify(|app| *app = None).or_insert_with(|| Some(id.clone()));
        }
    }
    found.into_iter().filter_map(|(program, app)| Some((program, app?))).collect()
}

/// The known app whose program this process runs.
fn known_of(pid: ProcessId) -> Option<AppId> {
    let program = processes::adapter().program(pid)?;
    KNOWN.into_iter().find(|known| Path::new(known.program) == program).map(|known| AppId::new(known.id))
}

/// The app that this process is, and not a part of another one.
fn app_of(process: &ProcessInfo, programs: &HashMap<PathBuf, AppId>) -> Option<AppId> {
    let system = processes::adapter();
    if let Some(app) = known_of(process.pid).or_else(|| programs.get(&system.program(process.pid)?).cloned()) {
        return Some(app);
    }
    let noted = |name: &str| system.environment(process.pid, name)?.pop()?.into_string().ok();
    let started = noted("GIO_LAUNCHED_DESKTOP_FILE_PID")?;
    // What the app starts inherits the note, so only the process that it names is the app.
    if started.parse() != Ok(process.pid.0) {
        return None;
    }
    id_of(Path::new(&noted("GIO_LAUNCHED_DESKTOP_FILE")?))
}

/// The open apps among these entries.
fn open_apps(entries: &[(AppId, PathBuf, DesktopAppInfo)]) -> HashMap<AppId, ProcessId> {
    let programs = programs(entries);
    let processes = processes::adapter().list_own();
    first(processes.into_iter().filter_map(|process| Some((app_of(&process, &programs)?, process))).collect())
}

/// The open known apps. It reads one link of each process, so it can look often.
fn open_known() -> HashMap<AppId, ProcessId> {
    let system = processes::adapter();
    first(processes::all().filter_map(|pid| Some((known_of(pid)?, system.info(pid)?))).collect())
}

/// The first process of each app.
fn first(processes: Vec<(AppId, ProcessInfo)>) -> HashMap<AppId, ProcessId> {
    let apps: HashMap<ProcessId, &AppId> = processes.iter().map(|(app, process)| (process.pid, app)).collect();
    let mut found: HashMap<AppId, &ProcessInfo> = HashMap::new();
    for (app, process) in &processes {
        // An app runs its own program again for its windows.
        if apps.get(&process.parent) == Some(&app) {
            continue;
        }
        let first = found.entry(app.clone()).or_insert(process);
        if process.started < first.started {
            *first = process;
        }
    }
    found.into_iter().map(|(app, process)| (app, process.pid)).collect()
}

impl Applications for Entries {
    fn installed(&self, app: &AppId) -> bool {
        DesktopAppInfo::new(&format!("{}.desktop", app.as_str())).is_some()
    }

    /// An entry has no version.
    fn scan(&self) -> Result<Vec<InstalledApp>, Code> {
        let app = |(id, path, entry): (AppId, PathBuf, DesktopAppInfo)| InstalledApp {
            id,
            names: vec![entry.display_name().into(), entry.name().into()],
            version: String::new(),
            path,
        };
        Ok(entries().into_iter().map(app).collect())
    }

    fn running(&self) -> HashSet<AppId> {
        let entries = entries();
        let open = open_apps(&entries);
        entries.into_iter().map(|(id, ..)| id).filter(|id| open.contains_key(id)).collect()
    }

    fn running_apps(&self) -> Vec<RunningApp> {
        let entries = entries();
        let open = open_apps(&entries);
        let mut apps: Vec<RunningApp> = entries
            .into_iter()
            .filter_map(|(id, _, entry)| Some(RunningApp { pid: *open.get(&id)?, name: entry.display_name().into(), id }))
            .filter(|app| app.pid.0 != std::process::id())
            .collect();
        apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.pid.0.cmp(&b.pid.0)));
        apps
    }

    fn pid(&self, app: &AppId) -> Option<ProcessId> {
        if known(app).is_some() { open_known() } else { open_apps(&entries()) }.remove(app)
    }

    fn open(&self, path: &Path) -> Result<(), Code> {
        let entry = path.is_absolute().then(|| DesktopAppInfo::from_filename(path)).flatten().ok_or(FAILED)?;
        entry.launch(&[], AppLaunchContext::NONE).map_err(|_| FAILED)
    }

    fn launch(&self, launch: &AppLaunch) -> Result<(), Code> {
        let command = known(&launch.app).and_then(|known| glib::find_program_in_path(known.command)).ok_or(FAILED)?;
        let mut command = crate::spawn::command(command);
        command.args(&launch.args).envs(launch.env.iter().map(|(name, value)| (name, value)));
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|_| FAILED)?;
        // An ended process stays in the table until its parent asks how it ended.
        thread::spawn(move || drop(child.wait()));
        Ok(())
    }

    fn line(&self, launch: &AppLaunch) -> Result<String, Code> {
        let program = known(&launch.app).ok_or(FAILED)?.command.into();
        let args = launch.args.iter().map(Into::into).collect();
        super::user_session().render_line(&Run { program, args, env: launch.env.clone(), cwd: None, io: Io::Detached })
    }

    /// The request that the system makes of every program when the session ends. The app may still ask the person something.
    fn quit(&self, app: &AppId, pid: ProcessId) -> Result<(), Code> {
        if self.pid(app) != Some(pid) {
            return Err("reopenNothing");
        }
        unix::process::ask_to_end(pid).then_some(()).ok_or("reopenQuitFailed")
    }

    /// The theme of the desktop has the picture. Only the main thread may use it.
    fn icon_png(&self, path: &Path, max_px: u32) -> Result<Vec<u8>, Code> {
        let (path, side) = (path.to_owned(), i32::try_from(max_px).map_err(|_| ICON_FAILED)?);
        main_thread::run(move || {
            let icon = DesktopAppInfo::from_filename(&path)?.icon()?;
            let found = IconTheme::default()?.lookup_by_gicon(&icon, side, IconLookupFlags::FORCE_SIZE)?;
            found.load_icon().ok()?.save_to_bufferv("png", &[]).ok()
        })
        .flatten()
        .ok_or(ICON_FAILED)
    }

    fn watch_launches(
        &self,
        bundles: Vec<AppId>,
        on_launch: Arc<dyn Fn(AppId, ProcessId) + Send + Sync>,
    ) -> Result<Box<dyn Send + Sync>, Code> {
        let look = move || {
            let mut open = open_known();
            open.retain(|app, _| bundles.contains(app));
            open
        };
        launch_watch::start(look, on_launch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc::channel, time::Duration};

    #[test]
    fn an_id_is_the_name_of_the_entry() {
        assert_eq!(id_of(Path::new("/usr/share/applications/org.gnome.Calculator.desktop")), Some(AppId::new("org.gnome.Calculator")));
        assert_eq!(id_of(Path::new("/usr/share/applications/mimeinfo.cache")), None);
    }

    #[test]
    fn a_line_starts_a_known_app_by_its_command() {
        let launch = AppLaunch {
            app: AppId::new(CODEX.id),
            env: vec![("HTTPS_PROXY".into(), "http://127.0.0.1:1".into())],
            args: vec!["--proxy-bypass-list=a;b".into()],
        };
        assert_eq!(adapter().line(&launch).unwrap(), "HTTPS_PROXY=http://127.0.0.1:1 chatgpt '--proxy-bypass-list=a;b'");
        let other = AppLaunch { app: AppId::new("other"), ..launch };
        assert!(adapter().line(&other).is_err() && adapter().launch(&other).is_err());
        assert!(!adapter().installed(&other.app) && adapter().pid(&other.app).is_none());
    }

    #[test]
    fn a_path_that_is_no_entry_opens_nothing() {
        for path in ["org.gnome.Calculator.desktop", "/usr/bin/true", "/no/such.desktop"] {
            assert_eq!(adapter().open(Path::new(path)), Err(FAILED), "{path}");
        }
    }

    /// Needs a desktop with both known apps and the calculator installed, all closed. It starts and ends them.
    #[test]
    #[ignore]
    fn the_apps_of_the_desktop_open_are_seen_and_quit() {
        let apps = adapter();
        for known in KNOWN {
            let app = AppId::new(known.id);
            assert!(apps.installed(&app) && apps.pid(&app).is_none(), "{}: installed and closed", known.id);
            let (sender, launched) = channel();
            let watch = apps.watch_launches(vec![app.clone()], Arc::new(move |app, pid| drop(sender.send((app, pid))))).unwrap();
            apps.launch(&AppLaunch { app: app.clone(), env: vec![("NO_PROXY".into(), "localhost".into())], args: vec!["--proxy-bypass-list=localhost".into()] }).unwrap();
            let (seen, pid) = launched.recv_timeout(Duration::from_secs(30)).unwrap();
            thread::sleep(Duration::from_secs(8));
            assert_eq!((seen, apps.pid(&app)), (app.clone(), Some(pid)));
            let arguments = processes::adapter().arguments(pid).unwrap();
            assert!(arguments.iter().any(|arg| arg.to_string_lossy().contains("--proxy-bypass-list=localhost")), "{arguments:?}");
            assert!(apps.running_apps().iter().any(|open| open.pid == pid));
            assert_eq!(apps.quit(&app, ProcessId(std::process::id())), Err("reopenNothing"));
            apps.quit(&app, pid).unwrap();
            thread::sleep(Duration::from_secs(4));
            assert_eq!(apps.pid(&app), None, "{}: still open", known.id);
            drop(watch);
        }
        let calculator = AppId::new("org.gnome.Calculator");
        let found = apps.scan().unwrap().into_iter().find(|app| app.id == calculator).unwrap();
        apps.open(&found.path).unwrap();
        thread::sleep(Duration::from_secs(3));
        assert!(apps.running().contains(&calculator));
        apps.quit(&calculator, apps.pid(&calculator).unwrap()).unwrap();
        thread::sleep(Duration::from_secs(1));
        assert_eq!(apps.pid(&calculator), None);
    }
}
