//! Shared native host coordinator for Whiteboard windows, global shortcut, display/sleep/lock watches,
//! and pointer-crossing monitor focus.
//!
//! Platform-free: delegates every OS operation to `platform::WhiteboardHost` and `platform::GlobalShortcut`,
//! and keeps all state rules inside `whiteboard::session::Workspace`.

use super::{
    display::{DisplayId, DisplayInfo, Point, Rect},
    session::{
        BoardWindowPlan, HostPlan, OverlayPlan, Reassignment, ScreenMode, StrokeOwner, Surface,
        SuspendReason, Workspace, WorkspaceState,
    },
    storage::BoardStore,
};
use crate::platform::{
    self, DisplayGeometry, Frame, HostEvent, HostWatch, Look, OverlayInputMode, Shortcut,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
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

pub const LABEL_BOARD: &str = "whiteboard-board";
pub const LABEL_CONTROLS: &str = "whiteboard-controls";
pub const LABEL_OVERLAY_PREFIX: &str = "whiteboard-overlay-";

const PAGE_BOARD: &str = "whiteboard-board.html";
const PAGE_CONTROLS: &str = "whiteboard-controls.html";
const PAGE_OVERLAY: &str = "whiteboard-overlay.html";

const CONTROLS_DEFAULT_WIDTH: f64 = 820.0;
const CONTROLS_HEIGHT: f64 = 46.0;
const CONTROLS_MIN_WIDTH: f64 = 200.0;
const CONTROLS_MAX_WIDTH: f64 = 1120.0;
const CONTROLS_MAX_HEIGHT: f64 = 460.0;
const CONTROLS_MAX_ANCHORS: usize = 32;
const CONTROLS_TOP_MARGIN: f64 = 14.0;
const MAIN_THREAD_WAIT: Duration = Duration::from_secs(3);
const POINTER_POLL: Duration = Duration::from_millis(60);
/// A page that lasts this long after a crash starts over with an immediate reload.
const RELOAD_STABLE: Duration = Duration::from_secs(60);

/// Event emitted to Whiteboard windows whenever workspace state or display overlay geometry changes.
pub const STATE_EVENT: &str = "whiteboard-state";
/// Event emitted to the active Screen overlay when the user triggers a capture from the Controls strip.
pub const SCREEN_CAPTURE_EVENT: &str = "whiteboard-screen-capture-request";
/// Event emitted to the active Screen overlay when the user triggers Undo/Redo/Narration/Shortcuts from the top bar.
pub const SCREEN_ACTION_EVENT: &str = "whiteboard-screen-action";
/// Event emitted to all Whiteboard windows while the user holds `Control` to show shortcut keycap badges.
pub const CTRL_HINTS_EVENT: &str = "whiteboard-ctrl-hints";

/// Default global entry shortcut for Whiteboard (`README.md`: Option+Shift+D).
pub fn default_shortcut() -> Shortcut {
    Shortcut {
        // Off where the system asks the person about the keys, as the one of the launcher.
        enabled: platform::launcher_shortcuts()[0].enabled,
        alt: true,
        cmd: false,
        ctrl: false,
        shift: true,
        key: "d".into(),
    }
}

/// The keys that hide and clear the marks from any app. They exist only while a Screen session runs, so they never take a
/// key from another app the rest of the time.
fn screen_shortcut(key: &str) -> Shortcut {
    Shortcut { key: key.into(), ..default_shortcut() }
}

/// The answer to a request to draw while the person keeps the drawing out of a capture.
const HIDDEN: &str = "whiteboardHiddenWhileSharing";

/// True when `label` belongs to any Whiteboard native window.
pub fn is_whiteboard_label(label: &str) -> bool {
    label == LABEL_BOARD || label == LABEL_CONTROLS || overlay_display_id(label).is_some()
}

/// Extracts the display id from an overlay window label (`whiteboard-overlay-<id>`).
pub fn overlay_display_id(label: &str) -> Option<&str> {
    let id = label.strip_prefix(LABEL_OVERLAY_PREFIX)?;
    let valid = !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    valid.then_some(id)
}

fn overlay_label(display_id: &DisplayId) -> String {
    format!("{LABEL_OVERLAY_PREFIX}{}", display_id.as_str())
}

fn to_display_info(geom: DisplayGeometry) -> DisplayInfo {
    DisplayInfo {
        id: DisplayId::new(geom.id),
        name: geom.name,
        frame: Rect::new(geom.x, geom.y, geom.width, geom.height),
        visible_frame: Rect::new(
            geom.visible_x,
            geom.visible_y,
            geom.visible_width,
            geom.visible_height,
        ),
        scale: geom.scale,
        primary: geom.primary,
    }
}

fn to_frame(rect: Rect) -> Frame {
    Frame {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayUiState {
    pub can_undo: bool,
    pub can_redo: bool,
    pub narration_active: bool,
    pub active_tool: String,
    pub last_ink: String,
}

impl Default for OverlayUiState {
    fn default() -> Self {
        Self {
            can_undo: false,
            can_redo: false,
            narration_active: false,
            active_tool: "pen".to_owned(),
            last_ink: "pen".to_owned(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub plan: HostPlan,
    pub displays: Vec<DisplayInfo>,
    pub disconnected_displays: Vec<(DisplayId, String)>,
    pub has_screen_marks: bool,
    /// Marks on the active display, the ones that Clear removes.
    pub has_active_marks: bool,
    pub shortcut_registered: bool,
    pub shortcut: Shortcut,
    /// The keys of Hide and Clear, when macOS gave them to the app.
    pub hide_shortcut: Option<Shortcut>,
    pub clear_shortcut: Option<Shortcut>,
    pub look: Option<Look>,
    pub active_board_id: Option<String>,
    pub overlay_ui: OverlayUiState,
    pub controls_frame: Option<Rect>,
    pub controls_above: bool,
    /// The center of each button of the bar, from its left edge.
    pub controls_anchors: BTreeMap<String, f64>,
}

struct PendingMove {
    serial: u64,
    transfer: Reassignment,
    reply: mpsc::SyncSender<Option<String>>,
    sent: bool,
}

impl PendingMove {
    fn accept(&mut self, label: &str, serial: u64, transfer: &Reassignment, marks: Option<String>) -> Result<(), &'static str> {
        let expected = if self.sent { &transfer.to_display } else { &transfer.from_display };
        if serial != self.serial || &self.transfer != transfer || label != overlay_label(expected) || self.sent == marks.is_some() {
            return Err("notPermitted");
        }
        self.reply.try_send(marks).map_err(crate::journal::because("workerUnavailable"))?;
        self.sent = true;
        Ok(())
    }
}

/// Spaces the reloads of pages that keep crashing. Each reload starts a process, so a page that crashes while it loads
/// would otherwise start them without end.
#[derive(Default)]
struct Reloads(HashMap<String, (Instant, u32)>);

impl Reloads {
    /// How long to wait before the page reloads: not at all after a first crash, then 1, 2, 4 and 8 seconds.
    fn crashed(&mut self, label: &str, now: Instant) -> Duration {
        let earlier = self
            .0
            .get(label)
            .filter(|(at, _)| now.saturating_duration_since(*at) < RELOAD_STABLE)
            .map_or(0, |(_, count)| *count);
        self.0.insert(label.to_owned(), (now, earlier.saturating_add(1)));
        match earlier {
            0 => Duration::ZERO,
            _ => Duration::from_secs(1 << (earlier - 1).min(3)),
        }
    }

    /// False once the window was closed or its page crashed again: that reload is no longer the one to run.
    fn is_current(&self, label: &str, crash: Instant) -> bool {
        self.0.get(label).is_some_and(|(at, _)| *at == crash)
    }

    fn forget(&mut self, label: &str) {
        self.0.remove(label);
    }
}

#[derive(Default)]
struct Inner {
    reloads: Reloads,
    pending_move: Option<PendingMove>,
    move_serial: u64,
    workspace: Workspace,
    binding: crate::shortcut::Binding,
    hide_binding: crate::shortcut::Binding,
    clear_binding: crate::shortcut::Binding,
    host_watch: Option<Box<dyn HostWatch>>,
    overlay_labels: HashSet<String>,
    board_dressed: bool,
    controls_dressed: bool,
    look: Option<Look>,
    active_board_id: Option<String>,
    overlay_ui: OverlayUiState,
    controls_size: Option<(f64, f64)>,
    controls_anchors: BTreeMap<String, f64>,
    /// Where the app put the strip since it was last dragged. `WindowEvent::Moved` comes later, sometimes after the next
    /// move, and for a drag alike.
    controls_applied: Vec<Point>,
    pointer_watch_running: bool,
    controls_positions: HashMap<DisplayId, Point>,
}

impl Inner {
    /// Saves where a drag left the strip. The place the app itself chose is not saved, so the strip stays centered
    /// when its width changes.
    fn record_controls_drag(&mut self, window: Point) -> Option<DisplayId> {
        if self.controls_applied.iter().any(|at| (at.x - window.x).abs() < 1.0 && (at.y - window.y).abs() < 1.0) {
            return None;
        }
        self.controls_applied.clear();
        let id = self.workspace.active_display().cloned()?;
        let plan = self.workspace.plan(false, None);
        let offset = controls_layout(self, &plan).map_or(0., |c| c.strip.y - c.window.y);
        self.controls_positions.insert(id.clone(), Point::new(window.x, window.y + offset));
        Some(id)
    }

    /// Only a session on Screen with another display to cross to follows the pointer.
    fn follows_pointer(&self) -> bool {
        self.workspace.state() == WorkspaceState::Active
            && self.workspace.active_surface() == Surface::Screen
            && self.workspace.displays().len() > 1
    }
}

pub struct Host {
    pub(super) exit: Mutex<super::exit::Gate>,
    inner: Mutex<Inner>,
    store: Mutex<Option<Arc<BoardStore>>>,
    /// The drawing and the boards stay hidden: a capture runs and their exception is off.
    covered: AtomicBool,
    /// A capture runs and Lazy Worker hides from it, so the bar asks to stay out of the picture.
    exposed: AtomicBool,
    stopping: AtomicBool,
}

impl Default for Host {
    fn default() -> Self {
        Self::new()
    }
}

impl Host {
    pub fn new() -> Self {
        Self {
            exit: Mutex::default(),
            inner: Mutex::new(Inner::default()),
            store: Mutex::new(None),
            covered: AtomicBool::new(false),
            exposed: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
        }
    }
}

fn state(app: &AppHandle) -> Option<&Host> {
    app.try_state::<Host>().map(|s| s.inner())
}

/// Initializes display topology, encrypted Boards storage, OS lifecycle watches, and the global shortcut (`⌥⇧D`).
/// Skips shortcut registration if it collides with `reserved_shortcut` (e.g. Quick launcher).
pub fn install(app: &AppHandle, shortcut: &Shortcut, reserved_shortcut: &Shortcut) {
    let Some(host) = state(app) else {
        return;
    };
    if let Ok(config_dir) = app.path().app_config_dir() {
        let secrets = app.state::<platform::System>().secrets.clone();
        if let Ok(mut slot) = host.store.lock() {
            *slot = Some(Arc::new(BoardStore::new(config_dir.join("whiteboard"), secrets)));
        }
    }
    let displays = query_displays_sync(app);
    if let Ok(mut inner) = host.inner.lock() {
        inner.workspace = Workspace::new(displays);
    }

    let watch_app = app.clone();
    let system = app.state::<platform::System>().whiteboard_host.clone();
    if let Ok(watch) = system.watch(Box::new(move |event| handle_host_event(&watch_app, event))) {
        if let Ok(mut inner) = host.inner.lock() {
            inner.host_watch = Some(watch);
        }
    }

    if crate::shortcut::conflicts(shortcut, reserved_shortcut) {
        eprintln!("Lazy Worker: Whiteboard shortcut conflicts with the Quick launcher shortcut.");
    } else if let Err(code) = apply_shortcut(app, shortcut) {
        eprintln!("Lazy Worker could not register Whiteboard shortcut: {code}");
    }
}

pub fn apply_shortcut(app: &AppHandle, shortcut: &Shortcut) -> Result<(), platform::Code> {
    let shortcut = shortcut.normalized()?;
    let handle = app.clone();
    run_on_main_sync(app, move || {
        let host = state(&handle).ok_or_else(crate::journal::missing("workerUnavailable"))?;
        let system = handle.state::<platform::System>();
        let trigger = handle.clone();
        host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?.binding.apply(
            system.global_shortcut.as_ref(), platform::Purpose::Boards, shortcut, move || {
                let _ = trigger.emit_to("main", "whiteboard-hotkey-fired", ());
                let _ = trigger_global_shortcut(&trigger);
            },
        )?;
        if let Ok(snap) = snapshot(&handle) {
            let _ = handle.emit_to(LABEL_CONTROLS, STATE_EVENT, &snap);
        }
        Ok(())
    }).ok_or(platform::SHORTCUT_UNAVAILABLE)?
}

pub fn shortcut_status(app: &AppHandle, shortcut: Shortcut, reserved: Shortcut) -> Result<serde_json::Value, platform::Code> {
    let handle = app.clone();
    run_on_main_sync(app, move || {
        let host = state(&handle).ok_or_else(crate::journal::missing("workerUnavailable"))?;
        let system = handle.state::<platform::System>();
        let inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        let presets = [
            default_shortcut(),
            Shortcut { key: "w".into(), ..default_shortcut() },
            Shortcut { ctrl: true, alt: false, ..default_shortcut() },
            Shortcut { key: "b".into(), ..default_shortcut() },
        ];
        inner.binding.status(system.global_shortcut.as_ref(), &shortcut, &reserved, presets)
    }).ok_or_else(crate::journal::missing("workerUnavailable"))?
}

/// Returns the transparently encrypted Boards library store.
pub fn store(app: &AppHandle) -> Option<Arc<BoardStore>> {
    state(app)?.store.lock().ok()?.clone()
}

/// Cleans up shortcut registration, host watch, pointer watcher, and restores dressed window classes before exit.
pub fn stop(app: &AppHandle) {
    let Some(host) = state(app) else {
        return;
    };
    host.stopping.store(true, Ordering::SeqCst);
    if let Ok(slot) = host.store.lock() {
        if let Some(store) = slot.as_ref() {
            store.lock_in_memory();
        }
    }
    let handle = app.clone();
    let _ = run_on_main_sync(app, move || {
        let Some(host) = state(&handle) else {
            return;
        };
        let labels = if let Ok(mut inner) = host.inner.lock() {
            inner.binding = Default::default();
            inner.hide_binding = Default::default();
            inner.clear_binding = Default::default();
            inner.host_watch.take();
            let mut all: Vec<String> = inner.overlay_labels.drain().collect();
            if inner.board_dressed {
                all.push(LABEL_BOARD.to_owned());
                inner.board_dressed = false;
            }
            if inner.controls_dressed {
                all.push(LABEL_CONTROLS.to_owned());
                inner.controls_dressed = false;
            }
            all
        } else {
            Vec::new()
        };
        let adapter = handle.state::<platform::System>().whiteboard_host.clone();
        for label in labels {
            if let Some(win) = handle.get_webview_window(&label) {
                let adapter = adapter.clone();
                let _ = platform::with_native(&win, move |native| {
                    let _ = adapter.restore(native);
                });
            }
        }
    });
}

/// Called from the 1-second app clock as a safety net for OS screen lock.
pub fn tick(app: &AppHandle) {
    let Some(host) = state(app) else {
        return;
    };
    let locked = app.state::<platform::System>().session_activity.screen_locked();
    if locked {
        // Always drop the encrypted library key from RAM on screen lock, even when only the main panel library was opened.
        if let Ok(slot) = host.store.lock() {
            if let Some(store) = slot.as_ref() {
                store.lock_in_memory();
            }
        }
        let active = host
            .inner
            .lock()
            .ok()
            .is_some_and(|inner| inner.workspace.state() == WorkspaceState::Active);
        if active {
            handle_host_event(app, HostEvent::ScreenLocked);
        }
    }
}

/// Follows a capture of the screen. The marks and the board are there to be seen, so they stay in the picture, and
/// `exposed` leaves only the bar out of it where the system allows it. `hidden` takes every window away, for a person who
/// turned their exception off, and what was on screen comes back after the capture.
pub fn cover(app: &AppHandle, exposed: bool, hidden: bool) {
    let Some(host) = state(app) else {
        return;
    };
    let changed = host.covered.swap(hidden, Ordering::SeqCst) != hidden;
    host.exposed.store(exposed, Ordering::SeqCst);
    if let Some(win) = app.get_webview_window(LABEL_CONTROLS) {
        let _ = win.set_content_protected(exposed);
    }
    if changed {
        if let Ok(mut inner) = host.inner.lock() {
            let mut plan = inner.workspace.plan(false, None);
            if hidden && plan.capturing {
                plan = inner.workspace.suspend(SuspendReason::User);
            }
            // Its windows go away with the keyboard, so the app behind gets it back.
            plan.restore_previous_app |= hidden && plan.takes_keyboard();
            drop(inner);
            apply_plan(app, plan);
        }
    }
}

/// Returns the current host snapshot for any authorized Whiteboard or main panel window.
pub fn snapshot(app: &AppHandle) -> Result<Snapshot, &'static str> {
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
    let plan = inner.workspace.plan(false, None);
    let controls = controls_layout(&inner, &plan);
    Ok(Snapshot {
        plan,
        displays: inner.workspace.displays(),
        disconnected_displays: inner
            .workspace
            .disconnected_sessions_with_marks()
            .into_iter()
            .map(|session| (session.display_id.clone(), session.name.clone()))
            .collect(),
        has_screen_marks: inner.workspace.any_screen_marks(),
        has_active_marks: inner.workspace.active_display_has_marks(),
        shortcut_registered: inner.binding.registered(),
        shortcut: inner.binding.active.clone().unwrap_or_else(default_shortcut),
        hide_shortcut: inner.hide_binding.held(),
        clear_shortcut: inner.clear_binding.held(),
        look: inner.look,
        active_board_id: inner.active_board_id.clone(),
        overlay_ui: inner.overlay_ui.clone(),
        controls_frame: controls.map(|c| c.strip),
        controls_above: controls.is_some_and(|c| c.above),
        controls_anchors: inner.controls_anchors.clone(),
    })
}

/// Closes the Board window when the board it shows is deleted from the library.
pub fn clear_active_board_if(app: &AppHandle, deleted_id: &str) {
    let Some(host) = state(app) else {
        return;
    };
    let _ = app.emit_to(LABEL_BOARD, "whiteboard-board-deleted", deleted_id);
    let plan = host.inner.lock().ok().and_then(|mut inner| {
        (inner.active_board_id.as_deref() == Some(deleted_id)).then(|| {
            inner.active_board_id = None;
            inner.workspace.close_board()
        })
    });
    // The plan also reaches the page as a state event with its board hidden.
    if let Some(plan) = plan {
        apply_plan(app, plan);
    }
}

/// The process behind a page ended. Without this the window stays blank or shows an error, and an overlay keeps taking
/// every click. The marks lived only in that page, so they are gone. Runs on the main thread.
pub fn page_crashed(webview: &tauri::Webview) {
    let (app, label) = (webview.app_handle(), webview.label());
    crate::journal::event("engine", &[("window", crate::journal::page::window(label).into())]);
    if let Some(id) = overlay_display_id(label) {
        let _ = mutate_and_apply(app, |ws| ws.on_overlay_lost(&DisplayId::new(id)));
    } else if label == LABEL_BOARD {
        let _ = set_stroke_active(app, None);
    }
    let crash = Instant::now();
    let wait = state(app)
        .and_then(|host| host.inner.lock().ok().map(|mut inner| inner.reloads.crashed(label, crash)))
        .unwrap_or_default();
    if wait.is_zero() {
        let _ = webview.reload();
        return;
    }
    let (handle, label) = (app.clone(), label.to_owned());
    thread::spawn(move || {
        thread::sleep(wait);
        let app = handle.clone();
        // On the main thread, where windows close, so the window cannot be replaced between the check and the reload.
        let _ = handle.run_on_main_thread(move || {
            let current = state(&app).is_some_and(|host| {
                !host.stopping.load(Ordering::SeqCst)
                    && host.inner.lock().is_ok_and(|inner| inner.reloads.is_current(&label, crash))
            });
            if let Some(win) = current.then(|| app.get_webview_window(&label)).flatten() {
                let _ = win.reload();
            }
        });
    });
}

fn require_uncovered(app: &AppHandle) -> Result<(), &'static str> {
    let covered = state(app).is_some_and(|host| host.covered.load(Ordering::SeqCst));
    if covered { Err(HIDDEN) } else { Ok(()) }
}

/// Starts or raises Screen annotation on the monitor under the pointer.
pub fn start_screen(app: &AppHandle) -> Result<Snapshot, &'static str> {
    require_uncovered(app)?;
    let (displays, pointer) = query_displays_and_pointer_sync(app);
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let plan = {
        let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        let _ = inner.workspace.on_displays_changed(displays);
        inner.workspace.start_screen(pointer)
    };
    apply_plan(app, plan);
    snapshot(app)
}

/// Opens or raises the movable infinite Board window (floating or expanded), optionally selecting `board_id`.
pub fn open_board(app: &AppHandle, floating: bool, board_id: Option<String>) -> Result<Snapshot, &'static str> {
    if let Some(ref id) = board_id {
        if !super::storage::is_valid_opaque_id(id) {
            return Err("whiteboardInvalidId");
        }
    }
    require_uncovered(app)?;
    let (displays, pointer) = query_displays_and_pointer_sync(app);
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let plan = {
        let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        if let Some(id) = board_id {
            inner.active_board_id = Some(id);
        }
        let _ = inner.workspace.on_displays_changed(displays);
        let preferred = pointer
            .and_then(|pt| super::display::display_at_point(&inner.workspace.displays(), pt).map(|d| d.id.clone()));
        inner.workspace.open_board(preferred, floating)
    };
    apply_plan(app, plan);
    snapshot(app)
}

/// Routes a Screen capture request from the Controls strip directly to the active display's overlay webview.
pub fn request_screen_capture(app: &AppHandle, scope: &str) -> Result<(), &'static str> {
    if !matches!(scope, "whole" | "current" | "select") {
        return Err("badRequest");
    }
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let active_display = {
        let inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        if inner.workspace.state() != WorkspaceState::Active {
            return Err("whiteboardNotActive");
        }
        inner.workspace.active_display().cloned().ok_or("whiteboardNotActive")?
    };
    let label = overlay_label(&active_display);
    let _ = app.emit_to(&label, SCREEN_CAPTURE_EVENT, serde_json::json!({ "scope": scope }));
    Ok(())
}

/// Routes a Screen toolbar command between the unified bar and the active overlay.
pub fn request_screen_action(app: &AppHandle, action: &str) -> Result<(), &'static str> {
    if let Some((command @ ("captureStart" | "captureEnd"), id)) = action.split_once(':') {
        let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
        let start = command == "captureStart";
        let plan = {
            let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
            if start && host.covered.load(Ordering::SeqCst) {
                return Err("whiteboardNotActive");
            }
            inner.workspace.set_capturing(&DisplayId::new(id), start).ok_or("whiteboardNotActive")?
        };
        apply_plan_sync(app, plan);
        return Ok(());
    }
    if action == "clear" {
        return clear_screen(app);
    }
    if action == "moveBar" {
        let bar = app.get_webview_window(LABEL_CONTROLS).ok_or("whiteboardNotActive")?;
        let dragged = bar.clone();
        return platform::with_native(&bar, move |native| {
            if !dragged.state::<platform::System>().whiteboard_host.drag_controls(native) {
                let _ = dragged.start_dragging();
            }
        });
    }
    // Asked with the camera open, before the person chooses an area. The page explains the permission.
    if action == "captureAccess" {
        return screen_allowed(app);
    }
    let valid_tool = action.strip_prefix("tool:").is_some_and(|tool| {
        matches!(
            tool,
            "select"
                | "pen"
                | "pencil"
                | "highlight"
                | "tape"
                | "eraser"
                | "shape"
                | "arrow"
                | "text"
                | "note"
                | "elements"
                | "image"
                | "laser"
                | "focus"
        )
    });
    if !valid_tool
        && !matches!(
            action,
            "undo"
                | "redo"
                | "narrate"
                | "keys"
                | "more"
                | "revealActiveTool"
                | "toggleMoreMenu"
                | "toggleCaptureMenu"
        )
    {
        return Err("badRequest");
    }
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let active_display = {
        let inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        if inner.workspace.state() != WorkspaceState::Active {
            return Err("whiteboardNotActive");
        }
        inner.workspace.active_display().cloned().ok_or("whiteboardNotActive")?
    };
    let payload = serde_json::json!({ "action": action });
    if matches!(action, "toggleMoreMenu" | "toggleCaptureMenu") {
        let _ = app.emit_to(LABEL_CONTROLS, SCREEN_ACTION_EVENT, &payload);
    } else {
        let label = overlay_label(&active_display);
        let _ = app.emit_to(&label, SCREEN_ACTION_EVENT, &payload);
    }
    Ok(())
}

/// Clears the marks of the active display at once. The page that holds them does it as one step of its history, and the
/// bar offers to undo it, so nothing is asked first.
fn clear_screen(app: &AppHandle) -> Result<(), &'static str> {
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let display = {
        let inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        if inner.workspace.state() != WorkspaceState::Active || !inner.workspace.active_display_has_marks() {
            return Ok(());
        }
        inner.workspace.active_display().cloned().ok_or("whiteboardNotActive")?
    };
    let payload = serde_json::json!({ "action": "clear" });
    let _ = app.emit_to(overlay_label(&display), SCREEN_ACTION_EVENT, &payload);
    let _ = app.emit_to(LABEL_CONTROLS, SCREEN_ACTION_EVENT, &payload);
    Ok(())
}

/// Syncs active Screen overlay Undo/Redo/Narration/tool state into the unified Screen bar.
pub fn set_overlay_ui_state(
    app: &AppHandle,
    can_undo: bool,
    can_redo: bool,
    narration_active: bool,
    active_tool: Option<String>,
    last_ink: Option<String>,
) -> Result<(), &'static str> {
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let changed = {
        let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        let next = OverlayUiState {
            can_undo,
            can_redo,
            narration_active,
            active_tool: active_tool.unwrap_or_else(|| inner.overlay_ui.active_tool.clone()),
            last_ink: last_ink.unwrap_or_else(|| inner.overlay_ui.last_ink.clone()),
        };
        if inner.overlay_ui == next {
            false
        } else {
            inner.overlay_ui = next;
            true
        }
    };
    if changed {
        if let Ok(snap) = snapshot(app) {
            let _ = app.emit_to(LABEL_CONTROLS, STATE_EVENT, &snap);
        }
    }
    Ok(())
}

/// Broadcasts whether the user is currently holding `Control` to display keycap shortcut badges across bars.
pub fn set_ctrl_hints(app: &AppHandle, active: bool) -> Result<(), &'static str> {
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let labels: Vec<String> = host
        .inner
        .lock()
        .map_err(crate::journal::because("workerUnavailable"))?
        .overlay_labels
        .iter()
        .cloned()
        .collect();
    let payload = serde_json::json!({ "active": active });
    let _ = app.emit_to(LABEL_CONTROLS, CTRL_HINTS_EVENT, &payload);
    let _ = app.emit_to(LABEL_BOARD, CTRL_HINTS_EVENT, &payload);
    for label in labels {
        let _ = app.emit_to(&label, CTRL_HINTS_EVENT, &payload);
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ControlsDirection {
    Left,
    Right,
    Up,
    Down,
}

fn nudge_controls(inner: &mut Inner, plan: &HostPlan, direction: ControlsDirection) -> Option<()> {
    let id = plan.controls.display_id.as_ref()?;
    let display = inner.workspace.displays().into_iter().find(|d| d.id == *id)?;
    let mut frame = controls_frame_on_display(inner, &display);
    match direction {
        ControlsDirection::Left => frame.x -= 12.0,
        ControlsDirection::Right => frame.x += 12.0,
        ControlsDirection::Up => frame.y -= 12.0,
        ControlsDirection::Down => frame.y += 12.0,
    }
    let frame = frame.clamp_within(display.visible_frame, frame.width, frame.height);
    inner.controls_positions.insert(id.clone(), Point::new(frame.x, frame.y));
    Some(())
}

/// Keyboard nudges preserve the live size even if a submenu resized since the last snapshot.
pub fn resize_controls(
    app: &AppHandle,
    width: f64,
    height: f64,
    direction: Option<ControlsDirection>,
    anchors: Option<BTreeMap<String, f64>>,
) -> Result<(), &'static str> {
    let anchors_fit = anchors.as_ref().is_none_or(|all| all.len() <= CONTROLS_MAX_ANCHORS && all.values().all(|x| x.is_finite()));
    if !(width.is_finite() && height.is_finite() && anchors_fit) {
        return Err("badRequest");
    }
    let w = width.clamp(CONTROLS_MIN_WIDTH, CONTROLS_MAX_WIDTH).round();
    let h = height.clamp(CONTROLS_HEIGHT, CONTROLS_MAX_HEIGHT).round();
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let plan = {
        let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        let plan = inner.workspace.plan(false, None);
        if let Some(direction) = direction {
            if !plan.controls.visible || nudge_controls(&mut inner, &plan, direction).is_none() {
                return Ok(());
            }
        } else {
            let anchors = anchors.unwrap_or_else(|| inner.controls_anchors.clone());
            if inner.controls_size == Some((w, h)) && inner.controls_anchors == anchors {
                return Ok(());
            }
            inner.controls_size = Some((w, h));
            inner.controls_anchors = anchors;
        }
        plan
    };
    apply_plan(app, plan);
    Ok(())
}

/// Switches between Screen and Board without discarding either surface.
pub fn switch_surface(app: &AppHandle, surface: Surface) -> Result<Snapshot, &'static str> {
    let pointer = query_pointer_sync(app);
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let plan = {
        let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        inner.workspace.switch_surface(surface, pointer)
    };
    apply_plan(app, plan);
    snapshot(app)
}

pub fn toggle_board_expanded(app: &AppHandle) -> Result<Snapshot, &'static str> {
    mutate_and_apply(app, |ws| ws.toggle_board_expanded())
}

pub fn set_screen_mode(app: &AppHandle, mode: ScreenMode) -> Result<Snapshot, &'static str> {
    mutate_and_apply(app, |ws| ws.set_screen_mode(mode))
}

pub fn toggle_content_hidden(app: &AppHandle) -> Result<Snapshot, &'static str> {
    mutate_and_apply(app, |ws| ws.toggle_content_hidden())
}

pub fn toggle_toolbar_hidden(app: &AppHandle) -> Result<Snapshot, &'static str> {
    mutate_and_apply(app, |ws| ws.toggle_toolbar_hidden())
}

pub fn begin_region_selection(app: &AppHandle) -> Result<Snapshot, &'static str> {
    mutate_and_apply(app, |ws| ws.begin_region_selection())
}

pub fn confirm_region(app: &AppHandle, rect: Rect) -> Result<Snapshot, &'static str> {
    mutate_and_apply(app, |ws| ws.confirm_region(rect))
}

pub fn cancel_region_selection(app: &AppHandle) -> Result<Snapshot, &'static str> {
    mutate_and_apply(app, |ws| ws.cancel_region_selection())
}

pub fn set_scope_full(app: &AppHandle) -> Result<Snapshot, &'static str> {
    mutate_and_apply(app, |ws| ws.set_scope_full())
}

pub fn set_stroke_active(app: &AppHandle, owner: Option<StrokeOwner>) -> Result<Snapshot, &'static str> {
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let transfer = {
        let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        if let Some(owner) = owner {
            inner.workspace.begin_stroke(owner);
            None
        } else {
            let plan = inner.workspace.end_stroke();
            plan.focus_transferred_to.is_some().then_some(plan)
        }
    };
    // Locking a stroke does not change any window. Only a deferred crossing needs a new frame.
    if let Some(plan) = transfer {
        apply_plan(app, plan);
    }
    snapshot(app)
}

pub fn set_display_marks(app: &AppHandle, display_id: String, has_marks: bool) -> Result<Snapshot, &'static str> {
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let changed = {
        let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        let marks = |ws: &Workspace| (ws.any_screen_marks(), ws.active_display_has_marks());
        let previous = marks(&inner.workspace);
        inner.workspace.set_display_has_marks(&DisplayId::new(display_id), has_marks);
        previous != marks(&inner.workspace)
    };
    let snap = snapshot(app)?;
    if changed {
        let _ = app.emit_to(LABEL_CONTROLS, STATE_EVENT, &snap);
    }
    Ok(snap)
}

/// macOS gives a capture without the permission a picture of the wallpaper alone, so nothing is captured then.
fn screen_allowed(app: &AppHandle) -> Result<(), &'static str> {
    app.state::<platform::System>().meeting_screen.screen_allowed().then_some(()).ok_or("screenRecordingDenied")
}

// Window close must take the same confirmation path as Done on the strip.
fn request_screen_close(app: &AppHandle) {
    let Ok(snap) = snapshot(app) else {
        return;
    };
    if !snap.has_screen_marks {
        let _ = finish_screen(app);
        return;
    }
    let label = close_question_label(&snap.plan);
    if label == LABEL_CONTROLS && snap.plan.controls.toolbar_hidden {
        let _ = toggle_toolbar_hidden(app);
    }
    let _ = app.emit_to(label, SCREEN_ACTION_EVENT, serde_json::json!({ "action": "confirmFinish" }));
}

/// The window that asks before the marks go: the overlay while it takes the keyboard, or the strip in cursor mode.
fn close_question_label(plan: &HostPlan) -> String {
    plan.active_display
        .as_ref()
        .filter(|id| matches!(plan.overlays.get(*id), Some(OverlayPlan::Interactive { .. })))
        .map_or_else(|| LABEL_CONTROLS.to_owned(), overlay_label)
}

pub fn finish_screen(app: &AppHandle) -> Result<Snapshot, &'static str> {
    finish_session(app, Workspace::finish_screen)
}

pub fn finish_all(app: &AppHandle) -> Result<Snapshot, &'static str> {
    let snapshot = finish_session(app, Workspace::finish_all)?;
    // The library may already be visible behind the board and never regain focus.
    let _ = app.emit_to("main", "whiteboard-library-changed", ());
    Ok(snapshot)
}

// Each webview owns the actual drawing, media, clipboard and undo stack. End its lifetime
// even for disconnected displays, where a normal plan update cannot reach the editor.
fn finish_session(app: &AppHandle, finish: fn(&mut Workspace) -> HostPlan) -> Result<Snapshot, &'static str> {
    let handle = app.clone();
    run_on_main_sync(app, move || {
        let host = state(&handle).ok_or_else(crate::journal::missing("workerUnavailable"))?;
        let (plan, labels) = {
            let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
            inner.pending_move = None;
            inner.overlay_ui = OverlayUiState::default();
            (finish(&mut inner.workspace), std::mem::take(&mut inner.overlay_labels))
        };
        apply_plan_on_main(&handle, plan);
        let mut failed = false;
        for label in labels {
            failed |= destroy_overlay(&handle, &label).is_err();
        }
        crate::whiteboard::screen_assets::clear(&handle);
        if failed {
            return Err("workerUnavailable");
        }
        snapshot(&handle)
    }).ok_or_else(crate::journal::missing("workerUnavailable"))?
}

fn destroy_overlay(app: &AppHandle, label: &str) -> Result<(), &'static str> {
    if let Some(mut inner) = state(app).and_then(|host| host.inner.lock().ok()) {
        inner.reloads.forget(label);
    }
    if let Some(win) = app.get_webview_window(label) {
        let adapter = app.state::<platform::System>().whiteboard_host.clone();
        let _ = platform::with_native(&win, move |native| {
            let _ = adapter.restore(native);
        });
        if win.destroy().is_err() {
            let _ = win.reload();
            return Err("workerUnavailable");
        }
    }
    Ok(())
}

// Only Controls can initiate a move. A hidden editor supplies its objects, and only the
// intended receiving editor can acknowledge the commit. No marks enter app snapshots.
pub fn reassign_disconnected_display(
    app: &AppHandle,
    label: &str,
    from: String,
    to: String,
    serial: Option<u64>,
    marks: Option<String>,
) -> Result<(), &'static str> {
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let (from, to) = (DisplayId::new(from), DisplayId::new(to));
    let (tx, rx) = mpsc::sync_channel(1);
    let (serial, transfer) = {
        let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        let transfer = inner.workspace.prepare_reassignment(&from, &to).ok_or("badRequest")?;
        if let Some(serial) = serial {
            let pending = inner.pending_move.as_mut().ok_or("badRequest")?;
            return pending.accept(label, serial, &transfer, marks);
        }
        if label != LABEL_CONTROLS || marks.is_some() || inner.pending_move.is_some() || host.covered.load(Ordering::SeqCst) {
            return Err("notPermitted");
        }
        inner.move_serial += 1;
        let serial = inner.move_serial;
        inner.pending_move = Some(PendingMove { serial, transfer: transfer.clone(), reply: tx, sent: false });
        (serial, transfer)
    };
    let exchange = |display: &DisplayId, marks: Option<String>| {
        app.emit_to(overlay_label(display), "whiteboard-move", serde_json::json!({
            "transfer": serial, "move": transfer, "marks": marks,
        })).map_err(crate::journal::because("workerUnavailable"))?;
        rx.recv_timeout(Duration::from_secs(8)).map_err(crate::journal::because("workerUnavailable"))
    };
    let delivered = exchange(&from, None)
        .and_then(|marks| exchange(&to, Some(marks.ok_or("badRequest")?)));
    let handle = app.clone();
    run_on_main_sync(app, move || {
        let host = state(&handle).ok_or_else(crate::journal::missing("workerUnavailable"))?;
        let label = overlay_label(&from);
        let plan = {
            let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
            if inner.pending_move.as_ref().map(|p| p.serial) != Some(serial) {
                return Err("badRequest");
            }
            inner.pending_move = None;
            if delivered?.is_some() {
                return Err("badRequest");
            }
            let plan = inner.workspace.confirm_reassignment(&transfer).ok_or("badRequest")?;
            inner.overlay_labels.remove(&label);
            plan
        };
        let result = destroy_overlay(&handle, &label);
        apply_plan_on_main(&handle, plan);
        result
    }).ok_or_else(crate::journal::missing("workerUnavailable"))?
}

pub fn trigger_global_shortcut(app: &AppHandle) -> Result<Snapshot, &'static str> {
    require_uncovered(app)?;
    let (displays, pointer) = query_displays_and_pointer_sync(app);
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let plan = {
        let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        let _ = inner.workspace.on_displays_changed(displays);
        inner.workspace.on_global_shortcut(pointer)
    };
    apply_plan(app, plan);
    snapshot(app)
}

/// Captures a one-shot PNG of `local_rect` on the active Screen display while hiding our overlays
/// and controls strip so zero UI chrome, borders, handles, or duplicated ink appear in the desktop shot.
/// Clips strictly to the active display's frame so neighboring monitor pixels never enter the PNG.
pub fn capture_screen_rect(app: &AppHandle, local_rect: Option<Rect>) -> Result<(Vec<u8>, Rect), &'static str> {
    screen_allowed(app)?;
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let (active_display, target_local, target_global, saved_plan) = {
        let inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        let active_id = inner.workspace.active_display().cloned().ok_or("whiteboardNotActive")?;
        let display = inner
            .workspace
            .displays()
            .into_iter()
            .find(|d| d.id == active_id)
            .ok_or("whiteboardNotActive")?;
        let raw_local = local_rect.unwrap_or(Rect {
            x: 0.0,
            y: 0.0,
            width: display.frame.width,
            height: display.frame.height,
        });
        let clipped_local = clip_rect_to_bounds(raw_local, display.frame.width, display.frame.height)
            .ok_or("badRequest")?;
        let global = display.local_rect_to_global(clipped_local);
        let plan = inner.workspace.plan(false, None);
        (active_id, clipped_local, global, plan)
    };

    if !saved_plan.capturing || host.covered.load(Ordering::SeqCst) {
        return Err("whiteboardNotActive");
    }
    let mut hidden_plan = saved_plan;
    hidden_plan.capturing = false;
    hidden_plan.controls.visible = false;
    hidden_plan.board = BoardWindowPlan::Hidden;
    if let Some(entry) = hidden_plan.overlays.get_mut(&active_display) {
        *entry = OverlayPlan::Hidden;
    }
    // "Hide while sharing" sees every capture, and this one is ours. The guard ends it on every way out.
    let _own = OwnCapture::begin(app);
    // Wait synchronously for AppKit `orderOut` on the main thread before grabbing desktop pixels.
    apply_plan_sync(app, hidden_plan);
    thread::sleep(Duration::from_millis(35));

    let adapter = app.state::<platform::System>().whiteboard_host.clone();
    let result = adapter.capture_rect_png(Frame {
        x: target_global.x,
        y: target_global.y,
        width: target_global.width,
        height: target_global.height,
    });

    // Re-read the live workspace plan so any ScreenLocked/SystemWillSleep/cover change during capture is honored.
    let restore_plan = host
        .inner
        .lock()
        .ok()
        .map(|inner| inner.workspace.plan(false, None));
    if let Some(plan) = restore_plan {
        apply_plan_sync(app, plan);
    }
    let png = result?;
    Ok((png, target_local))
}

struct OwnCapture<'a>(&'a AppHandle);

impl<'a> OwnCapture<'a> {
    fn begin(app: &'a AppHandle) -> Self {
        crate::presentation::board_capture(app, true);
        Self(app)
    }
}

impl Drop for OwnCapture<'_> {
    fn drop(&mut self) {
        crate::presentation::board_capture(self.0, false);
    }
}

fn clip_rect_to_bounds(r: Rect, max_w: f64, max_h: f64) -> Option<Rect> {
    if !(r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite()) {
        return None;
    }
    let x1 = r.x.clamp(0.0, max_w);
    let y1 = r.y.clamp(0.0, max_h);
    let x2 = (r.x + r.width).clamp(0.0, max_w);
    let y2 = (r.y + r.height).clamp(0.0, max_h);
    let width = x2 - x1;
    let height = y2 - y1;
    (width >= 1.0 && height >= 1.0).then_some(Rect {
        x: x1,
        y: y1,
        width,
        height,
    })
}

/// Opens a native Save dialog and writes `bytes` to the user-chosen file path.
/// Returns `Ok(true)` if saved, `Ok(false)` if the user canceled.
pub fn save_bytes_with_dialog(
    app: &AppHandle,
    suggested_name: &str,
    filter_name: &str,
    extension: &str,
    bytes: &[u8],
) -> Result<bool, &'static str> {
    use tauri_plugin_dialog::DialogExt;
    let safe_name: String = suggested_name
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | '\0' | ':'))
        .take(120)
        .collect();
    let file_name = if safe_name.trim().is_empty() {
        format!("whiteboard.{extension}")
    } else if safe_name.ends_with(&format!(".{extension}")) {
        safe_name
    } else {
        format!("{safe_name}.{extension}")
    };
    let dialog = app.dialog().file().set_file_name(&file_name).add_filter(filter_name, &[extension]);
    let chosen = platform::over_its_window(app, dialog).blocking_save_file();
    let Some(path) = chosen.and_then(|p| p.into_path().ok()) else {
        return Ok(false);
    };
    write_export_atomic(&path, bytes)?;
    Ok(true)
}

fn write_export_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<(), &'static str> {
    use std::io::Write;
    replace_export(path, |file| file.write_all(bytes))
}

/// Writes beside `path` and renames. Only where no file can be created there does it write in place, since that empties
/// an earlier export before the new one is safe.
fn replace_export(
    path: &std::path::Path,
    write: impl Fn(&mut std::fs::File) -> std::io::Result<()>,
) -> Result<(), &'static str> {
    const FAILED: &str = "whiteboardStorageFailed";
    if let Some(parent) = path.parent() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = parent.join(format!(".lw-export-{}-{stamp}.tmp", std::process::id()));
        if let Ok(mut file) = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            let written = write(&mut file).and_then(|()| file.sync_all()).and_then(|()| std::fs::rename(&tmp, path));
            return written.map_err(|_| {
                let _ = std::fs::remove_file(&tmp);
                FAILED
            });
        }
    }
    std::fs::File::create(path).and_then(|mut file| write(&mut file)).map_err(|_| FAILED)
}

fn mutate_and_apply(
    app: &AppHandle,
    change: impl FnOnce(&mut Workspace) -> HostPlan,
) -> Result<Snapshot, &'static str> {
    let host = state(app).ok_or_else(crate::journal::missing("workerUnavailable"))?;
    let plan = {
        let mut inner = host.inner.lock().map_err(crate::journal::because("workerUnavailable"))?;
        change(&mut inner.workspace)
    };
    apply_plan(app, plan);
    snapshot(app)
}

fn handle_host_event(app: &AppHandle, event: HostEvent) {
    let Some(host) = state(app) else {
        return;
    };
    let plan = match event {
        HostEvent::DisplaysChanged => {
            let displays = query_displays_sync(app);
            let Ok(mut inner) = host.inner.lock() else {
                return;
            };
            inner.workspace.on_displays_changed(displays)
        }
        HostEvent::SystemWillSleep => {
            if let Ok(slot) = host.store.lock() {
                if let Some(store) = slot.as_ref() {
                    store.lock_in_memory();
                }
            }
            let Ok(mut inner) = host.inner.lock() else {
                return;
            };
            inner.workspace.suspend(SuspendReason::SystemSleep)
        }
        HostEvent::ScreenLocked => {
            if let Ok(slot) = host.store.lock() {
                if let Some(store) = slot.as_ref() {
                    store.lock_in_memory();
                }
            }
            let Ok(mut inner) = host.inner.lock() else {
                return;
            };
            inner.workspace.suspend(SuspendReason::SystemLock)
        }
    };
    apply_plan(app, plan);
}

fn ensure_pointer_watch(app: &AppHandle) {
    let Some(host) = state(app) else {
        return;
    };
    {
        let Ok(mut inner) = host.inner.lock() else {
            return;
        };
        if inner.pointer_watch_running || !inner.follows_pointer() {
            return;
        }
        inner.pointer_watch_running = true;
    }
    let handle = app.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(POINTER_POLL);
            let Some(host) = state(&handle) else {
                break;
            };
            let stopping = host.stopping.load(Ordering::SeqCst);
            let should_continue = {
                let Ok(mut inner) = host.inner.lock() else {
                    break;
                };
                let active = !stopping && inner.follows_pointer();
                if !active {
                    inner.pointer_watch_running = false;
                }
                active
            };
            if !should_continue {
                break;
            }
            if let Some(pointer) = query_pointer_sync(&handle) {
                let changed = host.inner.lock().ok().and_then(|mut inner| {
                    let before = inner.workspace.active_display().cloned();
                    let plan = inner.workspace.on_pointer_moved(pointer);
                    (plan.active_display != before).then_some(plan)
                });
                if let Some(plan) = changed {
                    apply_plan(&handle, plan);
                }
            }
        }
    });
}

fn run_on_main_sync<T: Send + 'static>(
    app: &AppHandle,
    job: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    if app.state::<platform::System>().whiteboard_host.is_main_thread() {
        return Some(job());
    }
    let (tx, rx) = mpsc::channel();
    if app
        .run_on_main_thread(move || {
            let _ = tx.send(job());
        })
        .is_err()
    {
        return None;
    }
    rx.recv_timeout(MAIN_THREAD_WAIT).ok()
}

fn query_displays_sync(app: &AppHandle) -> Vec<DisplayInfo> {
    query_displays_and_pointer_sync(app).0
}

fn query_pointer_sync(app: &AppHandle) -> Option<Point> {
    let handle = app.clone();
    run_on_main_sync(app, move || {
        handle
            .state::<platform::System>()
            .whiteboard_host
            .pointer_location()
            .map(|p| Point::new(p.x, p.y))
    })
    .flatten()
}

fn query_displays_and_pointer_sync(app: &AppHandle) -> (Vec<DisplayInfo>, Option<Point>) {
    let handle = app.clone();
    run_on_main_sync(app, move || {
        let adapter = &handle.state::<platform::System>().whiteboard_host;
        let displays = adapter.displays().into_iter().map(to_display_info).collect();
        let pointer = adapter.pointer_location().map(|p| Point::new(p.x, p.y));
        (displays, pointer)
    })
    .unwrap_or_default()
}

fn apply_plan(app: &AppHandle, plan: HostPlan) {
    if app.state::<platform::System>().whiteboard_host.is_main_thread() {
        apply_plan_on_main(app, plan);
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || apply_plan_on_main(&handle, plan));
}

fn apply_plan_sync(app: &AppHandle, plan: HostPlan) {
    let handle = app.clone();
    let _ = run_on_main_sync(app, move || apply_plan_on_main(&handle, plan));
}

fn apply_plan_on_main(app: &AppHandle, mut plan: HostPlan) {
    let Some(host) = state(app) else {
        return;
    };
    let covered = host.covered.load(Ordering::SeqCst);
    let adapter = app.state::<platform::System>().whiteboard_host.clone();
    // Before the windows change, so the pages read the keys that hold from now on.
    sync_screen_shortcuts(app, host, !covered && plan.workspace_state == WorkspaceState::Active && plan.active_surface == Surface::Screen);
    if covered {
        plan.hide_windows();
    }

    // Before a surface takes the keyboard, note the app to give it back to.
    if plan.takes_keyboard() {
        adapter.remember_previous_app();
    }

    // Only the native input frame expands. The webview snapshot keeps the original
    // visibility and region so the camera can composite exactly the visible marks.
    if plan.capturing {
        if let Some(id) = plan.active_display.as_ref() {
            if let Some(display) = host.inner.lock().ok().and_then(|inner| inner.workspace.displays().into_iter().find(|d| d.id == *id)) {
                plan.overlays.insert(id.clone(), OverlayPlan::Interactive {
                    frame: display.frame,
                    local_offset: Point::new(0.0, 0.0),
                    show_border: false,
                    selecting_region: false,
                    is_region: false,
                });
            }
        }
    }

    // A newly selected fallback monitor can lack an editor after unplugging the
    // only monitor used for drawing. Prepare its hidden window before offering recovery.
    if plan.workspace_state == WorkspaceState::Active && plan.active_surface == Surface::Screen {
        if let Some(id) = plan.active_display.as_ref() {
            if matches!(plan.overlays.get(id), Some(OverlayPlan::Hidden)) {
                let frame = host.inner.lock().ok().and_then(|inner| {
                    inner.workspace.displays().into_iter().find(|d| d.id == *id).map(|d| d.frame)
                });
                if let Some(frame) = frame {
                    ensure_overlay_window(app, &overlay_label(id), frame);
                }
            }
        }
    }

    // 1. Overlays per connected display.
    let active_overlay_labels: HashSet<String> = plan
        .overlays
        .keys()
        .map(overlay_label)
        .collect();

    for (display_id, overlay_plan) in &plan.overlays {
        let label = overlay_label(display_id);
        match overlay_plan {
            OverlayPlan::Hidden => {
                if let Some(win) = app.get_webview_window(&label) {
                    let adapter = adapter.clone();
                    let _ = platform::with_native(&win, move |native| {
                        let _ = adapter.configure_overlay(
                            native,
                            Frame { x: 0.0, y: 0.0, width: 1.0, height: 1.0 },
                            OverlayInputMode::Hidden,
                        );
                    });
                }
            }
            OverlayPlan::PassThrough { frame } => {
                if let Some(win) = ensure_overlay_window(app, &label, *frame) {
                    let adapter = adapter.clone();
                    let frame = to_frame(*frame);
                    let _ = platform::with_native(&win, move |native| {
                        let _ = adapter.configure_overlay(native, frame, OverlayInputMode::PassThrough);
                    });
                }
            }
            OverlayPlan::Interactive { frame, .. } => {
                if let Some(win) = ensure_overlay_window(app, &label, *frame) {
                    let adapter = adapter.clone();
                    let frame = to_frame(*frame);
                    let _ = platform::with_native(&win, move |native| {
                        let _ = adapter.configure_overlay(native, frame, OverlayInputMode::Interactive);
                    });
                }
            }
        }
    }

    // Hide any stale overlay windows belonging to disconnected monitors without destroying their in-memory marks.
    let stale_labels: Vec<String> = host
        .inner
        .lock()
        .ok()
        .map(|inner| {
            inner
                .overlay_labels
                .iter()
                .filter(|label| !active_overlay_labels.contains(*label))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    for label in stale_labels {
        if let Some(win) = app.get_webview_window(&label) {
            let adapter = adapter.clone();
            let _ = platform::with_native(&win, move |native| {
                let _ = adapter.configure_overlay(
                    native,
                    Frame { x: 0.0, y: 0.0, width: 1.0, height: 1.0 },
                    OverlayInputMode::Hidden,
                );
            });
        }
    }

    // 2. Movable / expandable Board window.
    match &plan.board {
        BoardWindowPlan::Visible { frame, focused, .. } => {
            if let Some(win) = ensure_board_window(app, *frame) {
                let adapter = adapter.clone();
                let target = to_frame(*frame);
                let focus = *focused;
                let _ = platform::with_native(&win, move |native| {
                    let _ = adapter.configure_board(native, target, true, focus);
                });
            }
        }
        BoardWindowPlan::Hidden => {
            if let Some(win) = app.get_webview_window(LABEL_BOARD) {
                let adapter = adapter.clone();
                let _ = platform::with_native(&win, move |native| {
                    let _ = adapter.configure_board(
                        native,
                        Frame { x: 0.0, y: 0.0, width: 1.0, height: 1.0 },
                        false,
                        false,
                    );
                });
            }
        }
    }

    // 3. Independent Controls strip.
    if plan.controls.visible {
        if let Some(frame) = controls_frame(host, &plan) {
            if let Some(win) = ensure_controls_window(app, frame) {
                if let Ok(mut inner) = host.inner.lock() {
                    let at = Point::new(frame.x, frame.y);
                    if !inner.controls_applied.contains(&at) {
                        inner.controls_applied.push(at);
                    }
                }
                let adapter = adapter.clone();
                let target = to_frame(frame);
                let _ = platform::with_native(&win, move |native| {
                    let _ = adapter.configure_controls(native, target, true);
                });
            }
        }
    } else if let Some(win) = app.get_webview_window(LABEL_CONTROLS) {
        let adapter = adapter.clone();
        let _ = platform::with_native(&win, move |native| {
            let _ = adapter.configure_controls(
                native,
                Frame { x: 0.0, y: 0.0, width: 1.0, height: 1.0 },
                false,
            );
        });
    }

    // 4. Return focus when interacting with apps, suspending or finishing.
    if plan.restore_previous_app {
        adapter.restore_previous_app();
    }
    if plan.workspace_state == WorkspaceState::Idle {
        adapter.forget_previous_app();
    }
    ensure_pointer_watch(app);

    // The transfer is a one-shot event. Never attach a stale badge to a newer focus.
    if let Ok(mut snap) = snapshot(app) {
        if snap.plan.active_display == plan.active_display {
            snap.plan.focus_transferred_to = plan.focus_transferred_to;
        }
        let _ = app.emit_to(LABEL_BOARD, STATE_EVENT, &snap);
        let _ = app.emit_to(LABEL_CONTROLS, STATE_EVENT, &snap);
        for label in active_overlay_labels {
            let _ = app.emit_to(&label, STATE_EVENT, &snap);
        }
    }
}

/// Holds the keys of Hide and Clear while a Screen session runs, and gives them back after it. One that another app has is
/// left alone: the bar then shows its button without keys.
fn sync_screen_shortcuts(app: &AppHandle, host: &Host, on: bool) {
    let Ok(mut inner) = host.inner.lock() else {
        return;
    };
    if !on {
        inner.hide_binding = Default::default();
        inner.clear_binding = Default::default();
        return;
    }
    let system = app.state::<platform::System>().global_shortcut.clone();
    let (hide, clear) = (screen_shortcut("h"), screen_shortcut("x"));
    if !inner.hide_binding.registered() {
        let handle = app.clone();
        let _ = inner.hide_binding.apply(system.as_ref(), platform::Purpose::HideMarks, hide, move || {
            let _ = toggle_content_hidden(&handle);
        });
    }
    if !inner.clear_binding.registered() {
        let handle = app.clone();
        let _ = inner.clear_binding.apply(system.as_ref(), platform::Purpose::ClearMarks, clear, move || {
            let _ = clear_screen(&handle);
        });
    }
}

#[derive(Clone, Copy)]
struct ControlsLayout {
    strip: Rect,
    window: Rect,
    above: bool,
}

fn controls_layout(inner: &Inner, plan: &HostPlan) -> Option<ControlsLayout> {
    let displays = inner.workspace.displays();
    let display = plan
        .controls
        .display_id
        .as_ref()
        .and_then(|id| displays.iter().find(|d| &d.id == id))
        .or_else(|| displays.iter().find(|d| d.primary))
        .or_else(|| displays.first())?;
    // Anchor the strip itself. Only the transparent host grows when menus or key hints open.
    let strip = controls_frame_on_display(inner, display);
    let above = strip.center().y > display.visible_frame.center().y;
    let room = if above { strip.bottom() - display.visible_frame.y } else { display.visible_frame.bottom() - strip.y };
    let height = inner.controls_size.map_or(CONTROLS_HEIGHT, |(_, h)| h).min(room);
    let y = if above { strip.bottom() - height } else { strip.y };
    Some(ControlsLayout { strip, window: Rect::new(strip.x, y, strip.width, height), above })
}

fn controls_frame_on_display(inner: &Inner, display: &DisplayInfo) -> Rect {
    let (cw, _) = inner.controls_size.unwrap_or((CONTROLS_DEFAULT_WIDTH, CONTROLS_HEIGHT));
    let width = cw.min(display.visible_frame.width - 16.0).max(CONTROLS_MIN_WIDTH);
    let height = CONTROLS_HEIGHT;
    let saved = inner.controls_positions.get(&display.id).copied();
    let x = saved.map_or(
        display.visible_frame.x + ((display.visible_frame.width - width) / 2.0).round(),
        |pt| pt.x,
    );
    let y = saved.map_or(display.visible_frame.y + CONTROLS_TOP_MARGIN, |pt| pt.y);
    Rect::new(x, y, width, height).clamp_within(display.visible_frame, width, height)
}

fn controls_frame(host: &Host, plan: &HostPlan) -> Option<Rect> {
    let inner = host.inner.lock().ok()?;
    controls_layout(&inner, plan).map(|c| c.window)
}

fn ensure_overlay_window(app: &AppHandle, label: &str, frame: Rect) -> Option<WebviewWindow> {
    if let Some(existing) = app.get_webview_window(label) {
        return Some(existing);
    }
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App(PAGE_OVERLAY.into()))
        // Let WebKit deliver File objects to the shared canvas drop handler.
        .disable_drag_drop_handler()
        .title("Lazy Worker")
        .inner_size(frame.width.max(1.0), frame.height.max(1.0))
        .visible(false)
        .transparent(true)
        .decorations(false)
        .resizable(false)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true);
    let win = platform::private_page(builder).build().ok()?;
    let _ = win.set_background_color(Some(Color(0, 0, 0, 0)));
    let adapter = app.state::<platform::System>().whiteboard_host.clone();
    let _ = platform::with_native(&win, move |native| {
        let _ = adapter.dress_overlay(native);
    });
    if let Some(host) = state(app) {
        if let Ok(mut inner) = host.inner.lock() {
            inner.overlay_labels.insert(label.to_owned());
        }
    }
    let close_app = app.clone();
    win.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            request_screen_close(&close_app);
        }
    });
    Some(win)
}

fn ensure_controls_window(app: &AppHandle, frame: Rect) -> Option<WebviewWindow> {
    if let Some(existing) = app.get_webview_window(LABEL_CONTROLS) {
        return Some(existing);
    }
    let builder = WebviewWindowBuilder::new(app, LABEL_CONTROLS, WebviewUrl::App(PAGE_CONTROLS.into()))
        .title("Lazy Worker")
        .inner_size(frame.width.max(1.0), frame.height.max(1.0))
        .visible(false)
        .transparent(true)
        .decorations(false)
        .resizable(false)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true);
    let win = platform::private_page(builder).build().ok()?;
    let _ = win.set_background_color(Some(Color(0, 0, 0, 0)));
    if let Some(host) = state(app) {
        let _ = win.set_content_protected(host.exposed.load(Ordering::SeqCst));
    }
    let dress_app = app.clone();
    let adapter = app.state::<platform::System>().whiteboard_host.clone();
    let _ = platform::with_native(&win, move |native| {
        if let Ok(look) = adapter.dress_controls(native) {
            if let Some(host) = state(&dress_app) {
                if let Ok(mut inner) = host.inner.lock() {
                    inner.controls_dressed = true;
                    inner.look = Some(look);
                }
            }
        }
    });
    let event_app = app.clone();
    let tracked = win.clone();
    win.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            request_screen_close(&event_app);
        }
        WindowEvent::Moved(_) => {
            let Some(host) = state(&event_app) else {
                return;
            };
            let (Ok(pos), Ok(scale)) = (tracked.inner_position(), tracked.scale_factor()) else {
                return;
            };
            let lp = event_app.state::<platform::System>().whiteboard_host.place_of_pixel(pos.x, pos.y, scale);
            let dragged = host.inner.lock().ok().and_then(|mut inner| inner.record_controls_drag(Point::new(lp.x, lp.y)));
            if let (Some(display), Ok(snap)) = (dragged, snapshot(&event_app)) {
                let _ = event_app.emit_to(LABEL_CONTROLS, STATE_EVENT, &snap);
                let _ = event_app.emit_to(overlay_label(&display), STATE_EVENT, &snap);
            }
        }
        _ => {}
    });
    Some(win)
}

fn ensure_board_window(app: &AppHandle, frame: Rect) -> Option<WebviewWindow> {
    if let Some(existing) = app.get_webview_window(LABEL_BOARD) {
        return Some(existing);
    }
    let win = WebviewWindowBuilder::new(app, LABEL_BOARD, WebviewUrl::App(PAGE_BOARD.into()))
        // Let WebKit deliver File objects to the shared canvas drop handler.
        .disable_drag_drop_handler()
        .title("Lazy Worker")
        .inner_size(frame.width.max(440.0), frame.height.max(320.0))
        .min_inner_size(440.0, 320.0)
        .visible(false)
        .transparent(true)
        .decorations(false)
        .resizable(true)
        .skip_taskbar(true)
        .always_on_top(true)
        .build()
        .ok()?;
    let _ = win.set_background_color(Some(Color(0, 0, 0, 0)));
    let dress_app = app.clone();
    let adapter = app.state::<platform::System>().whiteboard_host.clone();
    let _ = platform::with_native(&win, move |native| {
        if let Ok(look) = adapter.dress_board(native) {
            if let Some(host) = state(&dress_app) {
                if let Ok(mut inner) = host.inner.lock() {
                    inner.board_dressed = true;
                    inner.look = Some(look);
                }
            }
        }
    });

    let event_app = app.clone();
    let tracked = win.clone();
    win.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = event_app.emit_to(LABEL_BOARD, "whiteboard-board-close-request", ());
        }
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
            let Some(host) = state(&event_app) else {
                return;
            };
            // The frame is read live, so an event of an earlier size cannot overwrite what the person left.
            let should_record = host.inner.lock().ok().is_some_and(|inner| {
                matches!(inner.workspace.board_presentation(), super::session::BoardPresentation::Floating { .. })
            });
            if !should_record {
                return;
            }
            let (Ok(pos), Ok(size), Ok(scale)) = (
                tracked.inner_position(),
                tracked.inner_size(),
                tracked.scale_factor(),
            ) else {
                return;
            };
            let lp = event_app.state::<platform::System>().whiteboard_host.place_of_pixel(pos.x, pos.y, scale);
            let ls = size.to_logical::<f64>(scale);
            let rect = Rect::new(lp.x, lp.y, ls.width, ls.height);
            let moved_display_plan = host.inner.lock().ok().and_then(|mut inner| {
                let before = inner.workspace.active_display().cloned();
                let plan = inner.workspace.set_floating_board_frame(rect);
                (plan.active_display != before).then_some(plan)
            });
            if let Some(plan) = moved_display_plan {
                apply_plan(&event_app, plan);
            }
        }
        _ => {}
    });

    Some(win)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_keeps_crashing_reloads_more_and_more_slowly() {
        let mut reloads = Reloads::default();
        let mut now = Instant::now();
        for seconds in [0, 1, 2, 4, 8, 8] {
            let wait = reloads.crashed(LABEL_BOARD, now);
            assert_eq!(wait, Duration::from_secs(seconds));
            now += wait + Duration::from_millis(200);
        }
        // Another page has a count of its own, and a page that lasted starts over.
        assert_eq!(reloads.crashed(LABEL_CONTROLS, now), Duration::ZERO);
        assert_eq!(reloads.crashed(LABEL_BOARD, now + RELOAD_STABLE), Duration::ZERO);
    }

    #[test]
    fn a_reload_that_waits_is_dropped_after_a_newer_crash_or_a_closed_window() {
        let mut reloads = Reloads::default();
        let first = Instant::now();
        let second = first + Duration::from_secs(1);
        reloads.crashed(LABEL_BOARD, first);
        assert!(reloads.is_current(LABEL_BOARD, first));
        reloads.crashed(LABEL_BOARD, second);
        assert!(!reloads.is_current(LABEL_BOARD, first));
        assert!(reloads.is_current(LABEL_BOARD, second));
        reloads.forget(LABEL_BOARD);
        assert!(!reloads.is_current(LABEL_BOARD, second));
    }

    #[test]
    fn controls_nudge_stays_on_the_active_display_and_reverses_at_the_edge() {
        let display = DisplayInfo {
            id: DisplayId::new("left"),
            name: "Left".into(),
            frame: Rect::new(-1200., -100., 1200., 900.),
            visible_frame: Rect::new(-1200., -70., 1200., 850.),
            scale: 2.,
            primary: true,
        };
        let mut inner = Inner {
            workspace: Workspace::new(vec![display.clone()]),
            controls_size: Some((900., 80.)),
            ..Inner::default()
        };
        let plan = inner.workspace.start_screen(None);
        for _ in 0..16 {
            nudge_controls(&mut inner, &plan, ControlsDirection::Left).unwrap();
            nudge_controls(&mut inner, &plan, ControlsDirection::Up).unwrap();
        }
        assert_eq!(inner.controls_positions[&display.id], Point::new(-1200., -70.));
        nudge_controls(&mut inner, &plan, ControlsDirection::Right).unwrap();
        nudge_controls(&mut inner, &plan, ControlsDirection::Down).unwrap();
        assert_eq!(controls_layout(&inner, &plan).unwrap().window, Rect::new(-1188., -58., 900., 80.));
        for y in [-70., 680., 734.] {
            inner.controls_positions.insert(display.id.clone(), Point::new(-1190., y));
            for h in [46., 72., 140., 278., 46.] {
                inner.controls_size = Some((900., h));
                let layout = controls_layout(&inner, &plan).unwrap();
                assert_eq!(layout.strip, Rect::new(-1190., y, 900., 46.));
                assert_eq!(layout.above, y > 0.);
                assert_eq!(layout.window.y, if layout.above { y + 46. - h } else { y });
                assert!(layout.window.bottom() <= display.visible_frame.bottom());
            }
        }
    }

    fn two_displays() -> Vec<DisplayInfo> {
        ["left", "right"].into_iter().zip([0., 1200.]).map(|(id, x)| DisplayInfo {
            id: DisplayId::new(id),
            name: id.into(),
            frame: Rect::new(x, 0., 1200., 900.),
            visible_frame: Rect::new(x, 30., 1200., 850.),
            scale: 2.,
            primary: x == 0.,
        }).collect()
    }

    #[test]
    fn the_strip_stays_centered_until_the_person_drags_it() {
        let mut inner = Inner { workspace: Workspace::new(two_displays()), ..Inner::default() };
        let plan = inner.workspace.start_screen(None);
        let apply = |inner: &mut Inner| {
            let window = controls_layout(inner, &plan).unwrap().window;
            inner.controls_applied.push(Point::new(window.x, window.y));
            window
        };
        let first = apply(&mut inner);
        // The event of the app's own move arrives after the move, and says nothing about the person.
        assert_eq!(inner.record_controls_drag(Point::new(first.x, first.y)), None);
        inner.controls_size = Some((900., 46.));
        assert_eq!(apply(&mut inner).x, 150.);
        // It may arrive after the next move too.
        assert_eq!(inner.record_controls_drag(Point::new(first.x, first.y)), None);

        assert_eq!(inner.record_controls_drag(Point::new(40., 200.)), Some(DisplayId::new("left")));
        // A drag that ends where the app had put the strip is a drag too.
        assert!(inner.record_controls_drag(Point::new(150., 44.)).is_some());
        inner.record_controls_drag(Point::new(40., 200.));
        inner.controls_size = Some((700., 46.));
        assert_eq!(apply(&mut inner), Rect::new(40., 200., 700., 46.));
    }

    #[test]
    fn the_pointer_is_followed_only_on_screen_with_another_display() {
        let mut inner = Inner { workspace: Workspace::new(two_displays()), ..Inner::default() };
        assert!(!inner.follows_pointer());
        inner.workspace.start_screen(None);
        assert!(inner.follows_pointer());
        inner.workspace.on_displays_changed(two_displays().into_iter().take(1).collect());
        assert!(!inner.follows_pointer(), "one display has nothing to cross to");
        inner.workspace.on_displays_changed(two_displays());
        assert!(inner.follows_pointer());
        inner.workspace.open_board(None, true);
        assert!(!inner.follows_pointer());
    }

    #[test]
    fn the_window_with_the_keyboard_asks_before_the_marks_go() {
        let mut workspace = Workspace::new(two_displays());
        assert_eq!(close_question_label(&workspace.start_screen(None)), "whiteboard-overlay-left");
        assert_eq!(close_question_label(&workspace.set_screen_mode(ScreenMode::Interact)), LABEL_CONTROLS);
    }

    #[test]
    fn an_export_that_fails_midway_keeps_the_earlier_one() {
        use std::io::Write;
        let dir = crate::test_support::temp_root().join("lw-wb-export");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("board.lwboard");
        write_export_atomic(&path, b"earlier").unwrap();
        let full = |file: &mut std::fs::File| {
            file.write_all(b"half")?;
            Err(std::io::ErrorKind::StorageFull.into())
        };
        assert_eq!(replace_export(&path, full), Err("whiteboardStorageFailed"));
        assert_eq!(std::fs::read(&path).unwrap(), b"earlier");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file stays");
        write_export_atomic(&path, b"later").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"later");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_the_source_then_the_destination_can_complete_the_current_move() {
        let transfer = Reassignment {
            from_display: DisplayId::new("left"),
            to_display: DisplayId::new("right"),
            transform: crate::whiteboard::display::AspectFitTransform::between((1920., 1080.), (1512., 982.)).unwrap(),
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let mut pending = PendingMove { serial: 4, transfer: transfer.clone(), reply: tx, sent: false };
        let left = overlay_label(&transfer.from_display);
        let right = overlay_label(&transfer.to_display);
        let marks = Some(r#"[{"id":"a","type":"pen","points":[[1,2],[3,4]]}]"#.to_owned());
        assert!(pending.accept(&right, 4, &transfer, None).is_err());
        assert!(pending.accept(&left, 3, &transfer, marks.clone()).is_err());
        assert!(pending.accept(LABEL_CONTROLS, 4, &transfer, marks.clone()).is_err());
        pending.accept(&left, 4, &transfer, marks.clone()).unwrap();
        assert_eq!(rx.try_recv().unwrap(), marks);
        assert!(pending.accept(&left, 4, &transfer, None).is_err());
        pending.accept(&right, 4, &transfer, None).unwrap();
        assert_eq!(rx.try_recv().unwrap(), None);
    }

    #[test]
    fn whiteboard_window_labels_are_strictly_validated() {
        assert!(is_whiteboard_label(LABEL_BOARD));
        assert!(is_whiteboard_label(LABEL_CONTROLS));
        assert_eq!(overlay_display_id("whiteboard-overlay-display-1"), Some("display-1"));
        assert_eq!(overlay_display_id("whiteboard-overlay-"), None);
        assert_eq!(overlay_display_id("whiteboard-overlay-../etc"), None);
        assert!(!is_whiteboard_label("main"));
        assert!(!is_whiteboard_label("meeting-floating"));
    }
}
