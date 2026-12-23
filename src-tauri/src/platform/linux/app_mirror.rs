//! The Linux adapter of `AppMirror`: this same program, one process for each end. The app goes to a screen that the
//! desktop makes for it, through the RemoteDesktop portal, and an extension of GNOME that the package brings puts its
//! windows there: Wayland lets no program touch the windows of another.

mod badges;
mod dock;
mod host;
mod keys;
mod pace;
mod video;
mod view;
mod windows;
mod wire;

use super::{
    portal::{self, Refusal},
    remote_desktop::{self, Controls, Permission, Session},
};
use crate::platform::{
    own_program,
    unix::mirror_process,
    valid_bundle_id, AppMirror, Code, MirrorPermission, MirrorSession, MirrorSize, MirrorStatus, MirrorWords, MIRROR_FAILED,
};
use gtk::gio::DesktopAppInfo;
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

const MODE: &str = "--mirror";

pub fn adapter() -> Arc<dyn AppMirror> {
    Arc::new(Ends)
}

struct Ends;

/// The permission of the desktop for a screen of an app.
fn permission() -> Option<Permission> {
    Permission::named("app-screen-permission")
}

/// Whether typing in the app is running commands. The entry of a terminal says so.
fn runs_commands(app: &str) -> bool {
    let categories = DesktopAppInfo::new(&format!("{app}.desktop")).and_then(|entry| entry.categories());
    categories.is_some_and(|list| list.split(';').any(|one| one == "TerminalEmulator"))
}

/// The turn of this process to open a screen, until it drops.
fn turn() -> io::Result<File> {
    let file = File::options().create(true).truncate(false).write(true).open(gtk::glib::user_runtime_dir().join(format!("{}.mirror", super::IDENTIFIER)))?;
    file.lock()?;
    Ok(file)
}

/// Runs one end of a mirror when this process was started for it, and gives its exit code.
pub fn run_if_requested() -> Option<i32> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [mode, role, options @ ..] = arguments.as_slice() else { return None };
    if mode != MODE {
        return None;
    }
    let option = |name: &str| options.chunks_exact(2).find(|pair| pair[0] == name).map(|pair| pair[1].as_str());
    let size = || {
        let (width, height) = option("--size")?.split_once('x')?;
        Some(MirrorSize { width: width.parse().ok()?, height: height.parse().ok()? }).filter(|size| size.valid())
    };
    let end = match role.as_str() {
        "host" => option("--bundle").filter(|app| valid_bundle_id(app)).zip(option("--path")).zip(size()).map(|((app, entry), size)| host::run(app, Path::new(entry), size)),
        "view" => option("--title").map(|title| {
            let close_after = option("--close-after").and_then(|minutes| minutes.parse().ok()).unwrap_or(0);
            view::run(title, option("--waiting").unwrap_or_default(), option("--language") == Some("es"), close_after)
        }),
        _ => None,
    };
    Some(end.unwrap_or(2))
}

/// Starts one end. Each text is an argument of its own after its option, so it can never become an option.
fn start(role: &'static str, options: &[&str]) -> Result<MirrorSession, Code> {
    let arguments: Vec<&str> = [MODE, role].iter().chain(options).copied().collect();
    mirror_process::start(role, own_program().map_err(|_| MIRROR_FAILED)?, &arguments, None)
}

impl AppMirror for Ends {
    fn status(&self) -> MirrorStatus {
        let running = windows::running();
        MirrorStatus {
            supported: windows::installed() && remote_desktop::makes_screens(),
            screen_recording: permission().is_some_and(|permission| permission.given()),
            accessibility: running,
            sign_out: !running && windows::turned_on(),
        }
    }

    fn request(&self, asked: MirrorPermission) -> MirrorStatus {
        match asked {
            MirrorPermission::ScreenRecording => {
                let asked = permission().ok_or(Refusal::Portal).and_then(|permission| Session::open(&permission, Controls::OwnScreen, portal::PERSON));
                drop(asked);
            }
            MirrorPermission::Accessibility => {
                if let Err(error) = windows::turn_on() {
                    eprintln!("lazy-worker: the extension of GNOME does not turn on: {error}");
                }
            }
        }
        self.status()
    }

    fn share(&self, bundle_id: &str, path: &Path, size: MirrorSize) -> Result<MirrorSession, Code> {
        // The path is the entry that the scan of this device found.
        let named = path.is_absolute() && path.extension().is_some_and(|kind| kind == "desktop") && path.file_stem().is_some_and(|name| name == bundle_id);
        let Some(entry) = path.to_str().filter(|_| named && valid_bundle_id(bundle_id) && size.valid()) else { return Err(MIRROR_FAILED) };
        start("host", &["--bundle", bundle_id, "--path", entry, "--size", &format!("{}x{}", size.width, size.height)])
    }

    fn show(&self, title: &str, words: MirrorWords) -> Result<MirrorSession, Code> {
        let close_after = words.close_after_minutes.to_string();
        start("view", &["--title", title, "--waiting", words.waiting, "--language", words.language, "--close-after", &close_after])
    }

    fn runs_commands(&self, bundle_id: &str) -> bool {
        runs_commands(bundle_id)
    }

    fn keep_log(&self, path: PathBuf) {
        mirror_process::keep_log(path);
        dock::sweep();
        // The counts are only the ones that are said from now on.
        badges::known();
    }

    fn badges(&self) -> std::collections::HashMap<String, String> {
        badges::known()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_refuses_what_is_no_entry_of_the_app_before_it_starts_anything() {
        let share = |app: &str, path: &str, size| Ends.share(app, Path::new(path), size).err();
        let entry = "/usr/share/applications/org.gnome.Calculator.desktop";
        assert_eq!(share("--title", "/usr/share/applications/--title.desktop", MirrorSize::DEFAULT), Some(MIRROR_FAILED));
        assert_eq!(share("org.gnome.Calculator", entry, MirrorSize { width: 1, height: 1 }), Some(MIRROR_FAILED));
        assert_eq!(share("org.gnome.Calculator", "org.gnome.Calculator.desktop", MirrorSize::DEFAULT), Some(MIRROR_FAILED));
        assert_eq!(share("org.gnome.Nautilus", entry, MirrorSize::DEFAULT), Some(MIRROR_FAILED));
    }

    #[test]
    fn the_package_brings_the_extension_that_the_app_asks_for() {
        let about: serde_json::Value = serde_json::from_str(include_str!("../../../linux/extension/metadata.json")).unwrap();
        assert_eq!(about["uuid"], windows::EXTENSION);
        let package = include_str!("../../../tauri.linux.conf.json");
        for file in ["extension.js", "metadata.json"] {
            assert!(package.contains(&format!("/usr/share/gnome-shell/extensions/{}/{file}\"", windows::EXTENSION)), "{file}");
        }
        assert!(include_str!("../../../linux/extension/extension.js").contains(&format!("'{}'", windows::NAME)));
    }
}
