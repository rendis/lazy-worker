//! The applications installed on this device, for a device that has the Applications permission.
//!
//! An application is named by its bundle identifier. Only an identifier from the scanned list ever
//! reaches a path or a command, so text from a request never becomes either.

use crate::{
    platform::{self, valid_bundle_id, AppId, InstalledApp},
    remote::peers::clean_name,
};
use serde::Serialize;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The most applications that the list holds.
pub const MAX_APPS: usize = 1000;
/// The scan reads the disk, so its answer is kept for this long.
const CACHE_FOR: Duration = Duration::from_secs(60);
/// The side of an icon, and the most bytes of one.
const ICON_SIDE: u32 = 128;
const MAX_ICON: usize = 512 * 1024;
const MAX_VERSION: usize = 32;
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

static CACHE: Mutex<Option<(Instant, Arc<Vec<App>>)>> = Mutex::new(None);

fn installed() -> Result<Arc<Vec<App>>, &'static str> {
    let mut cache = CACHE.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((scanned, apps)) = cache.as_ref() {
        if scanned.elapsed() < CACHE_FOR {
            return Ok(Arc::clone(apps));
        }
    }
    let apps = Arc::new(listable(platform::applications().scan()?));
    *cache = Some((Instant::now(), Arc::clone(&apps)));
    Ok(apps)
}

/// The applications that another device may see, by name. The first copy of an identifier wins. Their text goes to people,
/// so it is cleaned as a device name is.
fn listable(found: Vec<InstalledApp>) -> Vec<App> {
    let mut seen = HashSet::new();
    let mut apps: Vec<App> = found
        .into_iter()
        .filter(|app| valid_bundle_id(app.id.as_str()) && seen.insert(app.id.clone()))
        .take(MAX_APPS)
        .map(|app| App {
            name: app.names.iter().map(|name| clean_name(name)).find(|name| !name.is_empty()).unwrap_or_else(|| app.id.as_str().to_owned()),
            version: clean_name(&app.version).chars().take(MAX_VERSION).collect::<String>().trim().to_owned(),
            bundle_id: app.id.as_str().to_owned(),
            path: app.path,
        })
        .collect();
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.bundle_id.cmp(&b.bundle_id)));
    apps
}

/// The application of the scanned list with this identifier.
fn find(bundle_id: &str) -> Result<App, &'static str> {
    if !valid_bundle_id(bundle_id) {
        return Err("appNotFound");
    }
    installed()?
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
    let apps = installed()?;
    let open = platform::applications().running();
    Ok(apps
        .iter()
        .map(|app| Listed {
            bundle_id: app.bundle_id.clone(),
            name: app.name.clone(),
            version: app.version.clone(),
            open: open.contains(&AppId::new(app.bundle_id.as_str())),
            badge: badges.get(&app.bundle_id).cloned(),
            terminal: terminal(&app.bundle_id),
            route: None,
        })
        .collect())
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

/// Opens an application of the scanned list: the copy that was listed is the copy that opens. It brings an open one forward.
pub fn open(bundle_id: &str) -> Result<(), &'static str> {
    platform::applications().open(&find(bundle_id)?.path).map_err(|_| "appOpenFailed")
}

/// The icon of an application of the scanned list, as one PNG.
pub fn icon(bundle_id: &str) -> Result<Vec<u8>, &'static str> {
    let png = platform::applications().icon_png(&find(bundle_id)?.path, ICON_SIDE).map_err(|_| "appIconFailed")?;
    if png.starts_with(PNG_SIGNATURE) && png.len() <= MAX_ICON { Ok(png) } else { Err("appIconFailed") }
}

/// The icon as the text that goes in an answer.
pub fn icon_base64(bundle_id: &str) -> Result<String, &'static str> {
    use base64::Engine;
    Ok(base64::engine::general_purpose::STANDARD.encode(icon(bundle_id)?))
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

    fn found(id: &str, names: &[&str], version: &str, path: &str) -> InstalledApp {
        InstalledApp { id: AppId::new(id), names: names.iter().map(|&name| name.to_owned()).collect(), version: version.into(), path: path.into() }
    }

    #[test]
    fn the_list_is_by_name_with_one_copy_of_each_valid_identifier() {
        let apps = listable(vec![
            found("com.example.zed", &["Zed"], "", "/a/Zed"),
            found("com.example.alpha", &["alpha"], "", "/a/Alpha"),
            found("com.example.alpha", &["Copy"], "", "/b/Alpha"),
            found("bad id", &["Bad"], "", "/a/Bad"),
            found("-x", &["Option"], "", "/a/Option"),
        ]);
        assert_eq!(apps.iter().map(|app| (app.name.as_str(), app.path.to_str().unwrap())).collect::<Vec<_>>(), [("alpha", "/a/Alpha"), ("Zed", "/a/Zed")]);
        let many = (0..MAX_APPS + 5).map(|number| found(&format!("com.example.a{number}"), &["A"], "", "/a")).collect();
        assert_eq!(listable(many).len(), MAX_APPS);
    }

    #[test]
    fn text_of_an_application_is_cleaned_like_a_device_name() {
        let hostile = found("com.example.app", &[" \u{200B}\u{202E} ", "\u{202E}Evil\u{0007} App\n"], &format!("\u{200B}1.2.3{}", "9".repeat(60)), "/a");
        let app = listable(vec![hostile]).remove(0);
        assert_eq!(app.name, "Evil App");
        assert!(app.version.starts_with("1.2.3") && app.version.chars().count() == MAX_VERSION);
        assert_eq!(listable(vec![found("com.example.app", &[""], "", "/a")])[0].name, "com.example.app");
        assert_eq!(listable(vec![found("com.example.app", &[&"n".repeat(200)], "", "/a")])[0].name.chars().count(), 60);
    }

    #[test]
    fn an_application_outside_the_list_is_not_found_and_nothing_runs() {
        for id in ["com.example.not-installed-anywhere", "-b", "", "a b"] {
            assert!(matches!(open(id), Err("appNotFound" | platform::UNSUPPORTED)), "{id:?}");
            assert!(matches!(icon(id), Err("appNotFound" | platform::UNSUPPORTED)), "{id:?}");
        }
    }
}
