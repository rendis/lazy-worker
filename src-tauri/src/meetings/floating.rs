//! The floating window of a recording (stage S4): a small window over the call that shows the live transcript, the
//! running summary, or both, and the controls of the recording.
//!
//! - It is a Tauri window of its own, `meeting-floating`, with its page `floating.html` (not the panel's page), so it
//!   shows meeting content only here and in the panel. It is made through the rules of `reveal` (hidden, `created`
//!   before it is built) and shows through `reveal::present`, which never takes focus.
//! - Everything that keeps the page from leaving a trace is in `OPTIONS` and in the adapter of `platform::FloatingWindow`:
//!   the web view has no persistent store (`incognito`), the system never saves the window for restoring, its title is
//!   the fixed `TITLE`, it takes focus only while editing notes and floats on every Space. While "hide if the screen is recorded" is on it
//!   also asks the system to leave it out of captures (`protect`), as an extra layer only: Apple calls that legacy and
//!   ScreenCaptureKit may ignore it, so the real protection is `cover`, which hides the window on the capture signal. A test pins `OPTIONS` (`p7-webview/RESULTS.md`).
//! - The window opens when a recording starts and closes `END_SHOW` after it ends, where and as big as the person left
//!   it (`meeting-window.json`: only geometry, never content). "Ocultar" hides it while the recording goes on, and the
//!   menu bar item brings it back. A capture of the screen hides it (`cover`, driven by `presentation`).
//! - Content reaches it as events (`meeting-transcript`, `meeting-summary`) and one read (`live`). A window that
//!   controls another device never gets either: those requests are Local-only.

use super::{
    vault::Segment,
    Recording,
};
use crate::{
    platform::{self, Look, Native},
    reveal, Controller,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{
    window::Color, AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Theme, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};

use tokio::sync::oneshot;

pub const LABEL: &str = "meeting-floating";
pub const PREVIEW: &str = "meeting-preview";
const FAILED: &str = "meetingWindowFailed";
const PREVIEW_TIMEOUT: Duration = Duration::from_secs(6);
const ACTION_TIMEOUT: Duration = Duration::from_secs(2);
const PAGE: &str = "floating.html";
/// The title of the window. It never holds content: the system shows it in Mission Control and window lists.
pub const TITLE: &str = "Lazy Worker";
const FILE: &str = "meeting-window.json";
/// The event that tells the page which material it got.
const EVENT: &str = "meeting-window";
/// How long the window stays after the recording ends, for "Reunión guardada" and "Ver reunión". The page fades it out
/// during the last part of this time (`float-leave` in `floating.css`).
const END_SHOW: Duration = Duration::from_secs(3);
/// After "Abrir", the panel needs this long to take the focus, before the window may come back when the panel loses it.
const APP_GRACE: Duration = Duration::from_millis(2500);
/// How long the window must stay where it is before it is saved and snapped.
const SETTLE: Duration = Duration::from_millis(400);
/// A corner closer than this many points pulls the window in, and the margin it keeps from the edges.
/// The pill grows to this while its menu is open, so the menu fits in the window, and shrinks back when it closes.
const MENU: Dims = Dims { width: 300.0, height: 440.0 };
/// The panel never shows less glass than this, so its words keep a ground to read on.
const LEAST_GLASS: u8 = 20;
const SNAP: f64 = 48.0;
const MARGIN: f64 = 14.0;

/// What the window is made with. `incognito` keeps the web view off the disk, and the rest keeps it out of the way.
/// The system never saves it for restoring (`restorable = false` in the adapter).
#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub incognito: bool,
    pub focusable: bool,
    pub always_on_top: bool,
    pub all_workspaces: bool,
    pub decorations: bool,
    pub resizable: bool,
    pub transparent: bool,
    pub skip_taskbar: bool,
    pub title: &'static str,
}

pub const OPTIONS: Options = Options {
    incognito: true,
    focusable: false,
    always_on_top: true,
    all_workspaces: true,
    decorations: false,
    resizable: true,
    transparent: true,
    skip_taskbar: true,
    title: TITLE,
};

/// The three sizes of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Size {
    /// Tall enough to read both columns.
    #[default]
    Expanded,
    /// The last five turns.
    Compact,
    /// A pill: the red dot, the timer and a small waveform.
    Minimal,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
struct Dims {
    width: f64,
    height: f64,
}

/// A shape of the window, which keeps its own dimensions: the expanded size is wide with both columns and narrow with
/// one, so choosing Text or Summary narrows the window and Both widens it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Wide,
    Compact,
    Minimal,
}

impl Slot {
    fn of(size: Size) -> Self {
        match size {
            Size::Expanded => Self::Wide,
            Size::Compact => Self::Compact,
            Size::Minimal => Self::Minimal,
        }
    }

    fn standard(self) -> Dims {
        match self {
            Self::Wide => Dims { width: 660.0, height: 420.0 },
            Self::Compact => Dims { width: 340.0, height: 400.0 },
            Self::Minimal => Dims { width: 200.0, height: 46.0 },
        }
    }

    /// The least the window can be so its controls and words keep their lines.
    fn least(self) -> Dims {
        match self {
            Self::Wide => Dims { width: 500.0, height: 280.0 },
            Self::Compact => Dims { width: 280.0, height: 220.0 },
            // The pill's bar at its widest (floating.css): 17 of padding, the dot and an "1:59:59" timer (69), the
            // indicator (28) and its three buttons (76). Its one row is 46 high.
            Self::Minimal => Dims { width: 192.0, height: 46.0 },
        }
    }
}

/// The part of a screen where a window may sit, in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// What is kept between recordings: where the window was, its size, and how big each size was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
struct Saved {
    x: Option<f64>,
    y: Option<f64>,
    size: Size,
    expanded: Option<Dims>,
    compact: Option<Dims>,
    minimal: Option<Dims>,
    /// How much of its glass the panel shows, in percent (the slider of the menu). Only this window's own look.
    glass: Option<u8>,
}

impl Saved {
    fn read(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
    }

    fn dims(&self, slot: Slot) -> Option<Dims> {
        match slot {
            Slot::Wide => self.expanded,
            Slot::Compact => self.compact,
            Slot::Minimal => self.minimal,
        }
    }

    fn set_dims(&mut self, slot: Slot, dims: Dims) {
        match slot {
            Slot::Wide => self.expanded = Some(dims),
            Slot::Compact => self.compact = Some(dims),
            Slot::Minimal => self.minimal = Some(dims),
        }
    }
}

/// Writes the geometry through the private file helper of the platform: mode 0600, no content in it.
fn write(path: &Path, saved: &Saved) {
    let Ok(data) = serde_json::to_vec(saved) else { return };
    if let Ok(mut file) = platform::open_private(path, false) {
        let _ = file.set_len(0);
        let _ = file.write_all(&data);
    }
}

/// The saved dimensions of a shape, between its least and the screen.
fn fit(slot: Slot, saved: Option<Dims>, area: Area) -> Dims {
    let wanted = saved.unwrap_or_else(|| slot.standard());
    let least = slot.least();
    Dims { width: wanted.width.min(area.width).max(least.width), height: wanted.height.min(area.height).max(least.height) }
}

/// Moves a window back inside the area, then pulls it into a corner that it is close to.
fn place(position: (f64, f64), dims: Dims, area: Area) -> (f64, f64) {
    let left = area.x + MARGIN;
    let top = area.y + MARGIN;
    let right = (area.x + area.width - dims.width - MARGIN).max(left);
    let bottom = (area.y + area.height - dims.height - MARGIN).max(top);
    let (mut x, mut y) = (position.0.clamp(area.x, (area.x + area.width - dims.width).max(area.x)), position.1.clamp(area.y, (area.y + area.height - dims.height).max(area.y)));
    let near_x = if (x - left).abs() <= (right - x).abs() { left } else { right };
    let near_y = if (y - top).abs() <= (bottom - y).abs() { top } else { bottom };
    if (x - near_x).abs() <= SNAP && (y - near_y).abs() <= SNAP {
        (x, y) = (near_x, near_y);
    }
    (x, y)
}

/// The corner of a screen where the window opens when it has never been moved: the top right.
fn first_position(dims: Dims, area: Area) -> (f64, f64) {
    ((area.x + area.width - dims.width - MARGIN).max(area.x), area.y + MARGIN + 28.0)
}

/// What the periodic check does about the window.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Open,
    Close,
    Nothing,
}

/// A window opens for a recording that the person did not hide it for, and closes `END_SHOW` after the recording ends.
fn decide(recording: Option<&str>, open: bool, hidden_for: Option<&str>, ended_for: Option<Duration>) -> Step {
    match (recording, open) {
        (Some(id), false) if hidden_for != Some(id) => Step::Open,
        (None, true) if ended_for.is_some_and(|ended| ended >= END_SHOW) => Step::Close,
        _ => Step::Nothing,
    }
}

/// What the page shows about its own window.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub look: Option<Look>,
    pub size: Size,
    /// The glass of the panel, in percent.
    pub opacity: u8,
    /// The pill is grown for its menu.
    pub menu: bool,
}

struct Inner {
    /// The last notes draft may arrive just after Stop in the main window, during END_SHOW.
    notes_for: Option<String>,
    hidden_for: Option<String>,
    /// The window went away because the person went to the app ("Abrir"). It comes back when they leave the app view.
    for_app: Option<Instant>,
    ended_since: Option<Instant>,
    look: Option<Look>,
    size: Size,
    /// The menu of the pill is open: the window is grown for it, from this place.
    menu: Option<(f64, f64)>,
    saved: Saved,
    covered: bool,
    protected: bool,
}

impl Default for Inner {
    fn default() -> Self {
        Self { notes_for: None, hidden_for: None, for_app: None, ended_since: None, look: None, size: Size::default(), menu: None, saved: Saved::default(), covered: false, protected: true }
    }
}

impl Inner {
    /// What belongs to one window only: a new window starts without it, and a closed one leaves none of it behind (a
    /// menu that was open when the window went would keep the next pill "grown" and its old place).
    fn forget_window(&mut self) {
        self.look = None;
        self.covered = false;
        self.menu = None;
    }
}

/// The state of the window, kept by the app.
#[derive(Default)]
pub struct Floating {
    recording: Arc<Panel>,
    preview: Arc<Panel>,
    opening_preview: tokio::sync::Mutex<()>,
    preview_ready: Mutex<Option<oneshot::Sender<()>>>,
}

#[derive(Default)]
struct Panel {
    inner: Mutex<Inner>,
    /// Each move or resize gets a number, and only the last one of a drag settles.
    settles: AtomicU64,
}

fn panel(app: &AppHandle, label: &str) -> Arc<Panel> {
    let windows = app.state::<Arc<Floating>>();
    if label == PREVIEW { windows.preview.clone() } else { windows.recording.clone() }
}

fn state(app: &AppHandle) -> Arc<Panel> {
    panel(app, LABEL)
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL)
}

fn area(app: &AppHandle, window: Option<&WebviewWindow>) -> Area {
    let monitor = window
        .and_then(|window| window.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
        .or_else(|| app.get_webview_window("main").and_then(|main| main.current_monitor().ok().flatten()));
    match monitor {
        Some(monitor) => {
            let scale = monitor.scale_factor();
            let (position, size) = (monitor.work_area().position.to_logical::<f64>(scale), monitor.work_area().size.to_logical::<f64>(scale));
            Area { x: position.x, y: position.y, width: size.width, height: size.height }
        }
        None => Area { x: 0.0, y: 0.0, width: 1440.0, height: 900.0 },
    }
}

/// The webview may only write to the recording this panel belongs to (its notes, title, marks, and names), never an
/// arbitrary meeting.
pub fn shows(app: &AppHandle, id: &str) -> bool {
    let panel = state(app);
    let inner = panel.inner.lock().unwrap();
    inner.notes_for.as_deref() == Some(id) && inner.ended_since.is_none_or(|end| end.elapsed() < END_SHOW)
}

/// The window state that the page reads.
fn window_state(app: &AppHandle, label: &str) -> WindowState {
    let floating = panel(app, label);
    let inner = floating.inner.lock().unwrap();
    WindowState { look: inner.look, size: inner.size, opacity: inner.saved.glass.unwrap_or(100), menu: inner.menu.is_some() }
}

/// Runs `run` with the native window, on the thread that owns windows.
fn with_native(window: &WebviewWindow, run: impl FnOnce(Native) + Send + 'static) {
    let _ = platform::with_native(window, run);
}

/// Shows the window at the front, without focus, unless a capture or the person hides it.
pub fn present(app: &AppHandle) {
    let Some(window) = window(app) else { return };
    let floating = state(app);
    let hidden = {
        let inner = floating.inner.lock().unwrap();
        inner.covered || inner.hidden_for.is_some()
    };
    if hidden {
        return;
    }
    present_panel(&window);
}

/// The preview's first paint unblocks the request that opened it. Only that request shows it.
pub fn preview_ready(app: &AppHandle) {
    if let Some(ready) = app.state::<Arc<Floating>>().preview_ready.lock().unwrap().take() {
        let _ = ready.send(());
    }
}

/// Acknowledges a request only after the window thread has applied it. In particular the editor
/// can focus its text field as soon as this returns. A closed window cannot keep the caller waiting.
async fn apply(
    app: &AppHandle,
    label: &str,
    run: impl FnOnce(&dyn platform::FloatingWindow, Native) -> Result<(), &'static str> + Send + 'static,
) -> Result<(), &'static str> {
    if !matches!(label, LABEL | PREVIEW) {
        return Err("notPermitted");
    }
    let window = app.get_webview_window(label).ok_or(FAILED)?;
    let system = app.state::<platform::System>().floating_window.clone();
    let (answer, result) = oneshot::channel();
    platform::with_native(&window, move |native| {
        if !answer.is_closed() {
            let _ = answer.send(run(system.as_ref(), native));
        }
    }).map_err(|_| FAILED)?;
    match tokio::time::timeout(ACTION_TIMEOUT, result).await {
        Ok(Ok(Ok(()))) => Ok(()),
        _ => Err(FAILED),
    }
}

pub async fn edit_notes(app: &AppHandle, label: &str, editing: bool) -> Result<(), &'static str> {
    apply(app, label, move |system, native| system.edit_notes(native, editing)).await
}

/// The glass of the panel keeps a ground for its words.
fn checked_opacity(opacity: u8) -> Result<u8, &'static str> {
    (LEAST_GLASS..=100).contains(&opacity).then_some(opacity).ok_or("badRequest")
}

/// The slider of the menu: how much glass the panel shows. The page draws it; the app keeps the number for the next
/// recording (the preview keeps none).
pub async fn set_opacity(app: &AppHandle, label: &str, opacity: u8) -> Result<(), &'static str> {
    let opacity = checked_opacity(opacity)?;
    if !matches!(label, LABEL | PREVIEW) {
        return Err("notPermitted");
    }
    let floating = panel(app, label);
    let saved = {
        let mut inner = floating.inner.lock().unwrap();
        inner.saved.glass = Some(opacity);
        inner.saved
    };
    if label != PREVIEW {
        if let Some(path) = app.path().app_config_dir().ok().map(|directory| directory.join(FILE)) {
            write(&path, &saved);
        }
    }
    Ok(())
}

fn present_panel(window: &WebviewWindow) {
    let system = window.state::<platform::System>().floating_window.clone();
    with_native(window, move |native| {
        let _ = system.present(native, true);
    });
}

fn conceal(app: &AppHandle) {
    let Some(window) = window(app) else { return };
    let system = app.state::<platform::System>().floating_window.clone();
    with_native(&window, move |native| {
        let _ = system.present(native, false);
    });
}

/// "Ocultar": the window goes away and the recording goes on.
pub fn hide(app: &AppHandle) {
    let id = app.state::<Controller>().lock().ok().and_then(|tools| tools.meetings.recorder().recording()).map(|recording| recording.id);
    state(app).inner.lock().unwrap().hidden_for = id.or(Some(String::new()));
    conceal(app);
}

/// The window comes back: from the menu bar, or from the panel. A window that was closed opens again.
pub fn show(app: &AppHandle) {
    {
        let floating = state(app);
        let mut inner = floating.inner.lock().unwrap();
        inner.hidden_for = None;
        inner.for_app = None;
    }
    if window(app).is_some() {
        present(app);
    } else {
        sync(app);
    }
}

/// The window hid because the person went to the app, and the app view is not in front any more.
fn leaving_app(app: &AppHandle, floating: &Panel) -> bool {
    let Some(since) = floating.inner.lock().unwrap().for_app else { return false };
    if since.elapsed() < APP_GRACE {
        return false;
    }
    app.get_webview_window("main").is_none_or(|main| !main.is_visible().unwrap_or(false) || !main.is_focused().unwrap_or(false))
}

/// Whether the person hid a window that is still there, so the menu bar offers to show it.
pub fn hidden(app: &AppHandle) -> bool {
    window(app).is_some() && state(app).inner.lock().unwrap().hidden_for.is_some()
}

/// A capture of the screen hides the window, and the end of it shows the window again.
pub fn cover(app: &AppHandle, covered: bool) {
    state(app).inner.lock().unwrap().covered = covered;
    if covered {
        conceal(app);
    } else {
        present(app);
    }
}

/// Asks the system to leave the window out of captures (best effort, never a promise: see the module doc). The real
/// protection is `cover`.
pub fn protect(app: &AppHandle, protect: bool) {
    let floating = state(app);
    {
        let mut inner = floating.inner.lock().unwrap();
        if inner.protected == protect {
            return;
        }
        inner.protected = protect;
    }
    if let Some(window) = window(app) {
        let _ = window.set_content_protected(protect);
    }
}

/// Closes the window.
fn destroy(app: &AppHandle, label: &str) -> Result<(), &'static str> {
    if let Some(window) = app.get_webview_window(label) {
        // The window gets its own class back first, as `tauri-nspanel`'s `to_window` does before the close; both
        // messages run in order on the thread that owns windows.
        let system = app.state::<platform::System>().floating_window.clone();
        with_native(&window, move |native| {
            let _ = system.restore(native);
        });
        window.destroy().map_err(|_| FAILED)?;
    }
    Ok(())
}

pub fn close_preview(app: &AppHandle) -> Result<(), &'static str> {
    app.state::<Arc<Floating>>().preview_ready.lock().unwrap().take();
    destroy(app, PREVIEW)
}

pub fn close(app: &AppHandle) {
    let _ = destroy(app, LABEL);
    let floating = state(app);
    let mut inner = floating.inner.lock().unwrap();
    inner.forget_window();
    inner.ended_since = None;
    inner.notes_for = None;
    inner.hidden_for = None;
    inner.for_app = None;
}

/// Opens or closes the window for the recording that runs, and keeps it for a while after the recording ends. The app
/// calls it when the recording changes and once a second.
pub fn sync(app: &AppHandle) {
    // A busy app is read again at the next tick: a recording that cannot be read now is not one that ended.
    let controller = app.state::<Controller>();
    let Ok(tools) = controller.try_lock() else { return };
    let recording = tools.meetings.recorder().recording().map(|recording| recording.id);
    drop(tools);
    if recording.is_some() {
        let _ = close_preview(app);
    }
    let floating = state(app);
    let open = window(app).is_some();
    if open && recording.is_some() && leaving_app(app, &floating) {
        show(app);
    }
    let step = {
        let mut inner = floating.inner.lock().unwrap();
        match (&recording, open) {
            (Some(id), _) => {
                inner.ended_since = None;
                if inner.notes_for.as_ref() != Some(id) {
                    inner.notes_for = Some(id.clone());
                }
            }
            (None, true) => {
                inner.ended_since.get_or_insert_with(Instant::now);
            }
            (None, false) => inner.ended_since = None,
        }
        decide(recording.as_deref(), open, inner.hidden_for.as_deref(), inner.ended_since.map(|since| since.elapsed()))
    };
    match step {
        Step::Open => {
            if let Err(error) = open_window(app, LABEL) {
                eprintln!("Could not open the meeting window: {error}");
            }
        }
        Step::Close => close(app),
        Step::Nothing => {}
    }
}

fn theme(chosen: crate::preferences::Theme) -> Option<Theme> {
    use crate::preferences::Theme as Chosen;
    match chosen {
        Chosen::Dark => Some(Theme::Dark),
        Chosen::Light => Some(Theme::Light),
        Chosen::System => None,
    }
}

/// A demo has its own page and geometry, with neither a recording nor a file behind it.
pub async fn preview(app: &AppHandle) -> Result<(), &'static str> {
    let windows = app.state::<Arc<Floating>>();
    let _opening = windows.opening_preview.lock().await;
    let status = app.state::<Controller>().lock().map_err(|_| FAILED)?.meetings.status();
    if !status.supported {
        return Err(super::UNSUPPORTED);
    }
    if status.recording {
        return Err(super::recorder::BUSY);
    }
    if app.get_webview_window(PREVIEW).is_none() {
        // Install the listener before building. A fast page may already have painted by the time
        // the builder returns. The request stays pending until the panel is actually on screen.
        let (ready, painted) = oneshot::channel();
        *windows.preview_ready.lock().unwrap() = Some(ready);
        if open_window(app, PREVIEW).is_err() || !matches!(tokio::time::timeout(PREVIEW_TIMEOUT, painted).await, Ok(Ok(()))) {
            let _ = close_preview(app);
            return Err(FAILED);
        }
    }
    apply(app, PREVIEW, |system, native| system.present(native, true)).await
}

/// Builds the window, hidden, and dresses it. It shows when its page has painted (`reveal`).
fn open_window(app: &AppHandle, label: &'static str) -> Result<(), String> {
    let preferences = app.state::<Controller>().lock().map(|tools| tools.activity.preferences()).unwrap_or_default();
    let settings = preferences.meetings.clone();
    let floating = panel(app, label);
    let path = if label == PREVIEW { None } else { app.path().app_config_dir().ok().map(|directory| directory.join(FILE)) };
    let (saved, protected, slot) = {
        let mut inner = floating.inner.lock().unwrap();
        inner.saved = path.as_deref().map(Saved::read).unwrap_or_default();
        inner.size = inner.saved.size;
        inner.forget_window();
        inner.protected = settings.hide_on_capture;
        (inner.saved, inner.protected, Slot::of(inner.size))
    };
    let area = area(app, None);
    let dims = fit(slot, saved.dims(slot), area);
    let (x, y) = match (saved.x, saved.y) {
        (Some(x), Some(y)) => place((x, y), dims, area),
        _ => first_position(dims, area),
    };
    let least = slot.least();
    let language = if crate::preferences::speaks_spanish(preferences.language) { "es" } else { "en" };
    // The window shows when its page has painted. It is built before anything can report.
    if label != PREVIEW {
        reveal::created(app, label);
    }
    let page = if label == PREVIEW {
        format!("{PAGE}?demo=1&lang={language}&size=expanded")
    } else {
        format!("{PAGE}?lang={language}")
    };
    let theme = theme(preferences.theme);
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
        .title(OPTIONS.title)
        .inner_size(dims.width, dims.height)
        .min_inner_size(least.width, least.height)
        .position(x, y)
        .decorations(OPTIONS.decorations)
        .resizable(OPTIONS.resizable)
        .transparent(OPTIONS.transparent)
        .always_on_top(OPTIONS.always_on_top)
        .visible_on_all_workspaces(OPTIONS.all_workspaces)
        .skip_taskbar(OPTIONS.skip_taskbar)
        .focusable(OPTIONS.focusable)
        .focused(false)
        .accept_first_mouse(true)
        .incognito(OPTIONS.incognito)
        .content_protected(protected)
        .visible(false)
        // The glass material is the canvas, so the first frame is clear.
        .background_color(Color(0, 0, 0, 0));
    if let Some(theme) = theme {
        builder = builder.theme(Some(theme));
    }
    let window = builder.build().map_err(|error| error.to_string())?;
    let (handle, floating_system) = (app.clone(), app.state::<platform::System>().floating_window.clone());
    with_native(&window, move |native| {
        // AppKit refuses these calls off the main thread; the closure runs on it.
        let look = floating_system.float(native).unwrap_or(Look::Plain);
        floating.inner.lock().unwrap().look = Some(look);
        let _ = handle.emit_to(label, EVENT, window_state(&handle, label));
    });
    follow(&window, path);
    Ok(())
}

/// Keeps what the person does to the window: where it is and how big, snapped to a corner when it is close to one.
fn follow(window: &WebviewWindow, path: Option<PathBuf>) {
    let (app, target) = (window.app_handle().clone(), window.clone());
    window.on_window_event(move |event| {
        let settle = matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_));
        if !settle {
            return;
        }
        let floating = panel(&app, target.label());
        let number = floating.settles.fetch_add(1, Ordering::SeqCst) + 1;
        let (app, target, path) = (app.clone(), target.clone(), path.clone());
        thread::spawn(move || {
            thread::sleep(SETTLE);
            if floating.settles.load(Ordering::SeqCst) != number {
                return;
            }
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || settled(&handle, &target, path.as_deref()));
        });
    });
}

/// The window stopped moving: keep it inside the screen, pull it into a close corner, and save where it is.
fn settled(app: &AppHandle, window: &WebviewWindow, path: Option<&Path>) {
    let Ok(scale) = window.scale_factor() else { return };
    let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) else { return };
    let (position, size) = (position.to_logical::<f64>(scale), size.to_logical::<f64>(scale));
    let dims = Dims { width: size.width, height: size.height };
    let area = area(app, Some(window));
    let (x, y) = place((position.x, position.y), dims, area);
    if (x - position.x).abs() > 0.5 || (y - position.y).abs() > 0.5 {
        let _ = window.set_position(LogicalPosition::new(x, y));
    }
    let floating = panel(app, window.label());
    let saved = {
        let mut inner = floating.inner.lock().unwrap();
        let (size, slot) = (inner.size, Slot::of(inner.size));
        // A pill grown for its menu is not a size the person chose, and it returns to where it was: keep both.
        if inner.menu.is_none() {
            inner.saved.x = Some(x);
            inner.saved.y = Some(y);
            inner.saved.size = size;
            inner.saved.set_dims(slot, dims);
        }
        inner.saved
    };
    if let Some(path) = path {
        write(path, &saved);
    }
}

/// The dimensions of a shape. The pill grows for its menu and keeps its own saved size for when it closes.
fn shape(slot: Slot, menu: bool, saved: Option<Dims>, area: Area) -> Dims {
    let dims = fit(slot, saved, area);
    if menu && slot == Slot::Minimal {
        Dims { width: dims.width.max(MENU.width).min(area.width), height: dims.height.max(MENU.height).min(area.height) }
    } else {
        dims
    }
}

/// The page chose a size, or opened or closed the menu of the pill. A new shape gives the window the
/// dimensions it had last time in that size. The
/// pill grows while its menu is open and goes back to the place it had.
pub fn set_layout(app: &AppHandle, label: &str, size: Option<Size>, menu: Option<bool>) -> WindowState {
    let floating = panel(app, label);
    let window = app.get_webview_window(label);
    let here = window.as_ref().and_then(|window| {
        let scale = window.scale_factor().ok()?;
        window.outer_position().ok().map(|position| position.to_logical::<f64>(scale))
    });
    let changed = {
        let mut inner = floating.inner.lock().unwrap();
        let before = (Slot::of(inner.size), inner.menu.is_some());
        if let Some(size) = size {
            inner.size = size;
        }
        let slot = Slot::of(inner.size);
        // The menu grows the pill only; the other sizes show it over their own page.
        let grown = menu.unwrap_or(inner.menu.is_some()) && slot == Slot::Minimal;
        let from = if grown {
            if inner.menu.is_none() {
                inner.menu = here.map(|position| (position.x, position.y)).or(Some((0.0, 0.0)));
            }
            None
        } else {
            inner.menu.take()
        };
        ((slot, grown) != before).then_some((slot, grown, from, inner.saved))
    };
    if let (Some((slot, menu, from, saved)), Some(window)) = (changed, window) {
        let handle = app.clone();
        let target = window.clone();
        let system = app.state::<platform::System>().floating_window.clone();
        let _ = window.run_on_main_thread(move || {
            let area = area(&handle, Some(&target));
            let dims = shape(slot, menu, saved.dims(slot), area);
            let least = slot.least();
            // The least first, so a window that is smaller than the old least can shrink.
            let _ = target.set_min_size(Some(LogicalSize::new(least.width.min(dims.width), least.height.min(dims.height))));
            // The window keeps its top left corner, stays inside the screen, and glides to its new shape.
            let (Ok(scale), Ok(position)) = (target.scale_factor(), target.outer_position()) else { return };
            let position = position.to_logical::<f64>(scale);
            let (x, y) = place(from.unwrap_or((position.x, position.y)), dims, area);
            let frame = platform::Frame { x, y, width: dims.width, height: dims.height };
            let settle = target.clone();
            with_native(&target, move |native| {
                // The least of the new shape goes on once the glide ends: the framework would resize the window to it
                // at once, and the window would jump.
                let limit = settle.clone();
                let done: Box<dyn FnOnce() + Send> = Box::new(move || {
                    let _ = limit.set_min_size(Some(LogicalSize::new(least.width, least.height)));
                });
                if system.reshape(native, frame, done).is_err() {
                    let _ = settle.set_size(LogicalSize::new(dims.width, dims.height));
                    let _ = settle.set_position(LogicalPosition::new(x, y));
                    let _ = settle.set_min_size(Some(LogicalSize::new(least.width, least.height)));
                }
            });
        });
    }
    window_state(app, label)
}

/// A line of the transcript, as the live views get it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Live {
    recording: Option<Recording>,
    window: WindowState,
    segments: Vec<Segment>,
    /// The formatted text of lines, apart from the real text (a view shows it in place and keeps the real text).
    formatted: Vec<super::vault::Formatted>,
    summary: Option<Value>,
    marks: Vec<u64>,
    /// The lines that the person marked, by segment id.
    marked: Vec<u64>,
    notes: String,
    /// The names of the voices and the proposals that wait for the person (S7).
    voices: super::vault::VoicesView,
    /// The pictures of shared screens so far. Only their places: the panel loads them through the picture scheme.
    pictures: Vec<super::vault::PictureInfo>,
    /// What the watcher of the meeting window does (names of programs only).
    screen: super::screens::Status,
    /// The summary passes that work now, so a view that opens late shows them right.
    summary_status: super::summary::Status,
    /// The text is corrected while the meeting runs (the switch of the menu).
    live_format: bool,
}

/// What the live views need when they open: the recording, the lines and the summary so far, the marks and the notes.
/// Later changes arrive as events.
pub fn live(app: &AppHandle, controller: &Controller) -> Result<Value, &'static str> {
    let (recording, vault, screens, summaries, live_format) = {
        let tools = controller.lock().map_err(|_| "workerUnavailable")?;
        (tools.meetings.recording(), tools.meetings.vault(), tools.meetings.screens(), tools.meetings.summaries(), tools.activity.preferences().meetings.live_format)
    };
    let window = window_state(app, LABEL);
    let Some(current) = recording else {
        return serde_json::to_value(Live { recording: None, window, segments: Vec::new(), formatted: Vec::new(), summary: None, marks: Vec::new(), marked: Vec::new(), notes: String::new(), voices: Default::default(), pictures: Vec::new(), screen: Default::default(), summary_status: Default::default(), live_format }).map_err(|_| "workerUnavailable");
    };
    let meeting = vault.read(&current.id)?;
    let screen = screens.status(&current.id);
    let summary_status = summaries.status(&current.id);
    serde_json::to_value(Live { recording: Some(current), window, segments: meeting.segments, formatted: meeting.formatted, summary: meeting.summary, marks: meeting.marks, marked: meeting.marked, notes: meeting.notes, voices: meeting.voices, pictures: meeting.pictures, screen, summary_status, live_format })
        .map_err(|_| "workerUnavailable")
}

/// "Abrir": brings the panel forward on the meeting. The panel listens for the event and opens it.
pub fn open_in_app(app: &AppHandle, id: &str) -> Result<(), &'static str> {
    let main = app.get_webview_window("main").ok_or("workerUnavailable")?;
    reveal::show(&main).map_err(|_| "workerUnavailable")?;
    let _ = app.emit_to("main", "meeting-open", json!({ "id": id }));
    // The window steps aside while the person reads the meeting. `sync` brings it back when the app view is left,
    // and the menu bar item brings it back at once.
    if window(app).is_some() {
        hide(app);
        state(app).inner.lock().unwrap().for_app = Some(Instant::now());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area { x: 0.0, y: 25.0, width: 1440.0, height: 875.0 };

    #[test]
    fn the_glass_keeps_a_ground_for_the_words_whatever_the_slider_asks() {
        for opacity in [0, 19, 101, 255] {
            assert_eq!(checked_opacity(opacity), Err("badRequest"));
        }
        for opacity in [20, 75, 100] {
            assert_eq!(checked_opacity(opacity), Ok(opacity));
        }
    }

    #[test]
    fn the_window_keeps_no_trace_on_the_disk_and_no_content_in_its_title() {
        // The options that p7 proved: no persistent web store, no saved restoration (the adapter), a fixed title.
        assert_eq!(
            OPTIONS,
            Options {
                incognito: true,
                focusable: false,
                always_on_top: true,
                all_workspaces: true,
                decorations: false,
                resizable: true,
                transparent: true,
                skip_taskbar: true,
                title: "Lazy Worker",
            }
        );
        assert!(OPTIONS.title.chars().all(|c| c.is_ascii_alphabetic() || c == ' '));
        // The page of the window never writes to web storage: the state lives in memory and the vault.
        for source in [include_str!("../../../src/meetings/floating.ts"), include_str!("../../../src/meetings/meeting-live.ts")] {
            for api in ["localStorage", "sessionStorage", "indexedDB", "caches.", "document.cookie", "history.pushState", "history.replaceState"] {
                assert!(!source.contains(api), "the meeting page uses {api}");
            }
        }
    }

    #[test]
    fn the_pill_grows_for_its_menu_and_no_other_size_does() {
        let pill = shape(Slot::Minimal, false, None, SCREEN);
        assert_eq!(pill, Slot::Minimal.standard());
        let grown = shape(Slot::Minimal, true, None, SCREEN);
        assert!(grown.width >= MENU.width && grown.height >= MENU.height);
        // A pill that the person made larger than the menu keeps its size.
        let big = Dims { width: 500.0, height: 600.0 };
        assert_eq!(shape(Slot::Minimal, true, Some(big), SCREEN), big);
        assert_eq!(shape(Slot::Compact, true, None, SCREEN), Slot::Compact.standard());
        assert_eq!(shape(Slot::Wide, true, None, SCREEN), Slot::Wide.standard());
    }

    #[test]
    fn a_window_that_closes_with_its_menu_open_leaves_the_next_one_not_grown() {
        let mut inner = Inner { menu: Some((40.0, 80.0)), covered: true, ..Inner::default() };
        inner.forget_window();
        assert_eq!(inner.menu, None);
        assert!(!inner.covered);
    }

    #[test]
    fn the_geometry_file_holds_numbers_and_reads_back() {
        let path = crate::test_support::temp_root().join(format!("lw-meeting-window-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut saved = Saved { x: Some(10.0), y: Some(30.0), glass: Some(55), ..Saved::default() };
        saved.set_dims(Slot::Compact, Dims { width: 300.0, height: 250.0 });
        saved.set_dims(Slot::Wide, Dims { width: 700.0, height: 410.0 });
        write(&path, &saved);
        assert_eq!(Saved::read(&path), saved);
        // A shorter file after a longer one leaves nothing of the old.
        write(&path, &Saved::default());
        assert_eq!(Saved::read(&path), Saved::default());
        let _ = std::fs::remove_file(&path);
        assert_eq!(Saved::read(&path), Saved::default());
    }

    #[test]
    fn a_saved_size_stays_between_its_least_and_the_screen() {
        let huge = Some(Dims { width: 9000.0, height: 9000.0 });
        let tiny = Some(Dims { width: 10.0, height: 10.0 });
        assert_eq!(fit(Slot::Wide, huge, SCREEN), Dims { width: 1440.0, height: 875.0 });
        assert_eq!(fit(Slot::Wide, tiny, SCREEN), Slot::Wide.least());
        assert_eq!(fit(Slot::Compact, None, SCREEN), Slot::Compact.standard());
        assert_eq!(fit(Slot::Minimal, tiny, SCREEN), Slot::Minimal.least(), "the pill never clips its buttons");
    }

    #[test]
    fn a_window_near_a_corner_snaps_to_it_and_one_in_the_open_stays() {
        let dims = Dims { width: 340.0, height: 400.0 };
        // Near the top left corner.
        assert_eq!(place((20.0, 50.0), dims, SCREEN), (MARGIN, SCREEN.y + MARGIN));
        // Near the bottom right corner.
        let (right, bottom) = (SCREEN.width - dims.width - MARGIN, SCREEN.y + SCREEN.height - dims.height - MARGIN);
        assert_eq!(place((right - 20.0, bottom - 15.0), dims, SCREEN), (right, bottom));
        // In the middle of the screen, nothing moves it.
        assert_eq!(place((600.0, 300.0), dims, SCREEN), (600.0, 300.0));
        // One that sits off the screen comes back inside.
        let (x, y) = place((5000.0, -400.0), dims, SCREEN);
        assert!(x + dims.width <= SCREEN.width && y >= SCREEN.y);
        // Near an edge but not a corner: it stays.
        assert_eq!(place((20.0, 300.0), dims, SCREEN), (20.0, 300.0));
    }

    #[test]
    fn the_first_window_opens_at_the_top_right() {
        let dims = Slot::Wide.standard();
        let (x, y) = first_position(dims, SCREEN);
        assert_eq!(x + dims.width + MARGIN, SCREEN.width);
        assert!(y > SCREEN.y);
    }

    #[test]
    fn the_window_opens_for_a_recording_and_closes_a_while_after_it_ends() {
        // A recording with no window opens one, unless the person hid the window for that recording.
        assert_eq!(decide(Some("a"), false, None, None), Step::Open);
        assert_eq!(decide(Some("a"), false, Some("a"), None), Step::Nothing);
        // A new recording is not the one that was hidden.
        assert_eq!(decide(Some("b"), false, Some("a"), None), Step::Open);
        // A window that exists stays while recording.
        assert_eq!(decide(Some("a"), true, None, None), Step::Nothing);
        // After the end it stays for "Reunión guardada" and then closes.
        assert_eq!(decide(None, true, None, Some(Duration::from_secs(1))), Step::Nothing);
        assert_eq!(decide(None, true, None, Some(END_SHOW)), Step::Close);
        assert_eq!(decide(None, false, None, None), Step::Nothing);
    }

    #[test]
    fn the_window_is_dressed_through_the_platform_and_shown_without_focus() {
        use crate::platform::fake;
        let system = fake::system();
        let native = Native { window: std::ptr::null_mut(), view: std::ptr::null_mut() };
        assert_eq!(system.floating_window.float(native).unwrap(), Look::Glass);
        system.floating_window.present(native, true).unwrap();
        system.floating_window.present(native, false).unwrap();
    }
}
