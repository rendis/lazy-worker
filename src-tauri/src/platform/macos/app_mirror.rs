//! The macOS adapter of `AppMirror`: the bundled `app-mirror-helper` (`native/mirror`), one process for each end.
//! It captures with ScreenCaptureKit on a display of its own and posts real events, so macOS asks the person for
//! Screen Recording and Accessibility in the name of the app that started it.

use super::old_displays;
use crate::platform::{
    unix::mirror_process, AppMirror, Code, MirrorPermission, MirrorSession, MirrorSize, MirrorStatus, MirrorWords, valid_bundle_id, MIRROR_FAILED,
};
use std::{
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

pub fn adapter() -> Arc<dyn AppMirror> {
    Arc::new(Helper)
}

struct Helper;

fn program() -> Result<PathBuf, Code> {
    Ok(std::env::current_exe().map_err(|_| MIRROR_FAILED)?.with_file_name("app-mirror-helper"))
}

/// The terminal programs: typing in one is running commands. The list cannot hold every program that runs commands
/// (an editor with a terminal inside), which is why the capability says it is control of the session. The system's
/// own programs that run a shell script as one of their steps are in it.
const TERMINALS: [&str; 14] = [
    "com.apple.Terminal",
    "com.googlecode.iterm2",
    "dev.warp.Warp-Stable",
    "net.kovidgoyal.kitty",
    "com.mitchellh.ghostty",
    "org.alacritty",
    "io.alacritty",
    "com.github.wez.wezterm",
    "co.zeit.hyper",
    "org.tabby",
    "com.raphaelamorim.rio",
    "com.apple.ScriptEditor2",
    "com.apple.Automator",
    "com.apple.shortcuts",
];

/// Sequence counter so concurrent viewer shims never collide on disk.
static VIEWER_SEQ: AtomicU64 = AtomicU64::new(1);

/// Maximum UTF-8 bytes kept for a viewer `.app` bundle name (well below macOS's 255-byte filename limit).
const MAX_BUNDLE_NAME_BYTES: usize = 200;
/// Maximum Unicode scalar values kept for a viewer `.app` bundle name.
const MAX_BUNDLE_NAME_CHARS: usize = 120;

/// Sanitizes a window title (`<App> · <device>`) into a single safe `.app` bundle display name.
fn clean_bundle_name(title: &str) -> String {
    let mapped: String = title
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '/' | ':' => '-',
            other => other,
        })
        .collect();
    let trimmed = mapped.trim_start_matches(|c: char| c.is_whitespace() || c == '.').trim_end();
    let mut name = String::new();
    for (count, ch) in trimmed.chars().enumerate() {
        if count >= MAX_BUNDLE_NAME_CHARS || name.len() + ch.len_utf8() > MAX_BUNDLE_NAME_BYTES {
            break;
        }
        name.push(ch);
    }
    let clean = name.trim();
    if clean.is_empty() {
        return "Remote app".to_owned();
    }
    let mut components = Path::new(clean).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => clean.to_owned(),
        _ => "Remote app".to_owned(),
    }
}

/// Stable reverse-DNS identifier for a viewer shim of `name`, so distinct mirrored apps get distinct identities
/// while reopening the same app reuses its LaunchServices entry.
fn viewer_bundle_id(name: &str) -> String {
    format!("com.rendis.lazyworker.mirror.v{:016x}", mirror_process::stable_hash(name))
}

fn create_private_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

struct ViewerBundle {
    root: PathBuf,
    executable: PathBuf,
}

/// Builds a lightweight `<name>.app` bundle under `base/<pid>-<seq>/` whose executable symlinks to `helper`.
/// macOS Dock derives a tile's hover label from the process's `LSBundlePath`, so launching `view` through this
/// bundle makes the Dock, menu bar, and App Switcher show `<App> · <device>` instead of `Lazy Worker`.
fn prepare_viewer_bundle(base: &Path, helper: &Path, title: &str) -> std::io::Result<ViewerBundle> {
    use std::os::unix::fs::{symlink, OpenOptionsExt};
    create_private_dir(base)?;
    let name = clean_bundle_name(title);
    let seq = VIEWER_SEQ.fetch_add(1, Ordering::Relaxed);
    let root = base.join(format!("{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let build = (|| -> std::io::Result<PathBuf> {
        let bundle = root.join(format!("{name}.app"));
        let contents = bundle.join("Contents");
        let macos = contents.join("MacOS");
        create_private_dir(&root)?;
        create_private_dir(&bundle)?;
        create_private_dir(&contents)?;
        create_private_dir(&macos)?;

        let executable = macos.join("app-mirror-helper");
        symlink(helper, &executable)?;

        let mut info = plist::Dictionary::new();
        info.insert("CFBundleIdentifier".into(), plist::Value::String(viewer_bundle_id(&name)));
        info.insert("CFBundleName".into(), plist::Value::String(name.clone()));
        info.insert("CFBundleDisplayName".into(), plist::Value::String(name));
        info.insert("CFBundleExecutable".into(), plist::Value::String("app-mirror-helper".into()));
        info.insert("CFBundlePackageType".into(), plist::Value::String("APPL".into()));
        info.insert("CFBundleInfoDictionaryVersion".into(), plist::Value::String("6.0".into()));
        info.insert("CFBundleShortVersionString".into(), plist::Value::String("1.0".into()));
        info.insert("LSMinimumSystemVersion".into(), plist::Value::String("12.0".into()));

        if let Some(icon) = helper.parent().and_then(Path::parent).map(|parent| parent.join("Resources/icon.icns")).filter(|path| path.is_file()) {
            let resources = contents.join("Resources");
            create_private_dir(&resources)?;
            symlink(icon, resources.join("icon.icns"))?;
            info.insert("CFBundleIconFile".into(), plist::Value::String("icon.icns".into()));
        }

        let mut file = std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(contents.join("Info.plist"))?;
        plist::Value::Dictionary(info).to_writer_xml(&mut file).map_err(std::io::Error::other)?;
        Ok(executable)
    })();
    match build {
        Ok(executable) => Ok(ViewerBundle { root, executable }),
        Err(err) => {
            let _ = std::fs::remove_dir_all(&root);
            Err(err)
        }
    }
}

/// Removes leftover viewer bundle folders created by processes that are no longer running, or by an earlier
/// process that happened to share this process's PID before startup.
fn sweep_viewers(base: &Path) {
    let Ok(entries) = std::fs::read_dir(base) else { return };
    let current = libc::pid_t::try_from(std::process::id()).ok();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(text) = name.to_str() else { continue };
        let Some((pid_text, _)) = text.split_once('-') else { continue };
        let Ok(pid) = pid_text.parse::<libc::pid_t>() else { continue };
        if pid <= 0 {
            continue;
        }
        // SAFETY: `kill(pid, 0)` checks process existence without delivering a signal.
        let gone = current == Some(pid)
            || (unsafe { libc::kill(pid, 0) } != 0
                && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH));
        if gone {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

impl AppMirror for Helper {
    fn status(&self) -> MirrorStatus {
        let Ok(program) = program() else { return MirrorStatus::default() };
        crate::spawn::command(program)
            .arg("status")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| serde_json::from_slice(&output.stdout).ok())
            .unwrap_or_default()
    }

    fn request(&self, permission: MirrorPermission) -> MirrorStatus {
        let Ok(program) = program() else { return MirrorStatus::default() };
        crate::spawn::command(program)
            .args(["request", permission.word()])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| serde_json::from_slice(&output.stdout).ok())
            .unwrap_or_default()
    }

    fn share(&self, bundle_id: &str, path: &std::path::Path, size: MirrorSize, automatic: bool) -> Result<MirrorSession, Code> {
        // The path is the one the scan of this device found. It is absolute and follows its own option, so it is
        // never read as one, and the program checks that the application there has this bundle id.
        let Some(path) = path.to_str().filter(|_| path.is_absolute()) else { return Err(MIRROR_FAILED) };
        if !valid_bundle_id(bundle_id) || !size.valid() {
            return Err(MIRROR_FAILED);
        }
        let size = format!("{}x{}", size.width, size.height);
        let mut arguments = vec!["host", "--bundle", bundle_id, "--path", path, "--size", &size];
        if automatic {
            arguments.extend(["--automatic", "yes"]);
        }
        mirror_process::start("host", program()?, &arguments, None)
    }

    fn show(&self, title: &str, words: MirrorWords) -> Result<MirrorSession, Code> {
        // Each text is one argument of its own after its option, so it can never become an option.
        let helper = program()?;
        let close_after = words.close_after_minutes.to_string();
        let place = mirror_process::place(title);
        let mut arguments = vec![
            "view",
            "--title",
            title,
            "--waiting",
            words.waiting,
            "--language",
            words.language,
            "--close-after",
            &close_after,
        ];
        if let Some(place) = place.as_ref().and_then(|place| place.to_str()) {
            arguments.extend(["--place", place]);
        }
        if words.quiet {
            arguments.extend(["--quiet", "yes"]);
        }
        if let Some(dir) = mirror_process::folder().map(|dir| dir.join("viewers")) {
            match prepare_viewer_bundle(&dir, &helper, title) {
                Ok(bundle) => return mirror_process::start("view", bundle.executable, &arguments, Some(bundle.root)),
                Err(err) => mirror_process::log_line(&format!("view bundle fallback: {:?}", err.kind())),
            }
        }
        mirror_process::start("view", helper, &arguments, None)
    }

    fn keep_log(&self, path: PathBuf) {
        if let Some(dir) = path.parent() {
            sweep_viewers(&dir.join("viewers"));
            mirror_process::sweep_places(dir);
        }
        mirror_process::keep_log(path);
    }

    fn runs_commands(&self, bundle_id: &str) -> bool {
        TERMINALS.iter().any(|terminal| terminal.eq_ignore_ascii_case(bundle_id))
    }

    fn old_displays(&self) -> Result<usize, Code> {
        Ok(old_displays::list(&program()?)?.len())
    }

    fn forget_old_displays(&self) -> Result<(), Code> {
        old_displays::forget(&program()?)
    }

    fn badges(&self) -> std::collections::HashMap<String, String> {
        // Several devices read the list again and again: one read of the Dock serves them all for a moment.
        static LAST: std::sync::Mutex<Option<(std::time::Instant, std::collections::HashMap<String, String>)>> = std::sync::Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((at, labels)) = last.as_ref() {
            if at.elapsed() < BADGES_AGE {
                return labels.clone();
            }
        }
        let labels = read_badges();
        *last = Some((std::time::Instant::now(), labels.clone()));
        labels
    }
}

/// How long one read of the Dock labels serves every caller.
const BADGES_AGE: std::time::Duration = std::time::Duration::from_secs(5);

/// The Dock labels, read by the helper, which ends by itself after three seconds when the Dock does not answer.
fn read_badges() -> std::collections::HashMap<String, String> {
    let Ok(program) = program() else { return Default::default() };
    // The helper reads the labels of the Dock through Accessibility, which the app has or not; it never asks.
    let read: std::collections::HashMap<String, String> = crate::spawn::command(program)
        .arg("badges")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| serde_json::from_slice(&output.stdout).ok())
        .unwrap_or_default();
    read.into_iter()
        .filter(|(id, _)| valid_bundle_id(id))
        .filter_map(|(id, label)| crate::platform::app_mirror::clean_badge(&label).map(|label| (id, label)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_refuses_a_name_that_is_not_an_identifier_before_it_starts_anything() {
        assert_eq!(Helper.share("--title", std::path::Path::new("/Applications/TextEdit.app"), MirrorSize::DEFAULT, false).err(), Some(MIRROR_FAILED));
        assert_eq!(Helper.share("com.apple.TextEdit", std::path::Path::new("/Applications/TextEdit.app"), MirrorSize { width: 1, height: 1 }, false).err(), Some(MIRROR_FAILED));
        assert_eq!(Helper.share("com.apple.TextEdit", std::path::Path::new("TextEdit.app"), MirrorSize::DEFAULT, false).err(), Some(MIRROR_FAILED));
    }

    #[test]
    fn viewer_bundle_names_stay_single_safe_components() {
        assert_eq!(clean_bundle_name("Claude · MacBook Pro"), "Claude · MacBook Pro");
        assert_eq!(clean_bundle_name("App/Sub:1\n\t"), "App-Sub-1");
        assert_eq!(clean_bundle_name(".."), "Remote app");
        assert_eq!(clean_bundle_name("...hidden"), "hidden");
        assert_eq!(clean_bundle_name(" . ..hidden"), "hidden");
        assert_eq!(clean_bundle_name(" . . "), "Remote app");
        assert_eq!(clean_bundle_name("   \u{7}  "), "Remote app");
        let long = "é".repeat(150);
        let cleaned = clean_bundle_name(&long);
        assert!(cleaned.len() <= MAX_BUNDLE_NAME_BYTES);
        assert!(cleaned.chars().count() <= MAX_BUNDLE_NAME_CHARS);
    }

    #[test]
    fn viewer_bundle_is_private_valid_and_sweeps_dead_pids() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("mirror-viewers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let fake_app = base.join("App.app/Contents");
        std::fs::create_dir_all(fake_app.join("MacOS")).unwrap();
        std::fs::create_dir_all(fake_app.join("Resources")).unwrap();
        let helper = fake_app.join("MacOS/app-mirror-helper");
        std::fs::write(&helper, b"#!/bin/sh\n").unwrap();
        std::fs::write(fake_app.join("Resources/icon.icns"), b"icns").unwrap();

        let viewers = base.join("viewers");
        let made = prepare_viewer_bundle(&viewers, &helper, "Claude · Mac Mini").unwrap();
        let bundle_dir = made.root.join("Claude · Mac Mini.app");
        assert_eq!(made.executable, bundle_dir.join("Contents/MacOS/app-mirror-helper"));
        assert_eq!(std::fs::read_link(&made.executable).unwrap(), helper);
        assert_eq!(std::fs::metadata(&made.root).unwrap().permissions().mode() & 0o777, 0o700);
        let plist_path = bundle_dir.join("Contents/Info.plist");
        assert_eq!(std::fs::metadata(&plist_path).unwrap().permissions().mode() & 0o777, 0o600);
        let dict = plist::Value::from_file(&plist_path).unwrap().into_dictionary().unwrap();
        assert_eq!(dict.get("CFBundleDisplayName").and_then(plist::Value::as_string), Some("Claude · Mac Mini"));
        assert_eq!(dict.get("CFBundleName").and_then(plist::Value::as_string), Some("Claude · Mac Mini"));
        assert_eq!(dict.get("CFBundleExecutable").and_then(plist::Value::as_string), Some("app-mirror-helper"));
        assert_eq!(dict.get("CFBundleIconFile").and_then(plist::Value::as_string), Some("icon.icns"));
        assert!(bundle_dir.join("Contents/Resources/icon.icns").is_symlink());

        // Startup sweep removes dead-PID and recycled-PID leftovers, while another live process's folder stays.
        let stale = viewers.join("999999-1");
        let other_live = viewers.join(format!("{}-1", unsafe { libc::getppid() }));
        std::fs::create_dir_all(&stale).unwrap();
        std::fs::create_dir_all(&other_live).unwrap();
        sweep_viewers(&viewers);
        assert!(!stale.exists());
        assert!(!made.root.exists());
        assert!(other_live.exists());

        std::fs::remove_dir_all(&base).unwrap();
    }
}
