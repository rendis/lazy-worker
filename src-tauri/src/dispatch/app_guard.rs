//! Guards managed desktop AI apps (Claude App, Codex App):
//! - Watches for external launches via `platform::Applications::watch_launches` (`NSWorkspace` on macOS).
//! - When `enforce_app_launch` is on and the saved route is Pass-through (Device or Hub) and currently reachable,
//!   gracefully closes the external instance and reopens it through Lazy Worker, notifying the user with a deep link.
//! - Sequences desktop startup Quick start after `Providers::restore`, so a panel restart preserves already-managed
//!   running apps, and queues offline Pass-through Quick start apps to open when their device/Hub connects (only if
//!   the app is still closed).

use crate::{
    inbox,
    platform::{AppId, ProcessId, Processes},
    proxy::{self, BuiltIn, ProxyApp, Route},
    remote::service::Service,
    Controller,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};

/// Event emitted to the main window when a desktop app is reopened or started in the background so cards update immediately.
pub const INSTALLS_CHANGED_EVENT: &str = "proxy-installs-changed";

/// Short grace window after a claimed internal launch drops its permit, covering any in-flight OS launch notification.
const OWN_LAUNCH_GRACE: Duration = Duration::from_secs(2);
const GRACE_POLL: Duration = Duration::from_millis(150);
/// Minimum interval between `DevicePlan` readiness RPCs for a pending Quick start client.
const PENDING_DEVICE_BACKOFF: Duration = Duration::from_secs(30);

/// What `GuardCore` needs from the app and system. Replaced with a fake in unit tests.
pub(crate) trait GuardHost: Send + Sync {
    fn app_settings(&self, client_id: &str) -> Option<ProxyApp>;
    fn running_pid(&self, client_id: &str) -> Option<i32>;
    fn process_started(&self, pid: i32) -> Option<(u64, u64)>;
    fn is_managed(&self, client_id: &str, route: &Route) -> bool;
    /// Cheap non-RPC reachability check (optionally triggering an async online probe for `DevicePlan`), used before
    /// consuming the RPC backoff in `try_pending`.
    fn is_route_reachable(&self, route: &Route, probe: bool) -> bool;
    /// Returns the human-readable device/Hub name when the Pass-through route is currently reachable and ready.
    /// Returns `None` for non-Pass-through routes or when offline / not shared / Pass-through is off / Hub link is down.
    fn pass_through_ready(&self, route: &Route, probe: bool) -> Option<String>;
    fn launch_direct(&self, client_id: &str, permit: LaunchPermit) -> Result<(), &'static str>;
    fn launch_pass_through(&self, client_id: &str, route: &Route, permit: LaunchPermit) -> Result<(), &'static str>;
    fn quit_to_reopen(&self, client_id: &str, route: &Route) -> Result<(), &'static str>;
    fn notify_reopened(&self, client_id: &str, app_name: &str, place_name: &str);
    fn notify_reopen_failed(&self, client_id: &str, app_name: &str, code: &'static str);
    fn notify_installs_changed(&self);
}

/// RAII guard marking a desktop client as currently being launched by Lazy Worker.
/// Held through both `open` and the background PID-claim thread so slow Electron starts never trigger a false
/// external-launch reopen. Only applies a short post-drop grace when `arm_grace()` was called after a successful open.
pub(crate) struct LaunchPermit {
    core: Arc<GuardCore>,
    client_id: String,
    grace: Duration,
    grace_on_drop: Arc<AtomicBool>,
}

impl LaunchPermit {
    /// Marks this launch as handed off to the OS/claim thread so dropping the permit leaves a brief grace window.
    pub(crate) fn arm_grace(&mut self) {
        self.grace_on_drop.store(true, Ordering::Release);
    }

    /// Shared flag that downstream launch code flips to `true` only once `desktop.open` succeeds.
    pub(crate) fn grace_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.grace_on_drop)
    }
}

impl Drop for LaunchPermit {
    fn drop(&mut self) {
        if let Ok(mut active) = self.core.active_launches.lock() {
            if let Some(count) = active.get_mut(&self.client_id) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    active.remove(&self.client_id);
                }
            }
        }
        if self.grace_on_drop.load(Ordering::Acquire) && !self.grace.is_zero() {
            if let Ok(mut grace) = self.core.grace_until.lock() {
                grace.insert(self.client_id.clone(), Instant::now() + self.grace);
            }
        }
    }
}

/// Exact process identity `(pid, started)` tracked to avoid retrying the same process instance.
type HandledPid = (i32, (u64, u64));

pub(crate) struct GuardCore {
    active_launches: Mutex<HashMap<String, usize>>,
    grace_until: Mutex<HashMap<String, Instant>>,
    handled: Mutex<HashMap<String, HandledPid>>,
    /// Desktop apps with `quick_start` whose Pass-through target was offline at startup.
    pending_quick_start: Mutex<HashSet<String>>,
    /// Prevents overlapping `check_pending` worker threads from piling up or double-launching.
    pending_in_flight: AtomicBool,
    /// Last readiness probe time per pending `DevicePlan` client so we never hammer `getSharedProviders` every 2s.
    last_device_probe: Mutex<HashMap<String, Instant>>,
    grace: Duration,
    device_backoff: Duration,
}

struct InFlightReset(Arc<GuardCore>);
impl Drop for InFlightReset {
    fn drop(&mut self) {
        self.0.pending_in_flight.store(false, Ordering::Release);
    }
}

impl GuardCore {
    fn new(grace: Duration, device_backoff: Duration) -> Arc<Self> {
        Arc::new(Self {
            active_launches: Mutex::default(),
            grace_until: Mutex::default(),
            handled: Mutex::default(),
            pending_quick_start: Mutex::default(),
            pending_in_flight: AtomicBool::new(false),
            last_device_probe: Mutex::default(),
            grace,
            device_backoff,
        })
    }

    pub(crate) fn begin_launch(self: &Arc<Self>, client_id: &str) -> LaunchPermit {
        if let Ok(mut active) = self.active_launches.lock() {
            *active.entry(client_id.to_owned()).or_insert(0) += 1;
        }
        LaunchPermit {
            core: Arc::clone(self),
            client_id: client_id.to_owned(),
            grace: self.grace,
            grace_on_drop: Arc::new(AtomicBool::new(false)),
        }
    }

    fn is_actively_launching(&self, client_id: &str) -> bool {
        self.active_launches
            .lock()
            .is_ok_and(|active| active.get(client_id).copied().unwrap_or(0) > 0)
    }

    fn grace_deadline(&self, client_id: &str) -> Option<Instant> {
        self.grace_until.lock().ok().and_then(|grace| grace.get(client_id).copied())
    }

    fn mark_handled_if_new(&self, client_id: &str, identity: HandledPid) -> bool {
        let Ok(mut handled) = self.handled.lock() else { return false };
        if handled.get(client_id) == Some(&identity) {
            return false;
        }
        handled.insert(client_id.to_owned(), identity);
        true
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.pending_quick_start.lock().is_ok_and(|pending| !pending.is_empty())
    }

    /// Runs once right after `Providers::restore` completes at startup.
    pub(crate) fn run_startup(self: &Arc<Self>, host: &dyn GuardHost, start_quick: bool) {
        for built_in in [BuiltIn::ClaudeApp, BuiltIn::CodexApp] {
            let id = built_in.id();
            let Some(app) = host.app_settings(id) else { continue };
            if let Some(pid) = host.running_pid(id) {
                // Panel restart with our managed process still running: never disturb it.
                if host.is_managed(id, &app.route) {
                    continue;
                }
                // Running externally at startup (e.g. macOS login item or opened before Lazy Worker).
                if app.enforce_app_launch && is_pass_through(&app.route) {
                    self.enforce_running(host, &app, pid, true);
                }
                continue;
            }
            // App is closed at startup.
            if !start_quick || !app.quick_start {
                continue;
            }
            match &app.route {
                Route::Plan => {
                    let permit = self.begin_launch(id);
                    if host.launch_direct(id, permit).is_ok() {
                        host.notify_installs_changed();
                    }
                }
                Route::DevicePlan { .. } | Route::HubPassThrough { .. } => {
                    if host.pass_through_ready(&app.route, true).is_some() {
                        let permit = self.begin_launch(id);
                        if host.launch_pass_through(id, &app.route, permit).is_ok() {
                            host.notify_installs_changed();
                        }
                    } else if let Ok(mut pending) = self.pending_quick_start.lock() {
                        pending.insert(id.to_owned());
                    }
                }
                _ => {}
            }
        }
    }

    /// Handles a desktop app launch observed from the OS.
    pub(crate) fn handle_external_launch(self: &Arc<Self>, host: &dyn GuardHost, client_id: &str, pid: i32) {
        if self.is_actively_launching(client_id) {
            return;
        }
        let Some(app) = host.app_settings(client_id) else { return };
        if !app.enforce_app_launch || !is_pass_through(&app.route) {
            return;
        }
        // If a permit just dropped, wait out the brief grace window so an in-flight notification for our own launch
        // sees `is_managed == true` and returns without touching the app.
        if let Some(deadline) = self.grace_deadline(client_id) {
            while Instant::now() < deadline {
                if self.is_actively_launching(client_id) || host.is_managed(client_id, &app.route) {
                    return;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                std::thread::sleep(remaining.min(GRACE_POLL));
            }
        }
        // Re-read settings after waiting in case the user changed them.
        let Some(app) = host.app_settings(client_id) else { return };
        if !app.enforce_app_launch || !is_pass_through(&app.route) || self.is_actively_launching(client_id) {
            return;
        }
        if host.is_managed(client_id, &app.route) {
            return;
        }
        // Confirm the app is still running; if the user already quit it during the grace wait, never relaunch it.
        let Some(current_pid) = host.running_pid(client_id) else {
            return;
        };
        let _ = pid;
        self.enforce_running(host, &app, current_pid, false);
    }

    fn enforce_running(self: &Arc<Self>, host: &dyn GuardHost, app: &ProxyApp, pid: i32, probe: bool) {
        let id = app.id.as_str();
        // Only quit and reopen if the Pass-through target is currently reachable & ready.
        let Some(place_name) = host.pass_through_ready(&app.route, probe) else {
            return;
        };
        // Re-check that the app is still alive after the readiness RPC (never relaunch an app the user already quit).
        let Some(live_pid) = host.running_pid(id) else {
            return;
        };
        let _ = pid;
        let Some(started) = host.process_started(live_pid) else {
            return;
        };
        if !self.mark_handled_if_new(id, (live_pid, started)) {
            return;
        }
        let permit = self.begin_launch(id);
        if host.quit_to_reopen(id, &app.route).is_err() {
            return;
        }
        match host.launch_pass_through(id, &app.route, permit) {
            Ok(()) => {
                host.notify_reopened(id, &app.name, &place_name);
                host.notify_installs_changed();
            }
            Err(code) => {
                host.notify_reopen_failed(id, &app.name, code);
                host.notify_installs_changed();
            }
        }
    }

    /// Attempts pending Quick start desktop apps once their paired device or Hub comes online.
    /// If the user already opened the app externally while offline, leaves it untouched and clears the pending mark.
    pub(crate) fn try_pending(self: &Arc<Self>, host: &dyn GuardHost) {
        let candidates: Vec<String> = self
            .pending_quick_start
            .lock()
            .map(|pending| pending.iter().cloned().collect())
            .unwrap_or_default();
        if candidates.is_empty() {
            return;
        }
        for id in candidates {
            let Some(app) = host.app_settings(&id) else {
                self.clear_pending(&id);
                continue;
            };
            if !app.quick_start || !is_pass_through(&app.route) {
                self.clear_pending(&id);
                continue;
            }
            // If the app is already open (e.g. opened externally while offline), do NOT disturb it.
            if host.running_pid(&id).is_some() {
                self.clear_pending(&id);
                continue;
            }
            // First trigger/check reachability cheaply so offline devices do not consume the 30s RPC backoff.
            if !host.is_route_reachable(&app.route, true) {
                continue;
            }
            // Throttle paired-device RPC checks once online so a device with Pass-through off is not hammered every 2s.
            if matches!(app.route, Route::DevicePlan { .. }) && !self.device_probe_due(&id) {
                continue;
            }
            if host.pass_through_ready(&app.route, false).is_some() {
                self.clear_pending(&id);
                let permit = self.begin_launch(&id);
                if host.launch_pass_through(&id, &app.route, permit).is_ok() {
                    host.notify_installs_changed();
                }
            }
        }
    }

    fn device_probe_due(&self, id: &str) -> bool {
        if self.device_backoff.is_zero() {
            return true;
        }
        let Ok(mut last) = self.last_device_probe.lock() else { return false };
        let now = Instant::now();
        if last.get(id).is_some_and(|at| now.saturating_duration_since(*at) < self.device_backoff) {
            return false;
        }
        last.insert(id.to_owned(), now);
        true
    }

    fn clear_pending(&self, id: &str) {
        if let Ok(mut pending) = self.pending_quick_start.lock() {
            pending.remove(id);
        }
        if let Ok(mut last) = self.last_device_probe.lock() {
            last.remove(id);
        }
    }
}

fn is_pass_through(route: &Route) -> bool {
    matches!(route, Route::DevicePlan { .. } | Route::HubPassThrough { .. })
}

fn client_id_for_bundle(bundle: &str) -> Option<&'static str> {
    [BuiltIn::ClaudeApp, BuiltIn::CodexApp]
        .into_iter()
        .find(|built_in| built_in.bundle() == Some(bundle))
        .map(BuiltIn::id)
}

/// Live Tauri-backed host for `GuardCore`.
struct LiveHost {
    app: AppHandle,
    processes: Arc<dyn Processes>,
}

impl LiveHost {
    fn new(app: AppHandle) -> Self {
        let processes = app.state::<crate::platform::System>().processes.clone();
        Self { app, processes }
    }
}

impl GuardHost for LiveHost {
    fn app_settings(&self, client_id: &str) -> Option<ProxyApp> {
        let controller = self.app.try_state::<Controller>()?;
        let tools = controller.lock().ok()?;
        tools.activity.preferences().proxy.apps.into_iter().find(|entry| entry.id == client_id)
    }

    fn running_pid(&self, client_id: &str) -> Option<i32> {
        let bundle = proxy::desktop_bundle(client_id)?;
        proxy::running_app_pid(bundle)
    }

    fn process_started(&self, pid: i32) -> Option<(u64, u64)> {
        crate::providers::launches::started(&*self.processes, pid)
    }

    fn is_managed(&self, client_id: &str, route: &Route) -> bool {
        let Some(controller) = self.app.try_state::<Controller>() else { return false };
        let Ok(tools) = controller.lock() else { return false };
        tools.providers.managed(client_id, route)
    }

    fn is_route_reachable(&self, route: &Route, probe: bool) -> bool {
        let Some(service) = self.app.try_state::<Service>() else { return false };
        match route {
            Route::DevicePlan { device } => {
                if service.device(device).is_none() {
                    return false;
                }
                if probe {
                    service.probe_device(device);
                }
                service.device_reachable(device)
            }
            Route::HubPassThrough { hub, via } => {
                use crate::remote::stream::Service as Shared;
                let shared_service = via
                    .as_deref()
                    .map_or(Shared::PassThrough, |via| Shared::bridged(via, Shared::PassThrough));
                service.hub_share(hub).is_some() && service.hub_ready(hub, &shared_service)
            }
            _ => false,
        }
    }

    fn pass_through_ready(&self, route: &Route, probe: bool) -> Option<String> {
        let service = self.app.try_state::<Service>()?;
        match route {
            Route::DevicePlan { device } => {
                let info = service.device(device)?;
                if probe {
                    service.probe_device(device);
                }
                if !service.device_reachable(device) {
                    return None;
                }
                let answer = service.forward(device, &serde_json::json!({ "command": "getSharedProviders" })).ok()?;
                let shared: super::providers::SharedProviders = serde_json::from_value(answer).ok()?;
                if shared.use_pass_through.unwrap_or(shared.control) && shared.pass_through {
                    Some(info.name)
                } else {
                    None
                }
            }
            Route::HubPassThrough { hub, via } => {
                use crate::remote::stream::Service as Shared;
                let shared = service.hub_share(hub)?;
                let shared_service = via
                    .as_deref()
                    .map_or(Shared::PassThrough, |via| Shared::bridged(via, Shared::PassThrough));
                if !service.hub_ready(hub, &shared_service) {
                    return None;
                }
                match via {
                    Some(via) => shared
                        .bridged_from(via)
                        .filter(|bridged| bridged.pass_through)
                        .map(|bridged| bridged.name.clone()),
                    None if shared.pass_through && shared.pass_through_on => {
                        let name = service
                            .hub_shares()
                            .into_iter()
                            .find(|(id, _, _)| id == hub)
                            .map(|(_, name, _)| name)
                            .unwrap_or_else(|| hub.clone());
                        Some(name)
                    }
                    None => None,
                }
            }
            _ => None,
        }
    }

    fn launch_direct(&self, client_id: &str, mut permit: LaunchPermit) -> Result<(), &'static str> {
        let (settings, providers) = {
            let controller = self.app.try_state::<Controller>().ok_or("workerUnavailable")?;
            let tools = controller.lock().map_err(|_| "workerUnavailable")?;
            (tools.activity.preferences().proxy, tools.providers.clone())
        };
        proxy::launch(&settings, client_id)?;
        permit.arm_grace();
        providers.watch_direct_launch(client_id.to_owned(), Arc::new(proxy::SystemDesktop), Some(Box::new(permit)));
        Ok(())
    }

    fn launch_pass_through(&self, client_id: &str, route: &Route, permit: LaunchPermit) -> Result<(), &'static str> {
        let controller = self.app.try_state::<Controller>().ok_or("workerUnavailable")?.inner().clone();
        let settings = controller.lock().map_err(|_| "workerUnavailable")?.activity.preferences().proxy;
        let through = match route {
            Route::DevicePlan { device } => super::launch::Through::Device(device.clone()),
            Route::HubPassThrough { hub, via } => super::launch::Through::Hub(hub.clone(), via.clone()),
            _ => return Err("proxyLaunchFailed"),
        };
        tauri::async_runtime::block_on(super::launch::pass_through_route(
            &self.app,
            &controller,
            &settings,
            client_id,
            through,
            super::launch::Mode::Open,
            Some(permit),
        ))
        .map(|_| ())
    }

    fn quit_to_reopen(&self, client_id: &str, route: &Route) -> Result<(), &'static str> {
        let providers = {
            let controller = self.app.try_state::<Controller>().ok_or("workerUnavailable")?;
            let tools = controller.lock().map_err(|_| "workerUnavailable")?;
            tools.providers.clone()
        };
        providers.quit_to_reopen(client_id, route, &proxy::SystemDesktop)
    }

    fn notify_reopened(&self, client_id: &str, app_name: &str, place_name: &str) {
        inbox::record(
            &self.app,
            inbox::NewEntry {
                kind: inbox::Kind::Info,
                key: "proxyAppReopened".into(),
                params: [
                    ("name".to_owned(), app_name.to_owned()),
                    ("device".to_owned(), place_name.to_owned()),
                    ("detail".to_owned(), "proxyAppReopenedDetail".to_owned()),
                ]
                .into(),
                route: Some(format!("proxy:enforce:{client_id}")),
                live: false,
            },
            inbox::Alert::Yes,
            inbox::Repeat::Allow,
        );
    }

    fn notify_reopen_failed(&self, client_id: &str, app_name: &str, code: &'static str) {
        inbox::record(
            &self.app,
            inbox::NewEntry {
                kind: inbox::Kind::Error,
                key: "proxyAppReopenFailed".into(),
                params: [
                    ("name".to_owned(), app_name.to_owned()),
                    ("detail".to_owned(), code.to_owned()),
                ]
                .into(),
                route: Some(format!("proxy:enforce:{client_id}")),
                live: false,
            },
            inbox::Alert::Yes,
            inbox::Repeat::Allow,
        );
    }

    fn notify_installs_changed(&self) {
        let _ = self.app.emit_to("main", INSTALLS_CHANGED_EVENT, ());
    }
}

/// Managed app state coordinating desktop AI app launch enforcement and deferred Quick start.
#[derive(Clone)]
pub struct AppGuard {
    core: Arc<GuardCore>,
    app: AppHandle,
    _watch: Arc<Mutex<Option<Box<dyn Send + Sync>>>>,
}

impl AppGuard {
    pub fn start(app: &AppHandle) -> Self {
        let core = GuardCore::new(OWN_LAUNCH_GRACE, PENDING_DEVICE_BACKOFF);
        let guard = Self {
            core: Arc::clone(&core),
            app: app.clone(),
            _watch: Arc::new(Mutex::new(None)),
        };
        let bundles: Vec<AppId> = [BuiltIn::ClaudeApp, BuiltIn::CodexApp]
            .into_iter()
            .filter_map(BuiltIn::bundle)
            .map(AppId::new)
            .collect();
        let watch_core = Arc::clone(&core);
        let watch_app = app.clone();
        let applications = app.state::<crate::platform::System>().applications.clone();
        if let Ok(handle) = applications.watch_launches(
            bundles,
            Arc::new(move |bundle: AppId, pid: ProcessId| {
                let Some(client_id) = client_id_for_bundle(bundle.as_str()) else { return };
                let host = LiveHost::new(watch_app.clone());
                watch_core.handle_external_launch(&host, client_id, pid.0 as i32);
            }),
        ) {
            if let Ok(mut slot) = guard._watch.lock() {
                *slot = Some(handle);
            }
        }
        guard
    }

    pub(crate) fn begin_launch(&self, client_id: &str) -> LaunchPermit {
        self.core.begin_launch(client_id)
    }

    /// Runs desktop startup logic after `Providers::restore` finishes.
    pub fn run_startup(&self, start_quick: bool) {
        let host = LiveHost::new(self.app.clone());
        self.core.run_startup(&host, start_quick);
    }

    /// Called when paired devices or Hub shares update; runs at most one check at a time off the caller's thread.
    pub fn check_pending(&self) {
        if !self.core.has_pending() {
            return;
        }
        if self
            .core
            .pending_in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let core = Arc::clone(&self.core);
        let app = self.app.clone();
        let spawned = std::thread::Builder::new()
            .name("proxy-quick-pending".into())
            .spawn(move || {
                let _reset = InFlightReset(Arc::clone(&core));
                let host = LiveHost::new(app);
                core.try_pending(&host);
            });
        if spawned.is_err() {
            self.core.pending_in_flight.store(false, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct FakeHost {
        apps: Mutex<HashMap<String, ProxyApp>>,
        running: Mutex<HashMap<String, i32>>,
        started: Mutex<HashMap<i32, (u64, u64)>>,
        managed: Mutex<HashSet<String>>,
        ready: Mutex<Option<String>>,
        ready_checks: AtomicUsize,
        fail_quit: AtomicBool,
        fail_launch: AtomicBool,
        quit_calls: Mutex<Vec<String>>,
        pass_through_calls: Mutex<Vec<String>>,
        direct_calls: Mutex<Vec<String>>,
        notifications: Mutex<Vec<(String, String, String)>>,
        failures: Mutex<Vec<(String, String, &'static str)>>,
    }

    impl FakeHost {
        fn new(app: ProxyApp) -> Self {
            let mut apps = HashMap::new();
            apps.insert(app.id.clone(), app);
            Self {
                apps: Mutex::new(apps),
                running: Mutex::default(),
                started: Mutex::default(),
                managed: Mutex::default(),
                ready: Mutex::new(Some("Work Mac".into())),
                ready_checks: AtomicUsize::new(0),
                fail_quit: AtomicBool::new(false),
                fail_launch: AtomicBool::new(false),
                quit_calls: Mutex::default(),
                pass_through_calls: Mutex::default(),
                direct_calls: Mutex::default(),
                notifications: Mutex::default(),
                failures: Mutex::default(),
            }
        }

        fn set_running(&self, id: &str, pid: i32, started: (u64, u64), managed: bool) {
            self.running.lock().unwrap().insert(id.into(), pid);
            self.started.lock().unwrap().insert(pid, started);
            if managed {
                self.managed.lock().unwrap().insert(id.into());
            } else {
                self.managed.lock().unwrap().remove(id);
            }
        }
    }

    impl GuardHost for FakeHost {
        fn app_settings(&self, client_id: &str) -> Option<ProxyApp> {
            self.apps.lock().unwrap().get(client_id).cloned()
        }
        fn running_pid(&self, client_id: &str) -> Option<i32> {
            self.running.lock().unwrap().get(client_id).copied()
        }
        fn process_started(&self, pid: i32) -> Option<(u64, u64)> {
            self.started.lock().unwrap().get(&pid).copied()
        }
        fn is_managed(&self, client_id: &str, _route: &Route) -> bool {
            self.managed.lock().unwrap().contains(client_id)
        }
        fn is_route_reachable(&self, route: &Route, _probe: bool) -> bool {
            is_pass_through(route)
        }
        fn pass_through_ready(&self, route: &Route, _probe: bool) -> Option<String> {
            self.ready_checks.fetch_add(1, Ordering::Relaxed);
            is_pass_through(route).then(|| self.ready.lock().unwrap().clone()).flatten()
        }
        fn launch_direct(&self, client_id: &str, mut permit: LaunchPermit) -> Result<(), &'static str> {
            self.direct_calls.lock().unwrap().push(client_id.into());
            permit.arm_grace();
            self.set_running(client_id, 9001, (10, 1), true);
            Ok(())
        }
        fn launch_pass_through(&self, client_id: &str, _route: &Route, mut permit: LaunchPermit) -> Result<(), &'static str> {
            self.pass_through_calls.lock().unwrap().push(client_id.into());
            if self.fail_launch.load(Ordering::Relaxed) {
                return Err("passThroughOffOn");
            }
            permit.arm_grace();
            self.set_running(client_id, 9002, (20, 1), true);
            Ok(())
        }
        fn quit_to_reopen(&self, client_id: &str, _route: &Route) -> Result<(), &'static str> {
            self.quit_calls.lock().unwrap().push(client_id.into());
            if self.fail_quit.load(Ordering::Relaxed) {
                return Err("reopenQuitTimeout");
            }
            self.running.lock().unwrap().remove(client_id);
            Ok(())
        }
        fn notify_reopened(&self, client_id: &str, app_name: &str, place_name: &str) {
            self.notifications
                .lock()
                .unwrap()
                .push((client_id.into(), app_name.into(), place_name.into()));
        }
        fn notify_reopen_failed(&self, client_id: &str, app_name: &str, code: &'static str) {
            self.failures
                .lock()
                .unwrap()
                .push((client_id.into(), app_name.into(), code));
        }
        fn notify_installs_changed(&self) {}
    }

    fn claude_app(route: Route, quick_start: bool, enforce: bool) -> ProxyApp {
        ProxyApp {
            id: "claude-app".into(),
            name: "Claude App".into(),
            icon: "sparkles".into(),
            command: None,
            quick_start,
            enforce_app_launch: enforce,
            route,
            models: Default::default(),
        }
    }

    fn device_route() -> Route {
        Route::DevicePlan { device: "0123456789abcdef0123456789abcdef".into() }
    }

    #[test]
    fn external_launch_on_pass_through_with_enforce_quits_reopens_and_notifies() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        host.set_running("claude-app", 4000, (100, 1), false);

        guard.handle_external_launch(&host, "claude-app", 4000);

        assert_eq!(*host.quit_calls.lock().unwrap(), vec!["claude-app"]);
        assert_eq!(*host.pass_through_calls.lock().unwrap(), vec!["claude-app"]);
        assert_eq!(
            *host.notifications.lock().unwrap(),
            vec![("claude-app".into(), "Claude App".into(), "Work Mac".into())]
        );
    }

    #[test]
    fn external_launch_on_direct_route_never_forces_reopen() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO);
        let host = FakeHost::new(claude_app(Route::Plan, false, true));
        host.set_running("claude-app", 4001, (100, 2), false);

        guard.handle_external_launch(&host, "claude-app", 4001);

        assert!(host.quit_calls.lock().unwrap().is_empty());
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
        assert!(host.notifications.lock().unwrap().is_empty());
    }

    #[test]
    fn external_launch_while_target_offline_does_not_quit_the_app() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        *host.ready.lock().unwrap() = None;
        host.set_running("claude-app", 4002, (100, 3), false);

        guard.handle_external_launch(&host, "claude-app", 4002);

        assert!(host.quit_calls.lock().unwrap().is_empty());
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
        assert_eq!(host.running_pid("claude-app"), Some(4002));
    }

    #[test]
    fn panel_restart_preserves_already_managed_running_app() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO);
        let host = FakeHost::new(claude_app(device_route(), true, true));
        host.set_running("claude-app", 5000, (200, 1), true);

        guard.run_startup(&host, true);

        assert!(host.quit_calls.lock().unwrap().is_empty());
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
        assert!(!guard.has_pending());
    }

    #[test]
    fn failed_quit_never_loops_on_the_same_pid() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        host.fail_quit.store(true, Ordering::Relaxed);
        host.set_running("claude-app", 6000, (300, 1), false);

        guard.handle_external_launch(&host, "claude-app", 6000);
        guard.handle_external_launch(&host, "claude-app", 6000);

        assert_eq!(host.quit_calls.lock().unwrap().len(), 1);
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn failed_reopen_after_quit_notifies_the_user() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        host.fail_launch.store(true, Ordering::Relaxed);
        host.set_running("claude-app", 6100, (301, 1), false);

        guard.handle_external_launch(&host, "claude-app", 6100);

        assert_eq!(host.quit_calls.lock().unwrap().len(), 1);
        assert!(host.notifications.lock().unwrap().is_empty());
        assert_eq!(
            *host.failures.lock().unwrap(),
            vec![("claude-app".into(), "Claude App".into(), "passThroughOffOn")]
        );
    }

    #[test]
    fn offline_quick_start_opens_when_device_connects_only_if_still_closed() {
        // Case 1: stays closed while offline -> opens when target comes online.
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO);
        let host = FakeHost::new(claude_app(device_route(), true, true));
        *host.ready.lock().unwrap() = None;

        guard.run_startup(&host, true);
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
        assert!(guard.has_pending());

        *host.ready.lock().unwrap() = Some("Work Mac".into());
        guard.try_pending(&host);
        assert_eq!(*host.pass_through_calls.lock().unwrap(), vec!["claude-app"]);
        assert!(!guard.has_pending());

        // Case 2: user opened it externally while offline -> when target connects, leave it alone.
        let guard2 = GuardCore::new(Duration::ZERO, Duration::ZERO);
        let host2 = FakeHost::new(claude_app(device_route(), true, true));
        *host2.ready.lock().unwrap() = None;

        guard2.run_startup(&host2, true);
        assert!(guard2.has_pending());

        host2.set_running("claude-app", 7000, (400, 1), false);
        *host2.ready.lock().unwrap() = Some("Work Mac".into());
        guard2.try_pending(&host2);
        assert!(host2.quit_calls.lock().unwrap().is_empty());
        assert!(host2.pass_through_calls.lock().unwrap().is_empty());
        assert!(!guard2.has_pending());
    }

    #[test]
    fn pending_device_probes_are_throttled_by_backoff() {
        let guard = GuardCore::new(Duration::ZERO, Duration::from_secs(60));
        let host = FakeHost::new(claude_app(device_route(), true, true));
        *host.ready.lock().unwrap() = None;

        guard.run_startup(&host, true);
        assert_eq!(host.ready_checks.load(Ordering::Relaxed), 1);

        guard.try_pending(&host);
        guard.try_pending(&host);
        guard.try_pending(&host);
        // Only the first `try_pending` probes; subsequent ticks within the backoff skip the RPC.
        assert_eq!(host.ready_checks.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn own_launch_permit_suppresses_external_launch_reaction() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        let _permit = guard.begin_launch("claude-app");
        host.set_running("claude-app", 8000, (500, 1), false);

        guard.handle_external_launch(&host, "claude-app", 8000);

        assert!(host.quit_calls.lock().unwrap().is_empty());
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn closed_app_during_external_launch_is_never_relaunched() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        // App was launched externally as pid 8100, then already quit before handle_external_launch checked `running_pid`.
        guard.handle_external_launch(&host, "claude-app", 8100);

        assert!(host.quit_calls.lock().unwrap().is_empty());
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
        assert!(host.notifications.lock().unwrap().is_empty());
    }
}
