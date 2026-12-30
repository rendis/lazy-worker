//! "Reunión detectada en Teams": the question about a call, in a small window of its own at the corner where the panel
//! opens, or beside the panel when one is on screen. The three questions of the recorder show here (`recorder::Kind`):
//! to record, the countdown of a recording that starts by itself, and whether the call is another meeting.
//!
//! - It is dressed like the panel (`FloatingWindow::float`), so it never takes the focus from the call.
//! - The recorder owns the question and its time. The page reads it once (`state`), draws the time that is left, and
//!   answers with `AnswerMeetingPrompt`; the recorder withdraws the question and the window goes (`close`).
//! - The names in it are the program's, and the title of the meeting that waits, which stays out while a capture hides
//!   the panel. The card itself stays: a recording that starts by itself always says so.

use super::{apply_to, area, bare, destroy_window, menu, state as panel_state, theme, window, Dims, FAILED, LEAVE_TIME};
use crate::{meetings::recorder::Prompt, platform::Look, Controller};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    thread,
};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager};

pub const LABEL: &str = "meeting-card";
const PAGE: &str = "floating-card.html";
const LEAVE: &str = "meeting-card-leave";
/// The window before the page measures itself (it is hidden until then).
const FIRST: Dims = Dims { width: 340.0, height: 150.0 };
const WIDEST: f64 = 480.0;
const TALLEST: f64 = 480.0;

/// Each question gets a number, so the late close of one never takes the next.
static SHOWN: AtomicU64 = AtomicU64::new(0);

/// What the page draws.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Card {
    #[serde(flatten)]
    prompt: Prompt,
    /// The title of the meeting that waits, when it may show.
    held: Option<String>,
}

/// Makes the window for the question that waits. It shows once its page measured itself (`fit`).
pub fn open(app: &AppHandle) -> Result<(), &'static str> {
    SHOWN.fetch_add(1, Ordering::SeqCst);
    destroy_window(app, LABEL)?;
    let preferences = app.state::<Controller>().lock().map(|tools| tools.activity.preferences()).unwrap_or_default();
    let language = if crate::preferences::speaks_spanish(preferences.language) { "es" } else { "en" };
    let position = corner(app, FIRST);
    bare(app, LABEL, format!("{PAGE}?lang={language}"), FIRST, position, preferences.hide_while_sharing, theme(preferences.theme))
        .resizable(false)
        .build()
        .map(|_| ())
        .map_err(|error| {
            eprintln!("Could not open the card of the meeting question: {error}");
            FAILED
        })
}

/// Where the card stands: under the panel (or over it, near the bottom) while it is on screen, else at its corner.
fn corner(app: &AppHandle, dims: Dims) -> (f64, f64) {
    let panel = window(app).filter(|_| !hides(app));
    let area = area(app, panel.as_ref());
    let frame = panel.and_then(|panel| {
        let scale = panel.scale_factor().ok()?;
        let (origin, size) = (panel.outer_position().ok()?.to_logical::<f64>(scale), panel.outer_size().ok()?.to_logical::<f64>(scale));
        Some(menu::Anchor { x: origin.x, y: origin.y, width: size.width, height: size.height })
    });
    match frame {
        Some(frame) => {
            let (x, y, _) = menu::place(frame, dims, area);
            (x, y)
        }
        None => super::first_position(dims, area),
    }
}

/// Whether the panel is out of sight: a capture or the person hides it.
fn hides(app: &AppHandle) -> bool {
    let floating = panel_state(app);
    let inner = floating.inner.lock().unwrap();
    inner.covered || inner.hidden_for.is_some()
}

/// The page reads the question.
pub fn state(app: &AppHandle) -> Result<Value, &'static str> {
    let covered = panel_state(app).inner.lock().unwrap().covered;
    let controller = app.state::<Controller>();
    let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
    let prompt = tools.meetings.recorder().prompt().ok_or(FAILED)?;
    let held = tools.meetings.recording().filter(|recording| recording.held && !covered).and_then(|recording| recording.title.or(recording.suggested_title));
    serde_json::to_value(Card { prompt, held }).map_err(|_| FAILED)
}

/// The page measured itself: the window takes that size and shows, without focus. A window that the system gives no
/// material (`plain`) draws its own ground.
pub async fn fit(app: &AppHandle, width: f64, height: f64) -> Result<Value, &'static str> {
    if !(width.is_finite() && height.is_finite() && (1.0..=WIDEST).contains(&width) && (1.0..=TALLEST).contains(&height)) {
        return Err("badRequest");
    }
    let window = app.get_webview_window(LABEL).ok_or(FAILED)?;
    let dims = Dims { width, height };
    let (x, y) = corner(app, dims);
    let look = apply_to(app, LABEL, move |system, native| {
        let _ = window.set_size(LogicalSize::new(dims.width, dims.height));
        let _ = window.set_position(LogicalPosition::new(x, y));
        let look = system.float(native)?;
        system.present(native, true)?;
        Ok(look)
    })
    .await?;
    Ok(json!({ "plain": look == Look::Plain }))
}

/// The question was answered or its call ended: the card fades, then its window goes.
pub fn close(app: &AppHandle) {
    let shown = SHOWN.load(Ordering::SeqCst);
    if app.get_webview_window(LABEL).is_none() {
        return;
    }
    let _ = app.emit_to(LABEL, LEAVE, ());
    let handle = app.clone();
    thread::spawn(move || {
        thread::sleep(LEAVE_TIME);
        let main = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            if SHOWN.load(Ordering::SeqCst) == shown {
                let _ = destroy_window(&main, LABEL);
            }
        });
    });
}

/// The card is left out of captures exactly when the panel is.
pub(super) fn protect(app: &AppHandle, protect: bool) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.set_content_protected(protect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings::recorder::Kind;

    #[test]
    fn the_card_says_the_program_its_time_and_who_waits() {
        let prompt = Prompt { key: "zoom", app: "Zoom", browser: false, kind: Kind::Count, holds: true, left_ms: 4000, total_ms: 5000 };
        let card = serde_json::to_value(Card { prompt, held: Some("Daily".into()) }).unwrap();
        assert_eq!(card, json!({"key": "zoom", "app": "Zoom", "browser": false, "kind": "count", "holds": true, "leftMs": 4000, "totalMs": 5000, "held": "Daily"}));
        assert_ne!(LABEL, super::super::LABEL);
    }
}
