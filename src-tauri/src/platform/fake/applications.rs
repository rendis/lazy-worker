use super::Calls;
use crate::platform::{self, AppId, AppLaunch, Code, InstalledApp, KnownApp, ProcessId, RunningApp};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

type LaunchWatchCallback = (HashSet<AppId>, Arc<dyn Fn(AppId, ProcessId) + Send + Sync>);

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
    watchers: Mutex<Vec<LaunchWatchCallback>>,
}

impl Applications {
    /// Simulates an external launch of `app` with `pid`, notifying every registered watcher.
    pub fn simulate_launch(&self, app: &AppId, pid: ProcessId) {
        self.running.lock().unwrap().insert(app.clone(), pid);
        let callbacks: Vec<Arc<dyn Fn(AppId, ProcessId) + Send + Sync>> = self
            .watchers
            .lock()
            .unwrap()
            .iter()
            .filter(|(bundles, _)| bundles.contains(app))
            .map(|(_, cb)| cb.clone())
            .collect();
        for cb in callbacks {
            cb(app.clone(), pid);
        }
    }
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

    fn running_apps(&self) -> Vec<RunningApp> {
        let mut apps: Vec<RunningApp> = self
            .running
            .lock()
            .unwrap()
            .iter()
            .map(|(id, pid)| RunningApp { id: id.clone(), name: id.as_str().to_owned(), pid: *pid })
            .collect();
        apps.sort_by(|a, b| a.name.cmp(&b.name));
        apps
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

    fn watch_launches(
        &self,
        bundles: Vec<AppId>,
        on_launch: Arc<dyn Fn(AppId, ProcessId) + Send + Sync>,
    ) -> Result<Box<dyn Send + Sync>, Code> {
        self.watchers.lock().unwrap().push((bundles.into_iter().collect(), on_launch));
        Ok(Box::new(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Applications as _;

    #[test]
    fn a_launched_app_is_listed_as_open_with_its_process() {
        let apps = Applications::default();
        apps.launch(&AppLaunch { app: AppId::new("b.app"), env: vec![], args: vec![] }).unwrap();
        apps.launch(&AppLaunch { app: AppId::new("a.app"), env: vec![], args: vec![] }).unwrap();
        let open = apps.running_apps();
        assert_eq!(open.iter().map(|app| app.name.as_str()).collect::<Vec<_>>(), ["a.app", "b.app"]);
    }
}
