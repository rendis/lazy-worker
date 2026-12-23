//! The applications of this system: known ones, installed ones, and the running ones.

use super::{Code, ProcessId};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// How this system names an application, such as a bundle id. Only compare it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AppId(String);

impl AppId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A desktop app that a built-in client opens. `platform::known_app` has its id on this system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownApp {
    ClaudeDesktop,
    CodexDesktop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledApp {
    pub id: AppId,
    /// The names it gives itself, the best one first, as its files write them.
    pub names: Vec<String>,
    pub version: String,
    /// Where the scan found it. An app opens only from this path.
    pub path: PathBuf,
}

/// A start of a desktop app with an environment and arguments. They reach the app only when this
/// start is its first one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppLaunch {
    pub app: AppId,
    pub env: Vec<(String, String)>,
    pub args: Vec<String>,
}

/// An open application with a Dock icon, by the name people know it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningApp {
    pub id: AppId,
    pub name: String,
    pub pid: ProcessId,
}

pub trait Applications: Send + Sync {
    /// Whether this device has the app.
    fn installed(&self, app: &AppId) -> bool;
    /// Every application that a person opens. The same one can come twice, the copy that opens first.
    fn scan(&self) -> Result<Vec<InstalledApp>, Code>;
    /// The open applications that have a window or an icon of their own.
    fn running(&self) -> HashSet<AppId>;
    /// The open applications with their names and processes, by name. Empty where the system gives no list.
    fn running_apps(&self) -> Vec<RunningApp>;
    /// The process of the app, while one runs.
    fn pid(&self, app: &AppId) -> Option<ProcessId>;
    /// Opens the app at a path that `scan` found.
    fn open(&self, path: &Path) -> Result<(), Code>;
    fn launch(&self, launch: &AppLaunch) -> Result<(), Code>;
    /// The line that a person would type to start the app the same way.
    fn line(&self, launch: &AppLaunch) -> Result<String, Code>;
    /// Asks the app to quit, as its own Quit command does.
    fn quit(&self, app: &AppId, pid: ProcessId) -> Result<(), Code>;
    /// The icon of the app at `path` as a PNG of at most `max_px` on a side.
    fn icon_png(&self, path: &Path, max_px: u32) -> Result<Vec<u8>, Code>;
    /// Watches for launches of any application whose bundle id is in `bundles`, invoking `on_launch` off the main
    /// thread. Dropping the returned guard stops the watch.
    fn watch_launches(
        &self,
        bundles: Vec<AppId>,
        on_launch: std::sync::Arc<dyn Fn(AppId, ProcessId) + Send + Sync>,
    ) -> Result<Box<dyn Send + Sync>, Code>;
}
