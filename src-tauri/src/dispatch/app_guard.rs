//! Guards managed desktop AI apps (Claude App, Codex App):
//! - Watches for external launches via `platform::Applications::watch_launches` (`NSWorkspace` on macOS).
//! - When `enforce_app_launch` is on and the saved route is Pass-through (Device or Hub), gracefully closes the
//!   external instance and reopens it through Lazy Worker, notifying the user with a deep link. A route that is not
//!   ready yet, as at login, has `ENFORCE_WINDOW` to become so; after it the app is never closed, and the bell says so.
//! - Sequences desktop startup Quick start after `Providers::restore`, so a panel restart preserves already-managed
//!   running apps, and queues offline Pass-through Quick start apps to open when their device/Hub connects (only if
//!   the app is still closed).

use super::launch::Through;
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

/// How long an app that was found outside its route waits for that route. Later the person is at work in it.
const ENFORCE_WINDOW: Duration = Duration::from_secs(60);
/// Why an app stays outside: its route was not ready within `ENFORCE_WINDOW`.
const ROUTE_NOT_READY: &str = "proxyAppOutsideDetail";

/// What `GuardCore` needs from the app and system. Replaced with a fake in unit tests.
pub(crate) trait GuardHost: Send + Sync {
    fn app_settings(&self, client_id: &str) -> Option<ProxyApp>;
    fn running_pid(&self, client_id: &str) -> Option<i32>;
    fn process_started(&self, pid: i32) -> Option<(u64, u64)>;
    fn is_managed(&self, client_id: &str, route: &Route) -> bool;
    /// Whether the device of a `DevicePlan` answers, as far as is known now. It also starts the next check, off this
    /// thread. `pass_through_ready` alone answers for a Hub, at no cost.
    fn is_route_reachable(&self, route: &Route) -> bool;
    /// The name of the device or Hub when the Pass-through route is ready; `None` when it is not shared or off, or
    /// when the Hub link is down. It asks a paired device over SSH.
    fn pass_through_ready(&self, route: &Route) -> Option<String>;
    fn launch_direct(&self, client_id: &str, permit: LaunchPermit) -> Result<(), &'static str>;
    fn launch_pass_through(&self, client_id: &str, route: &Route, permit: LaunchPermit) -> Result<(), &'static str>;
    fn quit_to_reopen(&self, client_id: &str, route: &Route) -> Result<(), &'static str>;
    fn notify_reopened(&self, client_id: &str, app_name: &str, place_name: &str);
    fn notify_reopen_failed(&self, client_id: &str, app_name: &str, code: &'static str);
    /// The app still runs outside its route, and `code` says why.
    fn notify_left_outside(&self, client_id: &str, app_name: &str, code: &'static str);
    /// What the last failure of the app said is no longer so.
    fn notify_over(&self, client_id: &str);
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

/// The desktop app process that was last found running outside its forced route.
#[derive(Clone)]
struct Outside {
    /// Its pid and its start, so a pid that another process took is another process.
    process: (i32, (u64, u64)),
    route: Route,
    /// Until when its route may become ready. `None` once settled: nothing more is done to this process.
    until: Option<Instant>,
}

pub(crate) struct GuardCore {
    active_launches: Mutex<HashMap<String, usize>>,
    grace_until: Mutex<HashMap<String, Instant>>,
    outside: Mutex<HashMap<String, Outside>>,
    /// The failures that the bell tells: the app that stays outside its route, or `None` for one that closed and did not
    /// open again.
    told: Mutex<HashMap<String, Option<Outside>>>,
    /// Desktop apps with `quick_start` whose Pass-through target was offline at startup.
    pending_quick_start: Mutex<HashSet<String>>,
    /// Prevents overlapping `check_pending` worker threads from piling up or double-launching.
    pending_in_flight: AtomicBool,
    /// Last readiness probe time per waiting `DevicePlan` client so we never hammer `getSharedProviders` every 2s.
    last_device_probe: Mutex<HashMap<String, Instant>>,
    grace: Duration,
    device_backoff: Duration,
    window: Duration,
}

struct InFlightReset(Arc<GuardCore>);
impl Drop for InFlightReset {
    fn drop(&mut self) {
        self.0.pending_in_flight.store(false, Ordering::Release);
    }
}

impl GuardCore {
    fn new(grace: Duration, device_backoff: Duration, window: Duration) -> Arc<Self> {
        Arc::new(Self {
            active_launches: Mutex::default(),
            grace_until: Mutex::default(),
            outside: Mutex::default(),
            told: Mutex::default(),
            pending_quick_start: Mutex::default(),
            pending_in_flight: AtomicBool::new(false),
            last_device_probe: Mutex::default(),
            grace,
            device_backoff,
            window,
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

    pub(crate) fn has_pending(&self) -> bool {
        self.pending_quick_start.lock().is_ok_and(|pending| !pending.is_empty())
            || self.outside.lock().is_ok_and(|outside| outside.values().any(|found| found.until.is_some()))
    }

    fn has_told(&self) -> bool {
        self.told.lock().is_ok_and(|told| !told.is_empty())
    }

    fn tell(&self, id: &str, failure: Option<Outside>) {
        if let Ok(mut told) = self.told.lock() {
            told.insert(id.to_owned(), failure);
        }
    }

    /// Takes back each failure that is over: the app that stayed outside quit, came back or is forced no more, and the one
    /// that closed runs again.
    fn end_told(&self, host: &dyn GuardHost) {
        let told: Vec<(String, Option<Outside>)> = self.told.lock().map(|told| told.iter().map(|(id, failure)| (id.clone(), failure.clone())).collect()).unwrap_or_default();
        for (id, failure) in told {
            let over = match &failure {
                Some(found) => self.still_outside(host, &id, found).is_none(),
                None => host.running_pid(&id).is_some() || !host.app_settings(&id).is_some_and(|app| is_forced(&app)),
            };
            // A newer failure of the same app stays.
            let process = |failure: &Option<Outside>| failure.as_ref().map(|found| found.process);
            if over && self.told.lock().is_ok_and(|mut now| {
                let same = now.get(&id).is_some_and(|now| process(now) == process(&failure));
                if same {
                    now.remove(&id);
                }
                same
            }) {
                host.notify_over(&id);
            }
        }
    }

    /// Runs once right after `Providers::restore` completes at startup.
    pub(crate) fn run_startup(self: &Arc<Self>, host: &dyn GuardHost, start_quick: bool) {
        for built_in in [BuiltIn::ClaudeApp, BuiltIn::CodexApp] {
            let id = built_in.id();
            let Some(app) = host.app_settings(id) else { continue };
            if host.running_pid(id).is_some() {
                // Panel restart with our managed process still running: never disturb it.
                if host.is_managed(id, &app.route) {
                    continue;
                }
                // Running externally at startup (e.g. macOS login item or opened before Lazy Worker).
                self.found_outside(host, id);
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
                    if let Ok(mut pending) = self.pending_quick_start.lock() {
                        pending.insert(id.to_owned());
                    }
                }
                _ => {}
            }
        }
        self.try_quick_start(host);
    }

    /// Handles a desktop app launch observed from the OS.
    pub(crate) fn handle_external_launch(self: &Arc<Self>, host: &dyn GuardHost, client_id: &str) {
        if self.is_actively_launching(client_id) {
            return;
        }
        let Some(app) = host.app_settings(client_id) else { return };
        if !is_forced(&app) {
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
        if !self.is_actively_launching(client_id) {
            self.found_outside(host, client_id);
        }
    }

    /// A desktop app runs and Lazy Worker did not open it. Its route may take a moment to connect, as at login, so the
    /// app waits for it up to `window`. A process that was found before keeps what it had.
    fn found_outside(self: &Arc<Self>, host: &dyn GuardHost, id: &str) {
        let Some(app) = host.app_settings(id).filter(is_forced) else { return };
        if host.is_managed(id, &app.route) {
            return;
        }
        let Some(process) = running_process(host, id) else { return };
        {
            let Ok(mut outside) = self.outside.lock() else { return };
            if outside.get(id).is_some_and(|found| found.process == process) {
                return;
            }
            outside.insert(id.to_owned(), Outside { process, route: app.route, until: Some(Instant::now() + self.window) });
        }
        if let Ok(mut last) = self.last_device_probe.lock() {
            last.remove(id);
        }
        self.enforce(host, id);
    }

    /// The settings of `id` while the app that `found` names still runs outside the route it is forced to.
    fn still_outside(&self, host: &dyn GuardHost, id: &str, found: &Outside) -> Option<ProxyApp> {
        host.app_settings(id).filter(|app| {
            is_forced(app) && app.route == found.route && running_process(host, id) == Some(found.process) && !host.is_managed(id, &app.route)
        })
    }

    /// Ends the wait of one process. `false` when it had ended: only one caller acts on a process.
    fn settle(&self, id: &str, found: &Outside) -> bool {
        self.outside.lock().is_ok_and(|mut outside| {
            outside.get_mut(id).is_some_and(|now| now.process == found.process && now.until.take().is_some())
        })
    }

    /// Closes the app that waits outside its route and opens it again through it, once that route is ready.
    fn enforce(self: &Arc<Self>, host: &dyn GuardHost, id: &str) {
        let Some(found) = self.outside.lock().ok().and_then(|outside| outside.get(id).cloned()) else { return };
        let Some(until) = found.until else { return };
        // Lazy Worker opens it now, by a click: what that leaves is seen at the next look.
        if self.is_actively_launching(id) {
            return;
        }
        let Some(app) = self.still_outside(host, id, &found) else {
            self.settle(id, &found);
            return;
        };
        if Instant::now() >= until {
            if self.settle(id, &found) {
                host.notify_left_outside(id, &app.name, ROUTE_NOT_READY);
                self.tell(id, Some(found));
                host.notify_installs_changed();
            }
            return;
        }
        let Some(place_name) = self.ready_place(host, id, &found.route) else { return };
        // That answer can take seconds: the person may have turned this off, chosen another route, or quit the app.
        if self.is_actively_launching(id) || Instant::now() >= until {
            return;
        }
        let app = self.still_outside(host, id, &found);
        if !self.settle(id, &found) {
            return;
        }
        let Some(app) = app else { return };
        let permit = self.begin_launch(id);
        if let Err(code) = host.quit_to_reopen(id, &app.route) {
            if running_process(host, id) == Some(found.process) && !host.is_managed(id, &app.route) {
                host.notify_left_outside(id, &app.name, code);
                self.tell(id, Some(found));
            }
            return;
        }
        match host.launch_pass_through(id, &app.route, permit) {
            Ok(()) => {
                if let Ok(mut told) = self.told.lock() {
                    told.remove(id);
                }
                host.notify_reopened(id, &app.name, &place_name);
            }
            Err(code) => {
                host.notify_reopen_failed(id, &app.name, code);
                self.tell(id, None);
            }
        }
        host.notify_installs_changed();
    }

    /// The name of the place that `route` leaves through, when it is ready. A paired device is asked only while it
    /// answers, and at most once per `device_backoff`, so one with Pass-through off is not hammered.
    fn ready_place(&self, host: &dyn GuardHost, id: &str, route: &Route) -> Option<String> {
        if !host.is_route_reachable(route) || (matches!(route, Route::DevicePlan { .. }) && !self.device_probe_due(id)) {
            return None;
        }
        host.pass_through_ready(route)
    }

    /// Looks again at every app that waits for its route: the ones that run outside it, then Quick start.
    pub(crate) fn try_pending(self: &Arc<Self>, host: &dyn GuardHost) {
        self.end_told(host);
        for built_in in [BuiltIn::ClaudeApp, BuiltIn::CodexApp] {
            self.enforce(host, built_in.id());
        }
        self.try_quick_start(host);
    }

    /// Attempts pending Quick start desktop apps once their paired device or Hub comes online.
    /// If the user already opened the app externally while offline, leaves it untouched and clears the pending mark.
    fn try_quick_start(self: &Arc<Self>, host: &dyn GuardHost) {
        let candidates: Vec<String> = self
            .pending_quick_start
            .lock()
            .map(|pending| pending.iter().cloned().collect())
            .unwrap_or_default();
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
            if self.ready_place(host, &id, &app.route).is_some() {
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

/// Whether Force applies to this client: only a Pass-through over SSH has a listener that the app must be opened with.
fn is_forced(app: &ProxyApp) -> bool {
    app.enforce_app_launch && is_pass_through(&app.route)
}

fn running_process(host: &dyn GuardHost, id: &str) -> Option<(i32, (u64, u64))> {
    let pid = host.running_pid(id)?;
    Some((pid, host.process_started(pid)?))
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

    /// Puts an entry about a client in the bell. A click opens its Force setting.
    fn tell(&self, client_id: &str, kind: inbox::Kind, key: &str, params: &[(&str, &str)]) {
        inbox::record(
            &self.app,
            inbox::NewEntry {
                kind,
                key: key.into(),
                params: params.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect(),
                route: Some(format!("proxy:enforce:{client_id}")),
                live: false,
            },
            inbox::Alert::Yes,
            inbox::Repeat::Replace,
        );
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

    fn is_route_reachable(&self, route: &Route) -> bool {
        let Route::DevicePlan { device } = route else { return is_pass_through(route) };
        let Some(service) = self.app.try_state::<Service>() else { return false };
        service.probe_device(device);
        service.device_reachable(device)
    }

    fn pass_through_ready(&self, route: &Route) -> Option<String> {
        let service = self.app.try_state::<Service>()?;
        let through = Through::of(route)?;
        match &through {
            Through::Device(_) => through.check(&service).ok()?,
            Through::Hub(hub, via) => service.hub_pass_through_streams(hub, via.as_deref()).map(drop).ok()?,
        }
        Some(through.name(&service))
    }

    fn launch_direct(&self, client_id: &str, mut permit: LaunchPermit) -> Result<(), &'static str> {
        let (settings, providers) = {
            let controller = self.app.try_state::<Controller>().ok_or_else(crate::journal::missing("workerUnavailable"))?;
            let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
            (tools.activity.preferences().proxy, tools.providers.clone())
        };
        proxy::launch(&settings, client_id)?;
        permit.arm_grace();
        providers.watch_direct_launch(client_id.to_owned(), Arc::new(proxy::SystemDesktop), Some(Box::new(permit)));
        Ok(())
    }

    fn launch_pass_through(&self, client_id: &str, route: &Route, permit: LaunchPermit) -> Result<(), &'static str> {
        let (settings, providers) = {
            let controller = self.app.try_state::<Controller>().ok_or_else(crate::journal::missing("workerUnavailable"))?;
            let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
            (tools.activity.preferences().proxy, tools.providers.clone())
        };
        let service = self.app.try_state::<Service>().ok_or_else(crate::journal::missing("workerUnavailable"))?;
        let through = Through::of(route).ok_or_else(crate::journal::missing("proxyLaunchFailed"))?;
        // `pass_through_ready` has just asked the device.
        super::launch::open_through(&service, &providers, &settings, client_id, through, super::launch::Mode::Open, Some(permit)).map(drop)
    }

    fn quit_to_reopen(&self, client_id: &str, route: &Route) -> Result<(), &'static str> {
        let providers = {
            let controller = self.app.try_state::<Controller>().ok_or_else(crate::journal::missing("workerUnavailable"))?;
            let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
            tools.providers.clone()
        };
        providers.quit_to_reopen(client_id, route, &proxy::SystemDesktop)
    }

    fn notify_reopened(&self, client_id: &str, app_name: &str, place_name: &str) {
        self.tell(client_id, inbox::Kind::Info, "proxyAppReopened", &[("name", app_name), ("device", place_name)]);
    }

    fn notify_reopen_failed(&self, client_id: &str, app_name: &str, code: &'static str) {
        self.tell(client_id, inbox::Kind::Error, "proxyAppReopenFailed", &[("name", app_name), ("detail", code)]);
    }

    fn notify_left_outside(&self, client_id: &str, app_name: &str, code: &'static str) {
        self.tell(client_id, inbox::Kind::Error, "proxyAppOutside", &[("name", app_name), ("detail", code)]);
    }

    fn notify_over(&self, client_id: &str) {
        inbox::dismiss_route(&self.app, &format!("proxy:enforce:{client_id}"), Some(inbox::Kind::Error));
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
        let core = GuardCore::new(OWN_LAUNCH_GRACE, PENDING_DEVICE_BACKOFF, ENFORCE_WINDOW);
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
            Arc::new(move |bundle: AppId, _: ProcessId| {
                let Some(client_id) = client_id_for_bundle(bundle.as_str()) else { return };
                let host = LiveHost::new(watch_app.clone());
                watch_core.handle_external_launch(&host, client_id);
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

    /// Called every 2 s, and when paired devices or Hub shares update; runs at most one check at a time off the caller's thread.
    pub fn check_pending(&self) {
        if !self.core.has_pending() && !self.core.has_told() {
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
        /// What happens while the place is asked whether it is ready.
        meanwhile: Mutex<Option<Meanwhile>>,
        fail_quit: AtomicBool,
        fail_launch: AtomicBool,
        quit_calls: Mutex<Vec<String>>,
        pass_through_calls: Mutex<Vec<String>>,
        direct_calls: Mutex<Vec<String>>,
        notifications: Mutex<Vec<(String, String, String)>>,
        failures: Mutex<Vec<(String, String, &'static str)>>,
        left_outside: Mutex<Vec<&'static str>>,
        over: AtomicUsize,
    }

    type Meanwhile = Box<dyn FnOnce(&FakeHost) + Send>;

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
                meanwhile: Mutex::default(),
                fail_quit: AtomicBool::new(false),
                fail_launch: AtomicBool::new(false),
                quit_calls: Mutex::default(),
                pass_through_calls: Mutex::default(),
                direct_calls: Mutex::default(),
                notifications: Mutex::default(),
                failures: Mutex::default(),
                left_outside: Mutex::default(),
                over: AtomicUsize::new(0),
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
        fn is_route_reachable(&self, route: &Route) -> bool {
            is_pass_through(route)
        }
        fn pass_through_ready(&self, route: &Route) -> Option<String> {
            self.ready_checks.fetch_add(1, Ordering::Relaxed);
            let meanwhile = self.meanwhile.lock().unwrap().take();
            if let Some(meanwhile) = meanwhile {
                meanwhile(self);
            }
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
        fn notify_left_outside(&self, _: &str, _: &str, code: &'static str) {
            self.left_outside.lock().unwrap().push(code);
        }
        fn notify_over(&self, _: &str) {
            self.over.fetch_add(1, Ordering::Relaxed);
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
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        host.set_running("claude-app", 4000, (100, 1), false);

        guard.handle_external_launch(&host, "claude-app");

        assert_eq!(*host.quit_calls.lock().unwrap(), vec!["claude-app"]);
        assert_eq!(*host.pass_through_calls.lock().unwrap(), vec!["claude-app"]);
        assert_eq!(
            *host.notifications.lock().unwrap(),
            vec![("claude-app".into(), "Claude App".into(), "Work Mac".into())]
        );
    }

    #[test]
    fn external_launch_on_direct_route_never_forces_reopen() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
        let host = FakeHost::new(claude_app(Route::Plan, false, true));
        host.set_running("claude-app", 4001, (100, 2), false);

        guard.handle_external_launch(&host, "claude-app");

        assert!(host.quit_calls.lock().unwrap().is_empty());
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
        assert!(host.notifications.lock().unwrap().is_empty());
    }

    #[test]
    fn external_launch_while_target_offline_does_not_quit_the_app() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        *host.ready.lock().unwrap() = None;
        host.set_running("claude-app", 4002, (100, 3), false);

        guard.handle_external_launch(&host, "claude-app");

        assert!(host.quit_calls.lock().unwrap().is_empty());
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
        assert_eq!(host.running_pid("claude-app"), Some(4002));
    }

    #[test]
    fn panel_restart_preserves_already_managed_running_app() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
        let host = FakeHost::new(claude_app(device_route(), true, true));
        host.set_running("claude-app", 5000, (200, 1), true);

        guard.run_startup(&host, true);

        assert!(host.quit_calls.lock().unwrap().is_empty());
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
        assert!(!guard.has_pending());
    }

    #[test]
    fn failed_quit_never_loops_on_the_same_pid() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        host.fail_quit.store(true, Ordering::Relaxed);
        host.set_running("claude-app", 6000, (300, 1), false);

        guard.handle_external_launch(&host, "claude-app");
        guard.handle_external_launch(&host, "claude-app");

        assert_eq!(*host.left_outside.lock().unwrap(), vec!["reopenQuitTimeout"], "the person learns once that it stays open");
        assert_eq!(host.quit_calls.lock().unwrap().len(), 1);
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn failed_reopen_after_quit_notifies_the_user() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        host.fail_launch.store(true, Ordering::Relaxed);
        host.set_running("claude-app", 6100, (301, 1), false);

        guard.handle_external_launch(&host, "claude-app");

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
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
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
        let guard2 = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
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
        let guard = GuardCore::new(Duration::ZERO, Duration::from_secs(60), ENFORCE_WINDOW);
        let host = FakeHost::new(claude_app(device_route(), true, true));
        *host.ready.lock().unwrap() = None;

        guard.run_startup(&host, true);
        assert_eq!(host.ready_checks.load(Ordering::Relaxed), 1);

        guard.try_pending(&host);
        guard.try_pending(&host);
        guard.try_pending(&host);
        // The look at startup asked; the ticks within the backoff skip the RPC.
        assert_eq!(host.ready_checks.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn own_launch_permit_suppresses_external_launch_reaction() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        let _permit = guard.begin_launch("claude-app");
        host.set_running("claude-app", 8000, (500, 1), false);

        guard.handle_external_launch(&host, "claude-app");

        assert!(host.quit_calls.lock().unwrap().is_empty());
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn closed_app_during_external_launch_is_never_relaunched() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        // App was launched externally as pid 8100, then already quit before handle_external_launch checked `running_pid`.
        guard.handle_external_launch(&host, "claude-app");

        assert!(host.quit_calls.lock().unwrap().is_empty());
        assert!(host.pass_through_calls.lock().unwrap().is_empty());
        assert!(host.notifications.lock().unwrap().is_empty());
    }

    /// A host whose Claude App runs outside a route that does not connect yet.
    fn waiting_host(route: Route) -> FakeHost {
        let host = FakeHost::new(claude_app(route, false, true));
        *host.ready.lock().unwrap() = None;
        host.set_running("claude-app", 4100, (100, 9), false);
        host
    }

    #[test]
    fn an_app_open_before_its_route_connects_is_reopened_once_the_route_is_ready() {
        let hub = || Route::HubPassThrough { hub: "0123456789abcdef0123456789abcdef".into(), via: None };
        for (route, at_login) in [(device_route(), true), (device_route(), false), (hub(), true), (hub(), false)] {
            let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
            let host = waiting_host(route);
            if at_login {
                guard.run_startup(&host, true);
            } else {
                guard.handle_external_launch(&host, "claude-app");
            }
            guard.try_pending(&host);
            assert!(host.quit_calls.lock().unwrap().is_empty());
            assert!(guard.has_pending(), "it waits for its route");

            *host.ready.lock().unwrap() = Some("Work Mac".into());
            guard.try_pending(&host);
            guard.try_pending(&host);
            assert_eq!(*host.quit_calls.lock().unwrap(), vec!["claude-app"]);
            assert_eq!(*host.pass_through_calls.lock().unwrap(), vec!["claude-app"]);
            assert!(!guard.has_pending());
        }
    }

    #[test]
    fn after_the_window_an_app_is_never_closed_and_the_person_is_told_once() {
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, Duration::ZERO);
        let host = waiting_host(device_route());
        guard.run_startup(&host, true);
        *host.ready.lock().unwrap() = Some("Work Mac".into());
        guard.try_pending(&host);
        guard.handle_external_launch(&host, "claude-app");

        assert!(host.quit_calls.lock().unwrap().is_empty());
        assert_eq!(*host.left_outside.lock().unwrap(), vec![ROUTE_NOT_READY]);
        assert!(!guard.has_pending());
    }

    #[test]
    fn a_told_failure_goes_when_it_is_over_and_not_before() {
        // Left outside: it lasts while that process runs.
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, Duration::ZERO);
        let host = waiting_host(device_route());
        guard.run_startup(&host, true);
        guard.try_pending(&host);
        assert!(guard.has_told());
        assert_eq!(host.over.load(Ordering::Relaxed), 0);
        host.running.lock().unwrap().remove("claude-app");
        guard.try_pending(&host);
        guard.try_pending(&host);
        assert_eq!(host.over.load(Ordering::Relaxed), 1);
        assert!(!guard.has_told());

        // Closed and not opened again: it lasts until the app runs.
        let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
        let host = FakeHost::new(claude_app(device_route(), false, true));
        host.fail_launch.store(true, Ordering::Relaxed);
        host.set_running("claude-app", 4200, (100, 9), false);
        guard.handle_external_launch(&host, "claude-app");
        guard.try_pending(&host);
        assert_eq!((host.failures.lock().unwrap().len(), host.over.load(Ordering::Relaxed)), (1, 0));
        host.set_running("claude-app", 4201, (200, 9), true);
        guard.try_pending(&host);
        assert_eq!(host.over.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn an_app_waits_no_more_when_force_goes_off_its_route_changes_or_it_quits() {
        let changes: [fn(&FakeHost); 4] = [
            |host| host.apps.lock().unwrap().get_mut("claude-app").unwrap().enforce_app_launch = false,
            |host| host.apps.lock().unwrap().get_mut("claude-app").unwrap().route = Route::DevicePlan { device: "fedcba9876543210fedcba9876543210".into() },
            |host| {
                host.running.lock().unwrap().remove("claude-app");
            },
            // Another process took the pid.
            |host| {
                host.started.lock().unwrap().insert(4100, (999, 0));
            },
        ];
        for change in changes {
            // Between two looks, and while the device answers whether it is ready.
            for during_the_answer in [false, true] {
                let guard = GuardCore::new(Duration::ZERO, Duration::ZERO, ENFORCE_WINDOW);
                let host = waiting_host(device_route());
                guard.handle_external_launch(&host, "claude-app");
                assert!(guard.has_pending());
                *host.ready.lock().unwrap() = Some("Work Mac".into());
                if during_the_answer {
                    *host.meanwhile.lock().unwrap() = Some(Box::new(change));
                } else {
                    change(&host);
                }
                guard.try_pending(&host);
                assert!(host.quit_calls.lock().unwrap().is_empty());
                assert!(host.left_outside.lock().unwrap().is_empty());
                assert!(!guard.has_pending());
            }
        }
    }
}
