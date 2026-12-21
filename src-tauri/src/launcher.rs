//! The global command-palette launcher (`launcher.html`): a floating window triggered by a system-wide shortcut
//! that lets the user search and execute Lazy Worker tools, AI apps, remote apps, actions, devices, and meetings
//! without bringing the main panel forward.

use crate::{
    platform::{self, Look, Shortcut, ShortcutConflict, ShortcutRegistration},
    proxy, reveal, Controller,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{
    window::Color, AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};

pub const LABEL: &str = "launcher";
const PAGE: &str = "launcher.html";
const TITLE: &str = "Lazy Worker";
pub const WIDTH: f64 = 640.0;
pub const INITIAL_HEIGHT: f64 = 420.0;
const MIN_HEIGHT: f64 = 62.0;
const MAX_HEIGHT: f64 = 520.0;
/// Grace window right after showing so macOS activation focus events do not dismiss the launcher prematurely.
const FOCUS_GRACE: Duration = Duration::from_millis(220);
/// How long a remote device's cached apps/actions/providers stay fresh before refreshing in the background.
const CACHE_TTL: Duration = Duration::from_secs(20);
/// How long cached local AI client installs (`proxy::detect`) stay fresh.
const INSTALLS_TTL: Duration = Duration::from_secs(30);
/// Bound for main-thread shortcut registration round-trips.
const SHORTCUT_WAIT: Duration = Duration::from_secs(3);

/// Data bridge for Unix-only subsystems (remote devices, actions, providers) injected during app setup so this
/// module stays platform-free.
pub trait Host: Send + Sync {
    fn local_actions(&self) -> Vec<LauncherAction>;
    fn local_providers(&self) -> Vec<LauncherProvider>;
    fn devices(&self) -> Vec<DeviceSummary>;
    fn mirrors(&self) -> Vec<ActiveMirror>;
    fn fetch_device(&self, id: &str) -> DeviceRemoteData;
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherAction {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherProvider {
    pub id: String,
    pub name: String,
    pub template: String,
    pub icon: String,
    pub on: bool,
    pub has_key: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSummary {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub online: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refusal: Option<&'static str>,
    pub pinned_apps: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveMirror {
    pub device_id: String,
    pub bundle_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedApp {
    pub bundle_id: String,
    pub name: String,
    pub version: String,
    pub open: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    #[serde(default)]
    pub terminal: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_through: Option<String>,
    #[serde(default)]
    pub routed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_path: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct DeviceRemoteData {
    pub reachable: bool,
    pub capabilities: Vec<String>,
    pub shell_active: bool,
    pub apps: Vec<CachedApp>,
    pub actions: Vec<LauncherAction>,
    pub pass_through_on: Option<bool>,
    pub remote_power: bool,
    pub providers: Vec<LauncherProvider>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherDevice {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub online: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refusal: Option<&'static str>,
    pub pinned_apps: Vec<String>,
    pub loading: bool,
    pub capabilities: Vec<String>,
    pub shell_active: bool,
    pub apps: Vec<CachedApp>,
    pub actions: Vec<LauncherAction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pass_through_on: Option<bool>,
    pub remote_power: bool,
    pub providers: Vec<LauncherProvider>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherProxyApp {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub custom: bool,
    pub quick_start: bool,
    pub route: proxy::Route,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherRecording {
    pub id: String,
    pub paused: bool,
    pub seconds: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherMeetings {
    pub supported: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording: Option<LauncherRecording>,
    pub floating_hidden: bool,
    pub vault_unlocked: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickStartView {
    pub activity: bool,
    pub caffeinate: bool,
    pub proxy: bool,
    pub can_start_selected: bool,
    pub can_stop_selected: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub look: Option<Look>,
    pub refreshing: bool,
    pub statuses: Value,
    pub quick_start: QuickStartView,
    pub meetings: LauncherMeetings,
    pub proxy_apps: Vec<LauncherProxyApp>,
    pub proxy_installs: proxy::Installs,
    pub providers: Vec<LauncherProvider>,
    pub local_actions: Vec<LauncherAction>,
    pub devices: Vec<LauncherDevice>,
    pub mirrors: Vec<ActiveMirror>,
}

#[derive(Default)]
struct CachedDeviceEntry {
    data: DeviceRemoteData,
    updated_at: Option<Instant>,
    loading: bool,
}

#[derive(Default)]
struct RemoteCache {
    devices: HashMap<String, CachedDeviceEntry>,
    installs: Option<(Instant, proxy::Installs)>,
    installs_loading: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetStatus {
    pub shortcut: Shortcut,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict: Option<ShortcutConflict>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutStatus {
    pub shortcut: Shortcut,
    pub registered: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict: Option<ShortcutConflict>,
    pub presets: Vec<PresetStatus>,
}

/// Recommended shortcut presets checked against active OS shortcuts so the user sees free options immediately.
fn recommended_presets() -> [Shortcut; 4] {
    [
        Shortcut { enabled: true, alt: true, cmd: false, ctrl: false, shift: false, key: "space".into() },
        Shortcut { enabled: true, alt: false, cmd: true, ctrl: false, shift: true, key: "space".into() },
        Shortcut { enabled: true, alt: false, cmd: false, ctrl: true, shift: false, key: "space".into() },
        Shortcut { enabled: true, alt: true, cmd: false, ctrl: false, shift: false, key: "k".into() },
    ]
}

#[derive(Default)]
struct Inner {
    host: Option<Arc<dyn Host>>,
    registration: Option<Box<dyn ShortcutRegistration>>,
    active_shortcut: Option<Shortcut>,
    last_conflict: Option<ShortcutConflict>,
    look: Option<Look>,
    shown_at: Option<Instant>,
    height: f64,
    loaded: bool,
    pending_show: bool,
    cache: RemoteCache,
}

pub struct Launcher {
    inner: Mutex<Inner>,
    visible: AtomicBool,
    covered: AtomicBool,
}

impl Launcher {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                height: INITIAL_HEIGHT,
                ..Inner::default()
            }),
            visible: AtomicBool::new(false),
            covered: AtomicBool::new(false),
        }
    }
}

fn state(app: &AppHandle) -> &Launcher {
    app.state::<Launcher>().inner()
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL)
}

/// Attaches the platform-specific host bridge for remote devices, local actions, and providers.
pub fn set_host(app: &AppHandle, host: Arc<dyn Host>) {
    if let Ok(mut inner) = state(app).inner.lock() {
        inner.host = Some(host);
    }
}

/// Registers the saved global shortcut at startup. Failures are logged without blocking launch.
pub fn install(app: &AppHandle, shortcut: &Shortcut) {
    if let Err(code) = apply_shortcut(app, shortcut) {
        eprintln!("Lazy Worker could not register launcher shortcut: {code}");
    }
}

/// Applies a new global shortcut on the main thread, rolling back to the previous one if registration fails.
pub fn apply_shortcut(app: &AppHandle, shortcut: &Shortcut) -> Result<(), platform::Code> {
    let normalized = shortcut.normalized()?;
    let handle = app.clone();
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let result = apply_shortcut_on_main(&handle, normalized);
        let _ = tx.send(result);
    })
    .map_err(|_| platform::SHORTCUT_UNAVAILABLE)?;
    rx.recv_timeout(SHORTCUT_WAIT)
        .unwrap_or(Err(platform::SHORTCUT_UNAVAILABLE))
}

fn apply_shortcut_on_main(app: &AppHandle, shortcut: Shortcut) -> Result<(), platform::Code> {
    let launcher = state(app);
    let system = app.state::<platform::System>();
    let mut inner = launcher
        .inner
        .lock()
        .map_err(|_| platform::SHORTCUT_UNAVAILABLE)?;

    // Drop the old registration first so re-applying the same combo does not self-conflict.
    let previous = inner.active_shortcut.clone();
    inner.registration.take();

    if !shortcut.enabled || shortcut.key.is_empty() {
        inner.active_shortcut = Some(shortcut);
        inner.last_conflict = None;
        return Ok(());
    }

    let trigger_app = app.clone();
    let callback = Box::new(move || {
        let _ = trigger_app.emit_to("main", "launcher-hotkey-fired", ());
        toggle(&trigger_app);
    });
    match system.global_shortcut.register(&shortcut, callback) {
        Ok(reg) => {
            inner.registration = Some(reg);
            inner.active_shortcut = Some(shortcut);
            inner.last_conflict = None;
            Ok(())
        }
        Err(code) => {
            let detected = system.global_shortcut.check_conflict(&shortcut).or(Some(
                if code == platform::SHORTCUT_IN_USE {
                    ShortcutConflict::InUse
                } else {
                    ShortcutConflict::Unavailable
                },
            ));
            // Roll back to the previously working shortcut if there was one.
            if let Some(prev) = previous.filter(|item| item.enabled) {
                let rollback_app = app.clone();
                if let Ok(reg) = system.global_shortcut.register(
                    &prev,
                    Box::new(move || {
                        let _ = rollback_app.emit_to("main", "launcher-hotkey-fired", ());
                        toggle(&rollback_app);
                    }),
                ) {
                    inner.registration = Some(reg);
                    inner.active_shortcut = Some(prev);
                    inner.last_conflict = None;
                    return Err(code);
                }
            }
            inner.last_conflict = detected;
            Err(code)
        }
    }
}

/// Current live registration and OS conflict status of the launcher shortcut plus recommended presets.
pub fn status(app: &AppHandle, controller: &Controller) -> Result<Value, &'static str> {
    let shortcut = controller
        .lock()
        .map_err(|_| "workerUnavailable")?
        .activity
        .preferences()
        .launcher_shortcut;
    let handle = app.clone();
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let result = status_on_main(&handle, shortcut);
        let _ = tx.send(result);
    })
    .map_err(|_| "workerUnavailable")?;
    rx.recv_timeout(SHORTCUT_WAIT)
        .unwrap_or(Err("workerUnavailable"))
}

fn status_on_main(app: &AppHandle, shortcut: Shortcut) -> Result<Value, &'static str> {
    let system = app.state::<platform::System>();
    let (registered, last_conflict) = {
        let inner = state(app).inner.lock().map_err(|_| "workerUnavailable")?;
        (inner.registration.is_some(), inner.last_conflict)
    };
    let conflict = if shortcut.enabled && !shortcut.key.is_empty() {
        system
            .global_shortcut
            .check_conflict(&shortcut)
            .or(if registered { None } else { last_conflict })
    } else {
        None
    };
    let presets = recommended_presets()
        .into_iter()
        .map(|preset| PresetStatus {
            conflict: system.global_shortcut.check_conflict(&preset),
            shortcut: preset,
        })
        .collect();
    serde_json::to_value(ShortcutStatus {
        shortcut,
        registered,
        conflict,
        presets,
    })
    .map_err(|_| "workerUnavailable")
}

/// Unregisters the global shortcut and cleans up the panel class before exit.
pub fn stop(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(launcher) = handle.try_state::<Launcher>() {
            if let Ok(mut inner) = launcher.inner.lock() {
                inner.registration.take();
            }
        }
        if let Some(win) = window(&handle) {
            let system = handle.state::<platform::System>().launcher_window.clone();
            let _ = platform::with_native(&win, move |native| {
                let _ = system.restore(native);
            });
        }
    });
}

/// Hides the launcher when screen capture protection ("hide while sharing") activates.
pub fn cover(app: &AppHandle, hidden: bool) {
    let Some(launcher) = app.try_state::<Launcher>() else {
        return;
    };
    launcher.covered.store(hidden, Ordering::SeqCst);
    if hidden && launcher.visible.load(Ordering::SeqCst) {
        hide(app, false);
    }
    if let Some(win) = window(app) {
        let _ = win.set_content_protected(hidden);
    }
}

/// Toggles the global launcher open or closed.
pub fn toggle(app: &AppHandle) {
    let Some(launcher) = app.try_state::<Launcher>() else {
        return;
    };
    if launcher.visible.load(Ordering::SeqCst) {
        hide(app, true);
    } else {
        open(app);
    }
}

/// Opens the launcher on the active screen without bringing the main panel forward.
pub fn open(app: &AppHandle) {
    let Some(launcher) = app.try_state::<Launcher>() else {
        return;
    };
    if launcher.covered.load(Ordering::SeqCst) {
        return;
    }
    refresh(app, false);

    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = window(&handle) {
            let loaded = state(&handle)
                .inner
                .lock()
                .map(|mut inner| {
                    if !inner.loaded {
                        inner.pending_show = true;
                    }
                    inner.loaded
                })
                .unwrap_or(false);
            if loaded {
                present(&handle, &win);
            }
            return;
        }
        if let Ok(mut inner) = state(&handle).inner.lock() {
            inner.loaded = false;
            inner.pending_show = true;
        }
        if let Err(code) = create_window(&handle) {
            eprintln!("Lazy Worker could not create launcher window: {code}");
            if let Ok(mut inner) = state(&handle).inner.lock() {
                inner.pending_show = false;
            }
        }
    });
}

/// Called from `reveal::ready` once `launcher.html` has finished its first paint.
pub fn ready(app: &AppHandle) {
    let should_show = state(app)
        .inner
        .lock()
        .map(|mut inner| {
            inner.loaded = true;
            let show = inner.pending_show;
            inner.pending_show = false;
            show
        })
        .unwrap_or(false);
    if !should_show || state(app).covered.load(Ordering::SeqCst) {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = window(&handle) {
            present(&handle, &win);
        }
    });
}

fn create_window(app: &AppHandle) -> Result<(), platform::Code> {
    reveal::created(app, LABEL);
    let win = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(PAGE.into()))
        .title(TITLE)
        .inner_size(WIDTH, INITIAL_HEIGHT)
        .visible(false)
        .transparent(true)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .build()
        .map_err(|_| "launcherWindowFailed")?;
    let _ = win.set_background_color(Some(Color(0, 0, 0, 0)));

    let covered = state(app).covered.load(Ordering::SeqCst);
    let _ = win.set_content_protected(covered);

    let dress_app = app.clone();
    let system = app.state::<platform::System>().launcher_window.clone();
    let _ = platform::with_native(&win, move |native| {
        if let Ok(look) = system.dress(native) {
            if let Ok(mut inner) = state(&dress_app).inner.lock() {
                inner.look = Some(look);
            }
            let _ = dress_app.emit_to(LABEL, "launcher-look", json!({ "look": look }));
        }
    });

    let event_app = app.clone();
    win.on_window_event(move |event| match event {
        WindowEvent::Focused(false) => {
            let launcher = state(&event_app);
            if !launcher.visible.load(Ordering::SeqCst) {
                return;
            }
            let within_grace = launcher
                .inner
                .lock()
                .ok()
                .and_then(|inner| inner.shown_at)
                .is_some_and(|at| at.elapsed() < FOCUS_GRACE);
            if !within_grace {
                hide(&event_app, false);
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            hide(&event_app, true);
        }
        _ => {}
    });

    Ok(())
}

fn present(app: &AppHandle, win: &WebviewWindow) {
    let launcher = state(app);
    if launcher.covered.load(Ordering::SeqCst) {
        return;
    }
    let height = launcher
        .inner
        .lock()
        .map(|mut inner| {
            inner.shown_at = Some(Instant::now());
            inner.height.clamp(MIN_HEIGHT, MAX_HEIGHT)
        })
        .unwrap_or(INITIAL_HEIGHT);
    launcher.visible.store(true, Ordering::SeqCst);

    let system = app.state::<platform::System>().launcher_window.clone();
    let emit_app = app.clone();
    let _ = platform::with_native(win, move |native| {
        let _ = system.show(native, WIDTH, height);
        let _ = emit_app.emit_to(LABEL, "launcher-opened", ());
    });
}

/// Hides the launcher window. When `restore_focus` is true, returns keyboard focus to the previously active app.
pub fn hide(app: &AppHandle, restore_focus: bool) {
    let Some(launcher) = app.try_state::<Launcher>() else {
        return;
    };
    launcher.visible.store(false, Ordering::SeqCst);
    if let Ok(mut inner) = launcher.inner.lock() {
        inner.pending_show = false;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = window(&handle) {
            let system = handle.state::<platform::System>().launcher_window.clone();
            let emit_app = handle.clone();
            let _ = platform::with_native(&win, move |native| {
                let _ = system.hide(native, restore_focus);
                let _ = emit_app.emit_to(LABEL, "launcher-closed", ());
            });
        }
    });
}

/// Resizes the launcher window height (keeping its top edge anchored) to fit the rendered results.
pub fn resize(app: &AppHandle, height: f64) -> Result<(), &'static str> {
    if !height.is_finite() {
        return Err("badRequest");
    }
    let clamped = height.clamp(MIN_HEIGHT, MAX_HEIGHT);
    if let Ok(mut inner) = state(app).inner.lock() {
        inner.height = clamped;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = window(&handle) {
            let system = handle.state::<platform::System>().launcher_window.clone();
            let _ = platform::with_native(&win, move |native| {
                let _ = system.resize(native, clamped);
            });
        }
    });
    Ok(())
}

/// Brings the main Lazy Worker panel forward (respecting presentation hiding) and routes it to `route`.
pub fn open_in_app(app: &AppHandle, route: &str) -> Result<(), &'static str> {
    if route.is_empty() || route.len() > 160 {
        return Err("badRequest");
    }
    hide(app, false);
    if !crate::presentation::is_hidden(app) {
        let main = app.get_webview_window("main").ok_or("workerUnavailable")?;
        reveal::show(&main).map_err(|_| "workerUnavailable")?;
    }
    if route == "meetings:record" {
        let _ = app.emit_to("main", "meeting-record-requested", ());
    } else {
        let _ = app.emit_to("main", "launcher-open-route", json!({ "route": route }));
    }
    Ok(())
}

/// Triggers a non-blocking background refresh of stale device caches and local AI client installs.
pub fn refresh(app: &AppHandle, force: bool) {
    let Some(launcher) = app.try_state::<Launcher>() else {
        return;
    };
    let (host, devices_to_fetch, fetch_installs) = {
        let Ok(mut inner) = launcher.inner.lock() else {
            return;
        };
        let host = inner.host.clone();
        let installs_stale = force
            || inner
                .cache
                .installs
                .as_ref()
                .is_none_or(|(at, _)| at.elapsed() > INSTALLS_TTL);
        let fetch_installs = installs_stale && !inner.cache.installs_loading;
        if fetch_installs {
            inner.cache.installs_loading = true;
        }

        let mut to_fetch = Vec::new();
        if let Some(host_ref) = host.as_ref() {
            let devices = host_ref.devices();
            for dev in devices {
                if dev.online != Some(true) || dev.refusal.is_some() {
                    continue;
                }
                let entry = inner.cache.devices.entry(dev.id.clone()).or_default();
                let stale = force
                    || entry
                        .updated_at
                        .is_none_or(|at| at.elapsed() > CACHE_TTL);
                if stale && !entry.loading {
                    entry.loading = true;
                    to_fetch.push(dev.id);
                }
            }
        }
        (host, to_fetch, fetch_installs)
    };

    if fetch_installs {
        let handle = app.clone();
        thread::spawn(move || {
            let detected = proxy::detect();
            if let Some(launcher) = handle.try_state::<Launcher>() {
                if let Ok(mut inner) = launcher.inner.lock() {
                    inner.cache.installs = Some((Instant::now(), detected));
                    inner.cache.installs_loading = false;
                }
            }
            let _ = handle.emit_to(LABEL, "launcher-updated", ());
        });
    }

    if let Some(host) = host {
        for device_id in devices_to_fetch {
            let handle = app.clone();
            let host = host.clone();
            thread::spawn(move || {
                let data = host.fetch_device(&device_id);
                if let Some(launcher) = handle.try_state::<Launcher>() {
                    if let Ok(mut inner) = launcher.inner.lock() {
                        let entry = inner.cache.devices.entry(device_id).or_default();
                        if data.reachable {
                            entry.data = data;
                            entry.updated_at = Some(Instant::now());
                        }
                        entry.loading = false;
                    }
                }
                let _ = handle.emit_to(LABEL, "launcher-updated", ());
            });
        }
    }
}

/// Builds a live snapshot of all local state + cached remote device data with zero network I/O.
pub fn snapshot(app: &AppHandle, controller: &Controller) -> Result<Value, &'static str> {
    let (statuses_val, preferences, recording, vault_unlocked) = {
        let mut tools = controller.lock().map_err(|_| "workerUnavailable")?;
        let preferences = tools.activity.preferences();
        let statuses = tools.statuses();
        let statuses_val = serde_json::to_value(&statuses).map_err(|_| "workerUnavailable")?;
        let recording = tools.meetings.recording().map(|rec| LauncherRecording {
            id: rec.id,
            paused: rec.paused,
            seconds: rec.seconds,
            title: rec.title.or(rec.suggested_title),
            app: rec.app,
        });
        let vault_unlocked = !tools.meetings.vault().is_locked();
        (statuses_val, preferences, recording, vault_unlocked)
    };

    let floating_hidden = crate::meetings::floating::hidden(app);

    let activity_on = statuses_val["activity"]["mode"].as_str().is_some_and(|m| m != "off");
    let activity_ok = statuses_val["activity"]["supported"].as_bool().unwrap_or(false);
    let caff_on = statuses_val["caffeinate"]["mode"].as_str().is_some_and(|m| m != "off");
    let caff_ok = statuses_val["caffeinate"]["supported"].as_bool().unwrap_or(false);
    let proxy_on = statuses_val["proxy"]["mode"].as_str().is_some_and(|m| m != "off");
    let proxy_ok = statuses_val["proxy"]["supported"].as_bool().unwrap_or(false);
    let meetings_supported = statuses_val["meetings"]["supported"].as_bool().unwrap_or(false);

    let qs = &preferences.quick_start;
    let can_start_selected = (qs.activity && activity_ok && !activity_on)
        || (qs.caffeinate && caff_ok && !caff_on)
        || (qs.proxy && proxy_ok && !proxy_on);
    let can_stop_selected = (qs.activity && activity_on)
        || (qs.caffeinate && caff_on)
        || (qs.proxy && proxy_on);

    let proxy_apps = preferences
        .proxy
        .apps
        .iter()
        .map(|entry| LauncherProxyApp {
            id: entry.id.clone(),
            name: entry.name.clone(),
            icon: entry.icon.clone(),
            custom: entry.command.is_some(),
            quick_start: entry.quick_start,
            route: entry.route.clone(),
        })
        .collect();

    let (look, host, proxy_installs, installs_loading) = {
        let inner = state(app).inner.lock().map_err(|_| "workerUnavailable")?;
        (
            inner.look,
            inner.host.clone(),
            inner
                .cache
                .installs
                .as_ref()
                .map(|(_, v)| v.clone())
                .unwrap_or(proxy::Installs {
                    claude_code: false,
                    claude_app: false,
                    codex_code: false,
                    codex_app: false,
                    claude_app_running: false,
                    codex_app_running: false,
                    claude_app_routed: false,
                    codex_app_routed: false,
                    claude_app_managed: false,
                    codex_app_managed: false,
                }),
            inner.cache.installs_loading,
        )
    };

    let (local_actions, providers, raw_devices, mirrors) = match host {
        Some(h) => (
            h.local_actions(),
            h.local_providers(),
            h.devices(),
            h.mirrors(),
        ),
        None => (Vec::new(), Vec::new(), Vec::new(), Vec::new()),
    };

    let (devices, any_device_loading) = {
        let inner = state(app).inner.lock().map_err(|_| "workerUnavailable")?;
        let mut loading_any = false;
        let list = raw_devices
            .into_iter()
            .map(|dev| {
                let cached = inner.cache.devices.get(&dev.id);
                let loading = cached.is_some_and(|entry| entry.loading);
                if loading {
                    loading_any = true;
                }
                let data = cached.map(|entry| entry.data.clone()).unwrap_or_default();
                LauncherDevice {
                    id: dev.id,
                    name: dev.name,
                    kind: dev.kind,
                    online: dev.online,
                    refusal: dev.refusal,
                    pinned_apps: dev.pinned_apps,
                    loading,
                    capabilities: data.capabilities,
                    shell_active: data.shell_active,
                    apps: data.apps,
                    actions: data.actions,
                    pass_through_on: data.pass_through_on,
                    remote_power: data.remote_power,
                    providers: data.providers,
                }
            })
            .collect();
        (list, loading_any)
    };

    let snap = Snapshot {
        look,
        refreshing: installs_loading || any_device_loading,
        statuses: statuses_val,
        quick_start: QuickStartView {
            activity: qs.activity,
            caffeinate: qs.caffeinate,
            proxy: qs.proxy,
            can_start_selected,
            can_stop_selected,
        },
        meetings: LauncherMeetings {
            supported: meetings_supported,
            recording,
            floating_hidden,
            vault_unlocked,
        },
        proxy_apps,
        proxy_installs,
        providers,
        local_actions,
        devices,
        mirrors,
    };
    serde_json::to_value(snap).map_err(|_| "workerUnavailable")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_defaults_to_hidden_and_uncovered() {
        let launcher = Launcher::new();
        assert!(!launcher.visible.load(Ordering::SeqCst));
        assert!(!launcher.covered.load(Ordering::SeqCst));
        assert_eq!(launcher.inner.lock().unwrap().height, INITIAL_HEIGHT);
    }

    #[test]
    fn cached_app_round_trips_json() {
        let app = CachedApp {
            bundle_id: "com.microsoft.teams2".into(),
            name: "Microsoft Teams".into(),
            version: "24.1".into(),
            open: true,
            badge: Some("3".into()),
            terminal: false,
            route_through: None,
            routed: false,
            icon_path: Some("/tmp/icon.png".into()),
        };
        let encoded = serde_json::to_value(&app).unwrap();
        assert_eq!(encoded["bundleId"], "com.microsoft.teams2");
        assert_eq!(encoded["badge"], "3");
        let decoded: CachedApp = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.name, "Microsoft Teams");
        assert!(decoded.open);
    }
}
