//! The launches that outlive a restart of Lazy Worker.
//!
//! A client that this Mac opened keeps running when Lazy Worker restarts, for an update or a
//! reinstall, but the listener or the gateway it was given ends with the old process. The launches
//! whose process runs are written to `FILE` in the config folder (0600), so the next Lazy Worker can
//! bring the keyless listener of a desktop app back on the same port, or tell the person which client
//! lost its way out.
//!
//! The file holds no secret: the launch id, the client id, its saved route, the port of a keyless
//! listener, and the process (its id and when it started, so a process id that the system gives
//! again is not taken for the old one). A proxy key or a token lives in memory only, so a keyed
//! launch is never restored: it is listed so its card can say to open it again.

use crate::platform::{ProcessId, ProcessIdentity, Processes};
use crate::proxy::Route;
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub const FILE: &str = "proxy-launches.json";
/// Direct desktop app launches (Plan route) opened by Lazy Worker, kept apart so `proxy-launches.json` never changes shape.
pub const DIRECT_FILE: &str = "proxy-direct.json";
/// Launches the file keeps at most, and the bytes it may have, so a broken file costs nothing.
const MAX_ENTRIES: usize = 64;
const MAX_BYTES: u64 = 64 * 1024;

/// What a launch was given to leave this Mac.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Listener {
    /// The keyless listener of a desktop app (`Admission::Open`), on this port of `127.0.0.1`.
    Open { port: u16 },
    /// A listener or a gateway that takes a key or a token of the launch, which only memory held.
    Keyed,
}

/// One launch whose process ran when it was written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Remembered {
    pub launch: String,
    /// The id of the client (`ProxyApp::id`).
    pub client: String,
    /// The route the client had saved when it opened.
    pub route: Route,
    pub listener: Listener,
    pub pid: i32,
    /// When the process started, in seconds and microseconds.
    pub started: (u64, u64),
}

impl Remembered {
    /// Only what this app writes: a launch id and a client id of our own form, a well-formed route,
    /// a real process, and a port that an app could have been given.
    fn valid(&self) -> bool {
        let short_id = |text: &str, limit: usize| !text.is_empty() && text.len() <= limit && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        let port = match self.listener {
            Listener::Open { port } => port >= 1024,
            Listener::Keyed => true,
        };
        short_id(&self.launch, 32) && short_id(&self.client, 64) && self.route.well_formed() && self.pid > 1 && port
    }
}

/// One direct desktop launch opened by Lazy Worker on this device (`Route::Plan`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Direct {
    pub client: String,
    pub pid: i32,
    pub started: (u64, u64),
}

impl Direct {
    fn valid(&self) -> bool {
        !self.client.is_empty()
            && self.client.len() <= 64
            && self.client.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            && self.pid > 1
    }
}

/// The launches of this process, mirrored in the file.
pub struct Store {
    path: Option<PathBuf>,
    direct_path: Option<PathBuf>,
    entries: Mutex<Vec<Remembered>>,
    direct: Mutex<Vec<Direct>>,
}

impl Store {
    /// A store that writes nothing, for tests.
    #[cfg(test)]
    pub fn memory() -> Self {
        Self { path: None, direct_path: None, entries: Mutex::default(), direct: Mutex::default() }
    }

    /// A store that writes `FILE` in `directory`, which `preferences::prepare` made. It starts with the
    /// launches that `load` read, since those that come back stay listed.
    pub fn at(directory: &Path, kept: Vec<Remembered>) -> Self {
        Self {
            path: Some(directory.join(FILE)),
            direct_path: Some(directory.join(DIRECT_FILE)),
            entries: Mutex::new(kept),
            direct: Mutex::new(load_direct(directory)),
        }
    }

    pub fn add(&self, entry: Remembered) {
        let Ok(mut entries) = self.entries.lock() else { return };
        if entries.len() >= MAX_ENTRIES {
            return;
        }
        entries.retain(|kept| kept.launch != entry.launch);
        entries.push(entry);
        self.write(&entries);
    }

    pub fn remove(&self, launch: &str) {
        let Ok(mut entries) = self.entries.lock() else { return };
        let before = entries.len();
        entries.retain(|kept| kept.launch != launch);
        if entries.len() != before {
            self.write(&entries);
        }
    }

    /// Whether a launch of the client `client` is written down and its process still runs.
    pub fn runs(&self, client: &str, processes: &dyn Processes) -> bool {
        self.entries.lock().is_ok_and(|entries| entries.iter().any(|entry| entry.client == client && alive(processes, entry)))
    }

    /// Whether a launch of the client `client` through exactly `route` is written down and its process still runs.
    pub fn runs_through(&self, client: &str, route: &crate::proxy::Route, processes: &dyn Processes) -> bool {
        self.entries.lock().is_ok_and(|entries| entries.iter().any(|entry| entry.client == client && entry.route == *route && alive(processes, entry)))
    }

    /// Remembers a direct desktop launch of `client` with `(pid, started)`, replacing any earlier one for `client`.
    pub fn set_direct(&self, client: &str, pid: i32, started: (u64, u64)) {
        let entry = Direct { client: client.to_owned(), pid, started };
        if !entry.valid() {
            return;
        }
        let Ok(mut entries) = self.direct.lock() else { return };
        entries.retain(|kept| kept.client != client);
        if entries.len() < MAX_ENTRIES {
            entries.push(entry);
        }
        Self::write_file(self.direct_path.as_deref(), &entries);
    }

    /// Whether a direct launch of `client` is written down and its exact process still runs.
    pub fn runs_direct(&self, client: &str, processes: &dyn Processes) -> bool {
        self.direct.lock().is_ok_and(|entries| {
            entries.iter().any(|entry| {
                entry.client == client
                    && u32::try_from(entry.pid)
                        .is_ok_and(|pid| processes.alive(&ProcessIdentity { pid: ProcessId(pid), started: entry.started }))
            })
        })
    }

    /// Writes the list through a new file of mode 0600, then renames it over the old one.
    fn write(&self, entries: &[Remembered]) {
        Self::write_file(self.path.as_deref(), entries);
    }

    fn write_file<T: Serialize>(path: Option<&Path>, entries: &[T]) {
        use std::os::unix::fs::OpenOptionsExt;
        let Some(path) = path else { return };
        let Ok(data) = serde_json::to_vec(entries) else { return };
        let temporary = path.with_extension("tmp");
        let _ = std::fs::remove_file(&temporary);
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .and_then(|mut file| file.write_all(&data));
        if written.is_ok() {
            let _ = std::fs::rename(&temporary, path);
        } else {
            let _ = std::fs::remove_file(&temporary);
        }
    }
}

/// The direct desktop launches in `DIRECT_FILE`. Missing, oversized, or broken files read as empty.
pub fn load_direct(directory: &Path) -> Vec<Direct> {
    let path = directory.join(DIRECT_FILE);
    let too_big = std::fs::metadata(&path).map_or(true, |meta| meta.len() > MAX_BYTES);
    if too_big {
        return Vec::new();
    }
    let Ok(data) = std::fs::read(&path) else { return Vec::new() };
    let entries: Vec<Direct> = serde_json::from_slice(&data).unwrap_or_default();
    entries.into_iter().filter(Direct::valid).take(MAX_ENTRIES).collect()
}

/// The launches in the file of `directory`. A file that is missing, too big, or broken reads as none,
/// and an entry that this app would not write is left out.
pub fn load(directory: &Path) -> Vec<Remembered> {
    let path = directory.join(FILE);
    let too_big = std::fs::metadata(&path).map_or(true, |meta| meta.len() > MAX_BYTES);
    if too_big {
        return Vec::new();
    }
    let Ok(data) = std::fs::read(&path) else { return Vec::new() };
    let entries: Vec<Remembered> = serde_json::from_slice(&data).unwrap_or_default();
    entries.into_iter().filter(Remembered::valid).take(MAX_ENTRIES).collect()
}

/// True while the process of `entry` runs: the same id, started at the same time.
pub fn alive(processes: &dyn Processes, entry: &Remembered) -> bool {
    u32::try_from(entry.pid).is_ok_and(|pid| processes.alive(&ProcessIdentity { pid: ProcessId(pid), started: entry.started }))
}

/// When the process `pid` of this user started, while it runs.
pub fn started(processes: &dyn Processes, pid: i32) -> Option<(u64, u64)> {
    processes.info(ProcessId(u32::try_from(pid).ok()?)).map(|process| process.started)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(name: &str) -> PathBuf {
        let directory = crate::test_support::temp_root().join(format!("lw-launches-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    fn entry(launch: &str) -> Remembered {
        Remembered {
            launch: launch.into(),
            client: "claude-app".into(),
            route: Route::DevicePlan { device: "0123456789abcdef0123456789abcdef".into() },
            listener: Listener::Open { port: 50123 },
            pid: 4242,
            started: (1, 2),
        }
    }

    #[test]
    fn the_file_is_private_and_reads_back_only_what_this_app_writes() {
        use std::os::unix::fs::PermissionsExt;
        let dir = directory("file");
        let store = Store::at(&dir, Vec::new());
        store.add(entry("a1b2"));
        store.add(Remembered { listener: Listener::Keyed, ..entry("c3d4") });
        let mode = std::fs::metadata(dir.join(FILE)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(load(&dir).len(), 2);
        store.remove("a1b2");
        assert_eq!(load(&dir), vec![Remembered { listener: Listener::Keyed, ..entry("c3d4") }]);

        // Entries this app would not write are left out, and a broken file reads as none.
        let odd = [
            Remembered { route: Route::DevicePlan { device: "../x".into() }, ..entry("e5") },
            Remembered { pid: 1, ..entry("e6") },
            Remembered { listener: Listener::Open { port: 80 }, ..entry("e7") },
            Remembered { client: "a b".into(), ..entry("e8") },
        ];
        std::fs::write(dir.join(FILE), serde_json::to_vec(&odd).unwrap()).unwrap();
        assert!(load(&dir).is_empty());
        std::fs::write(dir.join(FILE), b"not json").unwrap();
        assert!(load(&dir).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_process_is_alive_only_with_the_same_start() {
        let processes = crate::platform::fake::Processes::default();
        let process = processes.start(4243);
        let pid = 4243;
        let start = started(&processes, pid).unwrap();
        assert_eq!(start, process.started);
        assert!(alive(&processes, &Remembered { pid, started: start, ..entry("f1") }));
        assert!(!alive(&processes, &Remembered { pid, started: (start.0 + 1, start.1), ..entry("f1") }));
        assert!(!alive(&processes, &Remembered { pid: -1, started: start, ..entry("f1") }));
        processes.end(process.pid);
        assert!(!alive(&processes, &Remembered { pid, started: start, ..entry("f1") }));
        assert_eq!(started(&processes, pid), None);
    }

    #[test]
    fn direct_launch_persists_privately_and_matches_exact_process_identity() {
        let dir = directory("direct");
        let processes = crate::platform::fake::Processes::default();
        let proc1 = processes.start(5101);
        let store = Store::at(&dir, Vec::new());
        store.set_direct("claude-app", 5101, proc1.started);
        assert_eq!(crate::platform::file_mode(&dir.join(DIRECT_FILE)).unwrap(), 0o600);
        assert!(store.runs_direct("claude-app", &processes));

        // Reloading from disk keeps the identity.
        let reloaded = Store::at(&dir, Vec::new());
        assert!(reloaded.runs_direct("claude-app", &processes));

        // A different process or dead process is not considered managed.
        processes.end(proc1.pid);
        assert!(!reloaded.runs_direct("claude-app", &processes));
        let _ = std::fs::remove_dir_all(dir);
    }
}
