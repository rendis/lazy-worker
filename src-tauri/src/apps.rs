//! The applications installed on this device, for a device that has the Applications permission.
//!
//! An application is named by its bundle identifier. Only an identifier from the scanned list ever
//! reaches a path or a command, so text from a request never becomes either.

use serde::Serialize;
use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "macos")]
#[path = "apps/macos.rs"]
mod platform;

#[cfg(not(target_os = "macos"))]
#[path = "apps/unsupported.rs"]
mod platform;

/// The most applications that the list holds.
pub const MAX_APPS: usize = 1000;
const MAX_ID: usize = 255;
/// The scan reads the disk, so its answer is kept for this long.
const CACHE_FOR: Duration = Duration::from_secs(60);
/// The helper has this long to draw one icon, and may write this much.
const ICON_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_ICON: usize = 512 * 1024;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// One installed application. `path` stays on this device and is never sent.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub bundle_id: String,
    pub name: String,
    pub version: String,
    pub path: PathBuf,
}

/// An application as another device sees it.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub bundle_id: String,
    pub name: String,
    pub version: String,
    pub open: bool,
    /// What the system shows on the application's icon, such as the count of what waits there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    /// A terminal program: using it from another device is a shell here, so it needs the shell grant.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
    /// The desktop app of an AI client that opens here by the route saved in Open my apps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<AppRoute>,
}

/// Where the desktop app of an AI client leaves this device when it opens: as Open of Open my apps does, by the
/// route that the person here saved for it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRoute {
    /// The name of the device it leaves through, as this device knows it, as text only. Empty when unknown.
    pub through: String,
    /// Whether the copy that runs now was opened by that route. False while it is closed.
    pub routed: bool,
}

/// Opening an application that is the desktop app of an AI client with a saved route: what Open of Open my apps
/// does. The app keeps it in its state where such routes exist, so the list and the openings find it.
pub trait ByRoute: Send + Sync {
    /// Where the application leaves this device when it opens, or `None` for one that opens as it is.
    fn note(&self, bundle: &str) -> Option<AppRoute>;
    /// Opens a closed application by its route, and answers whether it did. One that runs, or has no route,
    /// is left to open as any application does.
    fn open(&self, bundle: &str) -> Result<bool, &'static str>;
}

/// The one `ByRoute` of the app.
pub struct Routes(pub Box<dyn ByRoute>);

/// 1 to 255 characters of letters, digits, dots, and hyphens. It never starts with a hyphen, so
/// no command could read it as an option.
pub fn valid_bundle_id(text: &str) -> bool {
    (1..=MAX_ID).contains(&text.len())
        && !text.starts_with('-')
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
}

static CACHE: Mutex<Option<(Instant, Arc<Vec<App>>)>> = Mutex::new(None);

fn installed() -> Arc<Vec<App>> {
    let mut cache = CACHE.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((scanned, apps)) = cache.as_ref() {
        if scanned.elapsed() < CACHE_FOR {
            return Arc::clone(apps);
        }
    }
    let apps = Arc::new(platform::scan());
    *cache = Some((Instant::now(), Arc::clone(&apps)));
    apps
}

/// The application of the scanned list with this identifier.
fn find(bundle_id: &str) -> Result<App, &'static str> {
    if !valid_bundle_id(bundle_id) {
        return Err("appNotFound");
    }
    installed()
        .iter()
        .find(|app| app.bundle_id == bundle_id)
        .cloned()
        .ok_or("appNotFound")
}

/// Where the scan found the application, for a program of this device that opens that copy. It never leaves here.
pub fn path_of(bundle_id: &str) -> Option<PathBuf> {
    find(bundle_id).ok().map(|app| app.path)
}

/// Every installed application, with whether it is open now and the badge of its icon. It reads the disk and the system,
/// so call it off the main thread.
pub fn list(
    badges: &std::collections::HashMap<String, String>,
    terminal: impl Fn(&str) -> bool,
) -> Result<Vec<Listed>, &'static str> {
    platform::supported()?;
    let open = platform::running();
    Ok(installed()
        .iter()
        .map(|app| Listed {
            bundle_id: app.bundle_id.clone(),
            name: app.name.clone(),
            version: app.version.clone(),
            open: open.contains(&app.bundle_id),
            badge: badges.get(&app.bundle_id).cloned(),
            terminal: terminal(&app.bundle_id),
            route: None,
        })
        .collect())
}

/// The command that opens an application: the system `open` with the canonical path that the scan found, so the
/// copy that was listed is the copy that opens. The path is absolute, so `open` never reads it as an option.
fn open_command(path: &std::path::Path) -> Result<Command, &'static str> {
    if !path.is_absolute() {
        return Err("appOpenFailed");
    }
    let mut command = crate::spawn::command("/usr/bin/open");
    command.arg(path);
    Ok(command)
}

/// Asks an open application of the scanned list to quit on this device. See `quit`.
pub fn quit_open(bundle_id: &str) -> Result<(), &'static str> {
    quit(bundle_id, |id| path_of(id).is_some(), crate::proxy::running_app_pid, crate::proxy::quit_running_app)
}

/// The bundle id of Lazy Worker itself: quitting it from another device would end the link it asked through.
const OWN_BUNDLE: &str = "com.rendis.lazyworker";

/// Asks an application of the scanned list to quit, as its own Quit command does: it may still ask the person there
/// about unsaved work. Lazy Worker itself is never quit this way, and one that is not open answers `appNotOpen`.
/// `pid` finds its process and `ask` asks that process to quit: the desktop adapter of the app does both.
pub fn quit(
    bundle_id: &str,
    listed: impl Fn(&str) -> bool,
    pid: impl Fn(&str) -> Option<i32>,
    ask: impl Fn(&str, i32) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    if bundle_id == OWN_BUNDLE || bundle_id.starts_with("com.rendis.lazyworker.") {
        return Err("appQuitSelf");
    }
    if !listed(bundle_id) {
        return Err("appNotFound");
    }
    let pid = pid(bundle_id).ok_or("appNotOpen")?;
    ask(bundle_id, pid).map_err(|_| "appQuitFailed")
}

/// Opens an application of the scanned list. It brings an open one forward.
pub fn open(bundle_id: &str) -> Result<(), &'static str> {
    platform::supported()?;
    let app = find(bundle_id)?;
    let status = open_command(&app.path)?
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if status.is_ok_and(|status| status.success()) {
        Ok(())
    } else {
        Err("appOpenFailed")
    }
}

/// The icon of an application of the scanned list, as one PNG.
pub fn icon(bundle_id: &str) -> Result<Vec<u8>, &'static str> {
    platform::supported()?;
    let app = find(bundle_id)?;
    let png = platform::render_icon(&app.path)?;
    if png.starts_with(PNG_SIGNATURE) {
        Ok(png)
    } else {
        Err("appIconFailed")
    }
}

/// The icon as the text that goes in an answer.
#[cfg(unix)]
pub fn icon_base64(bundle_id: &str) -> Result<String, &'static str> {
    use base64::Engine;
    Ok(base64::engine::general_purpose::STANDARD.encode(icon(bundle_id)?))
}

#[cfg(not(unix))]
pub fn icon_base64(_: &str) -> Result<String, &'static str> {
    Err("unsupported")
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
        .map_err(|_| "appIconFailed")?;
    let stdout = child.stdout.take().ok_or("appIconFailed")?;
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
    let bytes = reader.join().map_err(|_| "appIconFailed")?;
    match (status, bytes) {
        (Some(status), Ok(bytes)) if status.success() && !bytes.is_empty() && bytes.len() <= cap => {
            Ok(bytes)
        }
        _ => Err("appIconFailed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_asks_the_process_of_a_listed_open_application_and_nothing_else() {
        use std::cell::RefCell;
        let asked = RefCell::new(Vec::new());
        let listed = |id: &str| id != "com.example.not-installed";
        let pid = |id: &str| (id == "com.microsoft.teams2").then_some(4242);
        let ask = |id: &str, pid: i32| {
            asked.borrow_mut().push((id.to_owned(), pid));
            Ok(())
        };
        assert_eq!(quit("com.microsoft.teams2", listed, pid, ask), Ok(()));
        assert_eq!(*asked.borrow(), [("com.microsoft.teams2".to_owned(), 4242)]);
        // Lazy Worker itself, an application it does not list, and one that is closed are never asked.
        for own in ["com.rendis.lazyworker", "com.rendis.lazyworker.dev"] {
            assert_eq!(quit(own, listed, pid, ask), Err("appQuitSelf"));
        }
        assert_eq!(quit("com.example.not-installed", listed, pid, ask), Err("appNotFound"));
        assert_eq!(quit("com.apple.Notes", listed, pid, ask), Err("appNotOpen"));
        assert_eq!(asked.borrow().len(), 1);
        // A refusal of the system reads as one word.
        assert_eq!(quit("com.microsoft.teams2", listed, pid, |_, _| Err("reopenQuitFailed")), Err("appQuitFailed"));
    }

    #[test]
    fn a_bundle_id_is_short_and_made_of_safe_characters() {
        for good in ["com.apple.Safari", "com.rendis.lazy-worker", "a", "Foo.Bar-2"] {
            assert!(valid_bundle_id(good), "{good}");
        }
        let longest = "a".repeat(255);
        assert!(valid_bundle_id(&longest));
        for bad in [
            "", "-b", "--help", "com.apple Safari", "com/apple", "com.apple;ls", "a\nb",
            "com.apple.\u{43f}", "$(id)", "a`b`", "com.apple.Safari ", "../x", "a\0b",
        ] {
            assert!(!valid_bundle_id(bad), "{bad:?}");
        }
        assert!(!valid_bundle_id(&"a".repeat(256)));
    }

    #[test]
    fn opening_runs_the_system_open_with_the_scanned_absolute_path_and_nothing_else() {
        let command = open_command(std::path::Path::new("/Applications/Safari.app")).unwrap();
        assert_eq!(command.get_program(), "/usr/bin/open");
        let arguments: Vec<_> = command.get_args().collect();
        assert_eq!(arguments, ["/Applications/Safari.app"]);
        // A path that is not absolute could be read as an option, so it is refused.
        assert_eq!(open_command(std::path::Path::new("-a")).err(), Some("appOpenFailed"));
        assert_eq!(open_command(std::path::Path::new("Safari.app")).err(), Some("appOpenFailed"));
    }

    #[test]
    fn an_application_outside_the_list_is_not_found_and_nothing_runs() {
        for id in ["com.example.not-installed-anywhere", "-b", "", "a b"] {
            assert_eq!(open(id), Err("appNotFound"), "{id:?}");
            assert_eq!(icon(id), Err("appNotFound"), "{id:?}");
        }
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
        assert_eq!(run_limited(sh("printf abcdefghijkl"), quick, 10), Err("appIconFailed"));
        assert_eq!(run_limited(sh("printf abc; exit 1"), quick, 10), Err("appIconFailed"));
        assert_eq!(run_limited(sh("exit 0"), quick, 10), Err("appIconFailed"));
        let started = Instant::now();
        assert_eq!(
            run_limited(sh("sleep 5"), Duration::from_millis(200), 10),
            Err("appIconFailed")
        );
        assert!(started.elapsed() < Duration::from_secs(3));
        // A program that fills the pipe and never ends is cut at the time limit too.
        assert_eq!(
            run_limited(sh("yes"), Duration::from_millis(300), 1024),
            Err("appIconFailed")
        );
    }
}
