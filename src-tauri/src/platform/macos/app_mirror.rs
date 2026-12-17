//! The macOS adapter of `AppMirror`: the bundled `app-mirror-helper` (`native/mirror`), one process for each end.
//! It captures with ScreenCaptureKit on a display of its own and posts real events, so macOS asks the person for
//! Screen Recording and Accessibility in the name of the app that started it.

use crate::platform::{
    AppMirror, Code, MirrorPermission, MirrorWords, MirrorProcess, MirrorSession, MirrorSize, MirrorStatus, valid_bundle_id, MIRROR_FAILED, MIRROR_NOT_ALLOWED, MIRROR_UNSUPPORTED,
};
use std::{
    path::{Component, Path, PathBuf},
    process::{Child, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

/// The exit codes of the helper (`native/mirror/main.swift`).
const EXIT_UNSUPPORTED: i32 = 3;
const EXIT_NOT_ALLOWED: i32 = 4;

pub fn adapter() -> Arc<dyn AppMirror> {
    Arc::new(Helper)
}

struct Helper;

fn program() -> Result<PathBuf, Code> {
    Ok(std::env::current_exe().map_err(|_| MIRROR_FAILED)?.with_file_name("app-mirror-helper"))
}

/// Why the helper ended, from its exit code.
fn reason(code: Option<i32>) -> Result<(), Code> {
    match code {
        Some(0) => Ok(()),
        Some(EXIT_UNSUPPORTED) => Err(MIRROR_UNSUPPORTED),
        Some(EXIT_NOT_ALLOWED) => Err(MIRROR_NOT_ALLOWED),
        _ => Err(MIRROR_FAILED),
    }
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

/// How long the helper has to put things back (held keys, the window) after it is asked to end.
const END_WAIT: Duration = Duration::from_millis(1500);
/// The viewer shows why the other device ended the mirror for a few seconds before it ends: it is given that long.
const VIEW_END_WAIT: Duration = Duration::from_millis(5000);

struct Running {
    child: Child,
    role: &'static str,
    exit: Option<String>,
    /// Temporary per-mirror `.app` shim folder removed once the viewer process has exited.
    bundle: Option<PathBuf>,
}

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
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in name.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("com.rendis.lazyworker.mirror.v{hash:016x}")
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

/// The diagnostic lines of the helpers, kept on this device only. They name no window title or content: the
/// helper writes fixed words and numbers.
static LOG: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// The file is closed and a new one started when it passes this.
const LOG_MAX: u64 = 1 << 20;

/// Adds one line to the log, keeping it under `LOG_MAX` with one older file beside it.
fn append_line(path: &std::path::Path, line: &str) {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let _guard = LOG_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(directory) = path.parent() {
        if !directory.is_dir() && crate::preferences::prepare(directory).is_err() {
            return;
        }
    }
    if std::fs::metadata(path).is_ok_and(|meta| meta.len() >= LOG_MAX) {
        let _ = std::fs::rename(path, path.with_extension("log.old"));
    }
    let clean: String = line.chars().filter(|c| !c.is_control()).take(400).collect();
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(path) {
        let _ = writeln!(file, "{stamp} {clean}");
    }
}

fn log_line(text: &str) {
    if let Some(path) = LOG.get() {
        append_line(path, text);
    }
}

/// How an exit status reads in the log.
fn describe(status: std::process::ExitStatus) -> String {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("code {code}"),
        (None, Some(signal)) => format!("signal {signal}"),
        _ => "unknown".to_owned(),
    }
}

impl Running {
    fn record(&mut self, status: std::process::ExitStatus) {
        if self.exit.is_none() {
            let text = describe(status);
            log_line(&format!("{} exit {text}", self.role));
            self.exit = Some(text);
        }
        self.cleanup_bundle();
    }

    fn cleanup_bundle(&mut self) {
        if let Some(root) = self.bundle.take() {
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

impl MirrorProcess for Running {
    fn end(&mut self) {
        // It is asked first, so it lets go of held keys and puts the window back; then it is ended for sure.
        let mut by_itself = None;
        if matches!(self.child.try_wait(), Ok(None)) {
            if let Ok(id) = libc::pid_t::try_from(self.child.id()) {
                // SAFETY: `kill` takes plain numbers, and the child is ours and not waited for yet, so the id is its own.
                unsafe { libc::kill(id, libc::SIGTERM) };
            }
            let until = Instant::now() + if self.role == "view" { VIEW_END_WAIT } else { END_WAIT };
            while Instant::now() < until {
                match self.child.try_wait() {
                    Ok(Some(status)) => {
                        by_itself = Some(status);
                        break;
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                    Err(_) => break,
                }
            }
        }
        if by_itself.is_none() && matches!(self.child.try_wait(), Ok(None)) {
            log_line(&format!("{} did not end when asked and was killed", self.role));
        }
        let _ = self.child.kill();
        if let Ok(status) = self.child.wait() {
            self.record(status);
        }
    }

    fn wait(&mut self) -> Result<(), Code> {
        let status = self.child.wait().map_err(|_| MIRROR_FAILED)?;
        self.record(status);
        reason(status.code())
    }

    fn exit(&self) -> Option<String> {
        self.exit.clone()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.end();
        self.cleanup_bundle();
    }
}

/// Copies what the helper says on its error output into the log, line by line, until it ends.
fn keep_lines(role: &'static str, source: std::process::ChildStderr) {
    use std::io::{BufRead, Read};
    let _ = std::thread::Builder::new().name("app-mirror-log".into()).spawn(move || {
        // A line is read up to a bound, so a helper cannot fill memory with one.
        let mut reader = std::io::BufReader::new(source);
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.by_ref().take(1024).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => log_line(&format!("{role} {}", String::from_utf8_lossy(&line).trim_end())),
            }
        }
    });
}

fn start(role: &'static str, arguments: &[&str]) -> Result<MirrorSession, Code> {
    start_at(role, program()?, arguments, None)
}

fn start_at(role: &'static str, executable: PathBuf, arguments: &[&str], bundle: Option<PathBuf>) -> Result<MirrorSession, Code> {
    let cleanup = |dir: Option<PathBuf>| {
        if let Some(dir) = dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    };
    let mut child = match crate::spawn::command(executable)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => {
            cleanup(bundle);
            return Err(MIRROR_FAILED);
        }
    };
    if let Some(lines) = child.stderr.take() {
        keep_lines(role, lines);
    }
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        cleanup(bundle);
        return Err(MIRROR_FAILED);
    };
    Ok(MirrorSession { input: Box::new(input), output: Box::new(output), process: Box::new(Running { child, role, exit: None, bundle }) })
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

    fn share(&self, bundle_id: &str, path: &std::path::Path, size: MirrorSize) -> Result<MirrorSession, Code> {
        // The path is the one the scan of this device found. It is absolute and follows its own option, so it is
        // never read as one, and the program checks that the application there has this bundle id.
        let Some(path) = path.to_str().filter(|_| path.is_absolute()) else { return Err(MIRROR_FAILED) };
        if !valid_bundle_id(bundle_id) || !size.valid() {
            return Err(MIRROR_FAILED);
        }
        start("host", &["host", "--bundle", bundle_id, "--path", path, "--size", &format!("{}x{}", size.width, size.height)])
    }

    fn show(&self, title: &str, words: MirrorWords) -> Result<MirrorSession, Code> {
        // Each text is one argument of its own after its option, so it can never become an option.
        let helper = program()?;
        let close_after = words.close_after_minutes.to_string();
        let arguments = [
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
        if let Some(dir) = LOG.get().and_then(|path| path.parent()).map(|dir| dir.join("viewers")) {
            match prepare_viewer_bundle(&dir, &helper, title) {
                Ok(bundle) => return start_at("view", bundle.executable, &arguments, Some(bundle.root)),
                Err(err) => log_line(&format!("view bundle fallback: {:?}", err.kind())),
            }
        }
        start_at("view", helper, &arguments, None)
    }

    fn keep_log(&self, path: PathBuf) {
        if let Some(dir) = path.parent() {
            sweep_viewers(&dir.join("viewers"));
        }
        let _ = LOG.set(path);
    }

    fn runs_commands(&self, bundle_id: &str) -> bool {
        TERMINALS.iter().any(|terminal| terminal.eq_ignore_ascii_case(bundle_id))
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
    fn an_exit_code_says_why_the_helper_ended() {
        assert_eq!(reason(Some(0)), Ok(()));
        assert_eq!(reason(Some(EXIT_UNSUPPORTED)), Err(MIRROR_UNSUPPORTED));
        assert_eq!(reason(Some(EXIT_NOT_ALLOWED)), Err(MIRROR_NOT_ALLOWED));
        assert_eq!(reason(Some(1)), Err(MIRROR_FAILED));
        assert_eq!(reason(None), Err(MIRROR_FAILED));
    }

    #[test]
    fn the_log_is_private_and_stays_bounded() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("mirror-log-{}", std::process::id()));
        let path = base.join("remote").join("mirror.log");
        append_line(&path, "host first\nline");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(std::fs::read_to_string(&path).unwrap().trim_end().ends_with("host firstline"));
        std::fs::write(&path, vec![b'x'; usize::try_from(LOG_MAX).unwrap()]).unwrap();
        append_line(&path, "host after");
        assert!(path.with_extension("log.old").exists());
        assert!(std::fs::metadata(&path).unwrap().len() < 100);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn sharing_refuses_a_name_that_is_not_an_identifier_before_it_starts_anything() {
        assert_eq!(Helper.share("--title", std::path::Path::new("/Applications/TextEdit.app"), MirrorSize::DEFAULT).err(), Some(MIRROR_FAILED));
        assert_eq!(Helper.share("com.apple.TextEdit", std::path::Path::new("/Applications/TextEdit.app"), MirrorSize { width: 1, height: 1 }).err(), Some(MIRROR_FAILED));
        assert_eq!(Helper.share("com.apple.TextEdit", std::path::Path::new("TextEdit.app"), MirrorSize::DEFAULT).err(), Some(MIRROR_FAILED));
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
