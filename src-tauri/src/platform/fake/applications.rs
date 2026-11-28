use super::Calls;
use crate::platform::{self, AppId, AppLaunch, Code, InstalledApp, KnownApp, ProcessId};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Installed and running apps that the test sets. Records each open, launch, and quit.
#[derive(Default)]
pub struct Applications {
    pub installed: Vec<InstalledApp>,
    pub known: HashMap<String, AppId>,
    /// The running apps and their processes. A launch adds one, a quit removes it.
    pub running: Mutex<HashMap<AppId, ProcessId>>,
    pub opened: Calls<PathBuf>,
    pub launched: Calls<AppLaunch>,
    pub quit: Calls<(AppId, ProcessId)>,
}

fn known_key(app: KnownApp) -> &'static str {
    match app {
        KnownApp::ClaudeDesktop => "claude",
        KnownApp::CodexDesktop => "codex",
    }
}

impl platform::Applications for Applications {
    fn known(&self, app: KnownApp) -> Option<AppId> {
        self.known.get(known_key(app)).cloned()
    }

    fn scan(&self) -> Vec<InstalledApp> {
        self.installed.clone()
    }

    fn running(&self) -> HashSet<AppId> {
        self.running.lock().unwrap().keys().cloned().collect()
    }

    fn pid(&self, app: &AppId) -> Option<ProcessId> {
        self.running.lock().unwrap().get(app).copied()
    }

    fn open(&self, path: &Path) -> Result<(), Code> {
        self.opened.push(path.to_owned());
        Ok(())
    }

    fn launch(&self, launch: &AppLaunch) -> Result<(), Code> {
        self.launched.push(launch.clone());
        let mut running = self.running.lock().unwrap();
        let next = ProcessId(1000 + running.len() as u32);
        running.entry(launch.app.clone()).or_insert(next);
        Ok(())
    }

    fn quit(&self, app: &AppId, pid: ProcessId) -> Result<(), Code> {
        self.quit.push((app.clone(), pid));
        self.running.lock().unwrap().remove(app);
        Ok(())
    }

    fn icon_png(&self, _: &Path, _: u32) -> Result<Vec<u8>, Code> {
        Err(platform::UNSUPPORTED)
    }
}
