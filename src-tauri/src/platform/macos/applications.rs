//! The macOS adapter of `Applications`. Only the list of open applications is done; the rest answers as the
//! unsupported adapter.

use crate::platform::{unsupported, AppId, AppLaunch, Applications, Code, InstalledApp, KnownApp, ProcessId, RunningApp};
use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};
use std::{
    collections::HashSet,
    path::Path,
    sync::Arc,
};

pub fn adapter() -> Arc<dyn Applications> {
    Arc::new(Workspace { rest: unsupported::applications() })
}

struct Workspace {
    rest: Arc<dyn Applications>,
}

impl Applications for Workspace {
    fn known(&self, app: KnownApp) -> Option<AppId> {
        self.rest.known(app)
    }
    fn scan(&self) -> Vec<InstalledApp> {
        self.rest.scan()
    }
    fn running(&self) -> HashSet<AppId> {
        self.rest.running()
    }
    fn running_apps(&self) -> Vec<RunningApp> {
        let own = std::process::id();
        let mut apps: Vec<RunningApp> = NSWorkspace::sharedWorkspace()
            .runningApplications()
            .iter()
            .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
            .filter_map(|app| {
                let pid = u32::try_from(app.processIdentifier()).ok().filter(|pid| *pid > 0 && *pid != own)?;
                let id = app.bundleIdentifier()?.to_string();
                let name = app.localizedName().map(|name| name.to_string()).filter(|name| !name.trim().is_empty()).unwrap_or_else(|| id.clone());
                Some(RunningApp { id: AppId::new(id), name, pid: ProcessId(pid) })
            })
            .collect();
        apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.pid.0.cmp(&b.pid.0)));
        apps
    }
    fn pid(&self, app: &AppId) -> Option<ProcessId> {
        self.rest.pid(app)
    }
    fn open(&self, path: &Path) -> Result<(), Code> {
        self.rest.open(path)
    }
    fn launch(&self, launch: &AppLaunch) -> Result<(), Code> {
        self.rest.launch(launch)
    }
    fn quit(&self, app: &AppId, pid: ProcessId) -> Result<(), Code> {
        self.rest.quit(app, pid)
    }
    fn icon_png(&self, path: &Path, max_px: u32) -> Result<Vec<u8>, Code> {
        self.rest.icon_png(path, max_px)
    }
}
