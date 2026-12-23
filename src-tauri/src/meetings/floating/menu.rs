//! The ⋯ menu of the floating panel, in a window of its own.
//!
//! The menu holds rich rows (the size, the glass slider, the text size, the speech model, live correction with its
//! words), which a system menu cannot draw, and it must never change the shape of the panel: the pill is 46 points high.
//! So it is a small borderless, transparent web view window, a child of the panel (`WebviewWindowBuilder::parent`, which
//! on macOS is `addChildWindow`), dressed like the panel (`FloatingWindow::float`: a non-activating panel with the
//! system's material, on every Space, never restored) and left out of captures the same way (`protected`).
//!
//! - The panel asks for it at its ⋯ button (`open`, the button's box in points of the panel's page). The page of the
//!   menu measures itself (`fit`): the window then stands under the button, or above it when the screen has no room
//!   below, always inside the screen, and takes the keyboard without bringing the app forward.
//! - The menu only shows: every choice goes back to the panel as an event (`act`), and the panel sends what the menu
//!   shows again (`update`). The menu holds no meeting content.
//! - It closes on Escape, on a press outside it (the panel's page, or another app: the menu loses the keyboard), when
//!   the panel moves, changes shape, hides, is covered or closes. It fades out (`LEAVE`) before the window goes.

use super::{apply_to, area, destroy_window, panel, theme, Area, Dims, Size, FAILED, LABEL as PANEL, OPTIONS, PREVIEW as PREVIEW_PANEL};
use crate::{meetings::settings::TranscriptionEngine, platform::Look, Controller};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::Duration,
};
use tauri::{window::Color, AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

/// The menu of the recording's panel, and of its preview.
pub const LABEL: &str = "meeting-floating-menu";
pub const PREVIEW: &str = "meeting-preview-menu";
const PAGE: &str = "floating-menu.html";
/// To the menu: what it shows changed, and it fades out now.
const STATE: &str = "meeting-menu-state";
const LEAVE: &str = "meeting-menu-leave";
/// To the panel: a choice of the menu, and the menu closed.
const ACTION: &str = "meeting-menu-action";
const CLOSED: &str = "meeting-menu-closed";
/// How long the menu fades before its window goes: `durations.fadeOut` of `src/ui/motion.ts` and a frame.
const LEAVE_TIME: Duration = Duration::from_millis(160);
/// The room between the button and the menu, and the least the menu keeps from the edges of the screen.
const GAP: f64 = 6.0;
const EDGE: f64 = 8.0;
/// The window before the page measures itself (it is hidden until then).
const FIRST: Dims = Dims { width: 296.0, height: 360.0 };
/// What a page may ask for: the menu is narrow and never taller than a screen.
const WIDEST: f64 = 640.0;
const TALLEST: f64 = 1600.0;

/// Each menu window gets a number, so a late close never takes a newer menu.
static NEXT: AtomicU64 = AtomicU64::new(1);

/// The ⋯ button, in points from the top left of the panel's page.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct Anchor {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Anchor {
    fn valid(&self) -> bool {
        [self.x, self.y, self.width, self.height].iter().all(|value| value.is_finite() && (0.0..=8000.0).contains(value))
    }
}

/// The reading size of the panel's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TextSize {
    Small,
    Medium,
    Large,
}

/// What the menu shows. The panel owns it and sends it again when it changes.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MenuState {
    pub size: Size,
    pub opacity: u8,
    pub text: TextSize,
    /// The speech models on this device; the row shows with two or more.
    pub engines: Vec<TranscriptionEngine>,
    pub speech: Option<TranscriptionEngine>,
    pub live_format: bool,
    /// "Open in the app" and "Hide" (not in a demo).
    pub actions: bool,
}

/// A choice in the menu. The panel carries it out, as from its own controls.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum MenuAction {
    Size { size: Size },
    Opacity { opacity: u8 },
    Text { text: TextSize },
    Speech { engine: TranscriptionEngine },
    LiveFormat { on: bool },
    Open,
    Hide,
}

/// An open menu of a panel.
pub(super) struct Open {
    generation: u64,
    anchor: Anchor,
    state: MenuState,
    /// The page measured itself and the window is on screen.
    shown: bool,
    /// The window had the keyboard: losing it now means a press outside.
    keyed: bool,
    closing: bool,
}

/// The panel and the menu of a window label, which may be either.
fn pair(label: &str) -> Option<(&'static str, &'static str)> {
    match label {
        PANEL | LABEL => Some((PANEL, LABEL)),
        PREVIEW_PANEL | PREVIEW => Some((PREVIEW_PANEL, PREVIEW)),
        _ => None,
    }
}

fn panel_label(label: &str) -> Result<&'static str, &'static str> {
    match pair(label) {
        Some((panel, _)) if panel == label => Ok(panel),
        _ => Err("notPermitted"),
    }
}

fn menu_pair(label: &str) -> Result<(&'static str, &'static str), &'static str> {
    match pair(label) {
        Some((panel, menu)) if menu == label => Ok((panel, menu)),
        _ => Err("notPermitted"),
    }
}

/// Where the menu stands, in points of the screen: under the button with its right edge on the button's, above the
/// button when the screen has no room below, and always inside the screen. It answers whether it went above.
fn place(button: Anchor, menu: Dims, area: Area) -> (f64, f64, bool) {
    let (top, bottom) = (area.y + EDGE, area.y + area.height - EDGE);
    let below = button.y + button.height + GAP;
    let over = button.y - GAP - menu.height;
    // Above only when below does not fit and above has more room.
    let above = below + menu.height > bottom && button.y - GAP - top > bottom - below;
    let left = area.x + EDGE;
    let x = (button.x + button.width - menu.width).clamp(left, (area.x + area.width - EDGE - menu.width).max(left));
    let y = (if above { over } else { below }).clamp(top, (bottom - menu.height).max(top));
    (x, y, above)
}

/// The panel opens its menu at the ⋯ button. A menu that is open already shows the new state.
pub fn open(app: &AppHandle, label: &str, anchor: Anchor, state: MenuState) -> Result<Value, &'static str> {
    let panel_label = panel_label(label)?;
    let (_, menu_label) = pair(panel_label).ok_or("notPermitted")?;
    if !anchor.valid() {
        return Err("badRequest");
    }
    let parent = app.get_webview_window(panel_label).ok_or(FAILED)?;
    let floating = panel(app, panel_label);
    {
        let mut menu = floating.menu.lock().unwrap();
        match menu.as_mut() {
            Some(open) if !open.closing => {
                open.anchor = anchor;
                open.state = state.clone();
                drop(menu);
                let _ = app.emit_to(menu_label, STATE, &state);
                return Ok(Value::Null);
            }
            _ => *menu = None,
        }
    }
    // A menu that still fades out goes at once.
    destroy_window(app, menu_label)?;
    let generation = NEXT.fetch_add(1, Ordering::SeqCst);
    let protected = floating.inner.lock().unwrap().protected;
    *floating.menu.lock().unwrap() = Some(Open { generation, anchor, state, shown: false, keyed: false, closing: false });

    let preferences = app.state::<Controller>().lock().map(|tools| tools.activity.preferences()).unwrap_or_default();
    let language = if crate::preferences::speaks_spanish(preferences.language) { "es" } else { "en" };
    // Hidden, at the button, until its page measured itself (`fit`).
    let scale = parent.scale_factor().map_err(|_| FAILED)?;
    let origin = parent.inner_position().map_err(|_| FAILED)?.to_logical::<f64>(scale);
    let (x, y, _) = place(Anchor { x: origin.x + anchor.x, y: origin.y + anchor.y, ..anchor }, FIRST, area(app, Some(&parent)));
    let mut builder = WebviewWindowBuilder::new(app, menu_label, WebviewUrl::App(format!("{PAGE}?lang={language}").into()))
        .parent(&parent)
        .map_err(|_| FAILED)?
        .title(OPTIONS.title)
        .inner_size(FIRST.width, FIRST.height)
        .position(x, y)
        .decorations(false)
        .resizable(false)
        .transparent(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        // It takes the keyboard only once it is a non-activating panel (`fit`), so the app never comes forward.
        .focusable(false)
        .focused(false)
        .accept_first_mouse(true)
        .content_protected(protected)
        .visible(false)
        .background_color(Color(0, 0, 0, 0));
    if let Some(theme) = theme(preferences.theme) {
        builder = builder.theme(Some(theme));
    }
    let window = match crate::platform::private_page(builder).build() {
        Ok(window) => window,
        Err(error) => {
            eprintln!("Could not open the menu of the meeting window: {error}");
            *floating.menu.lock().unwrap() = None;
            return Err(FAILED);
        }
    };
    let handle = app.clone();
    window.on_window_event(move |event| {
        let WindowEvent::Focused(focused) = event else { return };
        let floating = panel(&handle, panel_label);
        let mut menu = floating.menu.lock().unwrap();
        let Some(open) = menu.as_mut().filter(|open| open.generation == generation) else { return };
        if *focused {
            open.keyed = true;
        } else if open.keyed {
            drop(menu);
            // The person pressed outside the menu, in another app or on the desktop.
            close(&handle, menu_label, false);
        }
    });
    Ok(Value::Null)
}

/// What the menu shows changed: the panel sends it while the menu is open.
pub fn update(app: &AppHandle, label: &str, state: MenuState) -> Result<Value, &'static str> {
    let panel_label = panel_label(label)?;
    let (_, menu_label) = pair(panel_label).ok_or("notPermitted")?;
    let floating = panel(app, panel_label);
    let mut menu = floating.menu.lock().unwrap();
    if let Some(open) = menu.as_mut().filter(|open| !open.closing) {
        open.state = state.clone();
        drop(menu);
        let _ = app.emit_to(menu_label, STATE, &state);
    }
    Ok(Value::Null)
}

/// The menu's page reads what it shows.
pub fn state(app: &AppHandle, label: &str) -> Result<Value, &'static str> {
    let (panel_label, _) = menu_pair(label)?;
    let floating = panel(app, panel_label);
    let menu = floating.menu.lock().unwrap();
    let open = menu.as_ref().filter(|open| !open.closing).ok_or(FAILED)?;
    serde_json::to_value(&open.state).map_err(|_| FAILED)
}

/// The menu's page measured itself: the window takes that size at the button and shows, with the keyboard.
pub async fn fit(app: &AppHandle, label: &str, width: f64, height: f64) -> Result<Value, &'static str> {
    let (panel_label, menu_label) = menu_pair(label)?;
    if !(width.is_finite() && height.is_finite() && (1.0..=WIDEST).contains(&width) && (1.0..=TALLEST).contains(&height)) {
        return Err("badRequest");
    }
    let parent = app.get_webview_window(panel_label).ok_or(FAILED)?;
    let window = app.get_webview_window(menu_label).ok_or(FAILED)?;
    let floating = panel(app, panel_label);
    let (anchor, first) = {
        let mut menu = floating.menu.lock().unwrap();
        let open = menu.as_mut().filter(|open| !open.closing).ok_or(FAILED)?;
        let first = !open.shown;
        open.shown = true;
        (open.anchor, first)
    };
    let scale = parent.scale_factor().map_err(|_| FAILED)?;
    let origin = parent.inner_position().map_err(|_| FAILED)?.to_logical::<f64>(scale);
    let area = area(app, Some(&parent));
    let dims = Dims { width, height: height.min(area.height - 2.0 * EDGE) };
    let (x, y, above) = place(Anchor { x: origin.x + anchor.x, y: origin.y + anchor.y, ..anchor }, dims, area);
    apply_to(app, menu_label, move |system, native| {
        let _ = window.set_size(LogicalSize::new(dims.width, dims.height));
        let _ = window.set_position(LogicalPosition::new(x, y));
        if first {
            // The panel's dress: a non-activating panel with the system's material, so the keyboard comes without
            // bringing the app forward.
            system.float(native)?;
        }
        system.present(native, true)?;
        if first {
            // The same call that gives the notes editor the keyboard; a window that cannot take it still works by pointer.
            let _ = system.edit_notes(native, true);
        }
        Ok(())
    })
    .await?;
    // A window without the material and the shadow of the system draws its own edge.
    let plain = floating.inner.lock().unwrap().look == Some(Look::Plain);
    Ok(json!({ "above": above, "height": dims.height, "plain": plain }))
}

/// A choice of the menu goes to the panel, which carries it out.
pub fn act(app: &AppHandle, label: &str, action: MenuAction) -> Result<Value, &'static str> {
    let (panel_label, _) = menu_pair(label)?;
    if let MenuAction::Opacity { opacity } = action {
        super::checked_opacity(opacity)?;
    }
    let open = panel(app, panel_label).menu.lock().unwrap().as_ref().is_some_and(|open| !open.closing);
    if !open {
        return Err(FAILED);
    }
    let _ = app.emit_to(panel_label, ACTION, &action);
    Ok(Value::Null)
}

/// Closes the menu of `label` (the panel or the menu): it fades out, then its window goes. `escape` tells the panel to
/// give the focus back to its ⋯ button.
pub fn close(app: &AppHandle, label: &str, escape: bool) {
    let Some((panel_label, menu_label)) = pair(label) else { return };
    let floating = panel(app, panel_label);
    let generation = {
        let mut menu = floating.menu.lock().unwrap();
        match menu.as_mut() {
            Some(open) if !open.closing => {
                open.closing = true;
                open.generation
            }
            _ => return,
        }
    };
    let _ = app.emit_to(panel_label, CLOSED, json!({ "escape": escape }));
    let _ = app.emit_to(menu_label, LEAVE, ());
    let handle = app.clone();
    thread::spawn(move || {
        thread::sleep(LEAVE_TIME);
        let main = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            let floating = panel(&main, panel_label);
            let mut menu = floating.menu.lock().unwrap();
            if menu.as_ref().is_some_and(|open| open.generation == generation) {
                *menu = None;
                drop(menu);
                let _ = destroy_window(&main, menu_label);
            }
        });
    });
}

/// The menu goes at once, without fading: its panel hides, is covered or closes.
pub(super) fn drop_now(app: &AppHandle, label: &str) {
    let Some((panel_label, menu_label)) = pair(label) else { return };
    let had = panel(app, panel_label).menu.lock().unwrap().take().is_some();
    if had {
        let _ = app.emit_to(panel_label, CLOSED, json!({ "escape": false }));
    }
    let _ = destroy_window(app, menu_label);
}

/// The menu is left out of captures exactly when its panel is.
pub(super) fn protect(app: &AppHandle, protect: bool) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.set_content_protected(protect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area { x: 0.0, y: 25.0, width: 1440.0, height: 875.0 };
    const MENU: Dims = Dims { width: 296.0, height: 380.0 };

    #[test]
    fn the_menu_stands_under_its_button_with_the_same_right_edge() {
        let button = Anchor { x: 1300.0, y: 60.0, width: 28.0, height: 28.0 };
        let (x, y, above) = place(button, MENU, SCREEN);
        assert!(!above);
        assert_eq!(x + MENU.width, button.x + button.width);
        assert_eq!(y, button.y + button.height + GAP);
    }

    #[test]
    fn the_menu_goes_above_a_button_near_the_bottom_and_stays_on_the_screen() {
        let button = Anchor { x: 1300.0, y: 860.0, width: 28.0, height: 28.0 };
        let (_, y, above) = place(button, MENU, SCREEN);
        assert!(above);
        assert_eq!(y + MENU.height + GAP, button.y);
        // A button at the left edge: the menu is pushed inside instead of out of the screen.
        let (x, _, _) = place(Anchor { x: 4.0, y: 60.0, width: 28.0, height: 28.0 }, MENU, SCREEN);
        assert_eq!(x, SCREEN.x + EDGE);
        // A menu taller than both sides stays inside the screen.
        let tall = Dims { width: 296.0, height: 2000.0 };
        let (_, y, _) = place(Anchor { x: 600.0, y: 400.0, width: 28.0, height: 28.0 }, tall, SCREEN);
        assert_eq!(y, SCREEN.y + EDGE);
    }

    #[test]
    fn only_the_panel_opens_its_menu_and_only_the_menu_reads_it() {
        assert_eq!(panel_label(PANEL), Ok(PANEL));
        assert_eq!(panel_label(PREVIEW_PANEL), Ok(PREVIEW_PANEL));
        assert_eq!(panel_label(LABEL), Err("notPermitted"));
        assert_eq!(panel_label("main"), Err("notPermitted"));
        assert_eq!(menu_pair(LABEL), Ok((PANEL, LABEL)));
        assert_eq!(menu_pair(PREVIEW), Ok((PREVIEW_PANEL, PREVIEW)));
        assert_eq!(menu_pair(PANEL), Err("notPermitted"));
    }

    #[test]
    fn the_wire_of_the_menu_is_typed() {
        let action: MenuAction = serde_json::from_value(json!({ "kind": "liveFormat", "on": true })).unwrap();
        assert_eq!(action, MenuAction::LiveFormat { on: true });
        assert!(serde_json::from_value::<MenuAction>(json!({ "kind": "run", "command": "x" })).is_err());
        let state: MenuState = serde_json::from_value(json!({
            "size": "minimal", "opacity": 80, "text": "large", "engines": ["whisper", "cohereNano"], "speech": "whisper", "liveFormat": false, "actions": true
        }))
        .unwrap();
        assert_eq!(state.text, TextSize::Large);
        assert!(serde_json::from_value::<MenuState>(json!({ "size": "minimal", "extra": 1 })).is_err());
        assert!(!Anchor { x: f64::NAN, y: 0.0, width: 1.0, height: 1.0 }.valid());
    }
}
