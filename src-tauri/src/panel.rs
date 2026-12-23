use crate::platform::panel_window::{self, WindowButtons};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use tauri::{utils::config::WindowConfig, App, AppHandle, Emitter, Error, LogicalSize, Manager, WebviewWindow, WindowEvent};

const PANEL_LABEL: &str = "main";
/// How long the size must stay the same before it is saved, so a drag writes the file once.
const SAVE_DELAY: Duration = Duration::from_millis(400);

/// The size of the panel in points, kept in `window.json` of the app's folder.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
struct Size {
    width: f64,
    height: f64,
}

impl Size {
    /// The saved size, at least the smallest panel (`least`) and at most the room of the screen, when it is known.
    fn fit(self, least: Size, room: Option<Size>) -> Self {
        let (max_width, max_height) = room.map_or((10_000.0, 10_000.0), |room| (room.width, room.height));
        Self {
            width: self.width.min(max_width).max(least.width),
            height: self.height.min(max_height).max(least.height),
        }
    }
}

/// The event that tells a page where the system drew its window buttons (`WindowButtons`).
const BUTTONS_EVENT: &str = "window-buttons";

/// Tells the page of `window` where its window buttons are, when they are in it. It measures on the main thread,
/// after macOS has placed them. `last` keeps what was sent, so an unchanged place is not sent again.
pub fn send_window_buttons(window: &WebviewWindow, last: Option<Arc<Mutex<Option<WindowButtons>>>>) {
    let target = window.clone();
    let _ = window.run_on_main_thread(move || {
        let Some(buttons) = panel_window::measure_buttons(&target) else {
            return;
        };
        if let Some(last) = last {
            let Ok(mut last) = last.lock() else { return };
            if *last == Some(buttons) {
                return;
            }
            *last = Some(buttons);
        }
        let _ = target.emit_to(target.label(), BUTTONS_EVENT, buttons);
    });
}

pub fn size_path(app: &AppHandle, file: &str) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|directory| directory.join(file))
}

/// The smallest panel of this system, as its configuration says (`minWidth` and `minHeight` of `main`).
fn least(app: &AppHandle) -> Size {
    let panel = app.config().app.windows.iter().find(|window| window.label == PANEL_LABEL);
    let side = |of: fn(&WindowConfig) -> Option<f64>| panel.and_then(of).unwrap_or_default();
    Size { width: side(|panel| panel.min_width), height: side(|panel| panel.min_height) }
}

/// The room for the page of a window: its screen without the bars of the system nor the frame of the window.
fn room(window: &WebviewWindow) -> Option<Size> {
    let monitor = window.current_monitor().ok().flatten()?;
    let area = monitor.work_area().size;
    let (outer, inner) = (window.outer_size().ok()?, window.inner_size().ok()?);
    let points = |area: u32, outer: u32, inner: u32| f64::from(area.saturating_sub(outer.saturating_sub(inner))) / monitor.scale_factor();
    Some(Size { width: points(area.width, outer.width, inner.width), height: points(area.height, outer.height, inner.height) })
}

fn leaves_screen(window: &WebviewWindow) -> bool {
    let (Ok(Some(monitor)), Ok(at), Ok(size)) = (window.current_monitor(), window.outer_position(), window.outer_size()) else {
        return false;
    };
    let area = monitor.work_area();
    let past = |start: i32, length: u32, from: i32, room: u32| start < from || i64::from(start) + i64::from(length) > i64::from(from) + i64::from(room);
    past(at.x, size.width, area.position.x, area.size.width) || past(at.y, size.height, area.position.y, area.size.height)
}

/// Gives the panel the size it had when the person last resized it.
fn restore(panel: &WebviewWindow, path: &Path) {
    let Some(saved) = fs::read(path).ok().and_then(|data| serde_json::from_slice::<Size>(&data).ok()) else {
        return;
    };
    let size = saved.fit(least(panel.app_handle()), room(panel));
    let sized = panel.set_size(LogicalSize::new(size.width, size.height));
    // It grows from its corner, which can take it out of the screen.
    let placed = sized.and_then(|()| if leaves_screen(panel) { panel.center() } else { Ok(()) });
    if let Err(error) = placed {
        eprintln!("Could not restore the size of the Lazy Worker panel: {error}");
    }
}

/// Writes the size through a private temporary file, as the preferences are written.
fn save(path: &Path, size: Size) {
    use std::io::Write;
    let Ok(data) = serde_json::to_vec(&size) else {
        return;
    };
    let temporary = path.with_extension("tmp");
    let _ = fs::remove_file(&temporary);
    let written = crate::platform::open_private(&temporary, true).and_then(|mut file| file.write_all(&data));
    if written.is_ok() {
        let _ = fs::rename(&temporary, path);
    }
}

pub fn install(app: &mut App) -> tauri::Result<()> {
    let panel = app
        .get_webview_window(PANEL_LABEL)
        .ok_or(Error::WindowNotFound)?;
    adopt(&panel, size_path(app.handle(), "window.json"), true)
}

/// Gives a window the behavior of the panel: it can be resized and zoomed, it asks for a full screen, the
/// yellow button hides it, and its size is kept in `size_file` of the app's folder and restored now. The panel
/// hides when it is closed (`hide_on_close`); a window of a device closes as any other.
pub fn adopt(window: &WebviewWindow, size_file: Option<PathBuf>, hide_on_close: bool) -> tauri::Result<()> {
    // The window is made transparent, and its page draws on this material with translucent colors.
    window.set_effects(panel_window::material())?;
    // The system refuses these calls off the main thread, and a device window is made from a request thread.
    let target = window.clone();
    window.run_on_main_thread(move || panel_window::prepare(&target))?;
    let path = size_file;
    if let Some(path) = &path {
        restore(window, path);
    }

    let panel_to_hide = window.clone();
    // Each resize gets a number. Only the last one of a drag saves, after `SAVE_DELAY`.
    let resizes = Arc::new(AtomicU64::new(0));
    // A resize, a zoom, and leaving full screen can move the window buttons. The page reads them first on
    // `WindowReady`.
    let buttons = Arc::new(Mutex::new(None));
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } if hide_on_close => {
            api.prevent_close();
            // A panel closed in full screen leaves it first, so no empty space stays behind.
            if panel_to_hide.is_fullscreen().unwrap_or(false) {
                let _ = panel_to_hide.set_fullscreen(false);
            }
            if let Err(error) = panel_to_hide.hide() {
                eprintln!("Could not hide the Lazy Worker panel: {error}");
            }
        }
        // Minimized another way, such as with Command-M: it leaves the Dock and hides, like the yellow button.
        WindowEvent::Focused(false) if panel_to_hide.is_minimized().unwrap_or(false) => {
            let _ = panel_to_hide.unminimize();
            let _ = panel_to_hide.hide();
        }
        WindowEvent::Resized(physical) => {
            send_window_buttons(&panel_to_hide, Some(buttons.clone()));
            if !panel_window::keeps_size(&panel_to_hide) {
                return;
            }
            let (Some(path), Ok(scale)) = (path.clone(), panel_to_hide.scale_factor()) else {
                return;
            };
            let logical = physical.to_logical::<f64>(scale);
            let size = Size { width: logical.width, height: logical.height };
            let number = resizes.fetch_add(1, Ordering::SeqCst) + 1;
            let resizes = resizes.clone();
            thread::spawn(move || {
                thread::sleep(SAVE_DELAY);
                if resizes.load(Ordering::SeqCst) == number {
                    save(&path, size);
                }
            });
        }
        _ => {}
    });

    Ok(())
}

pub fn show(app: &AppHandle) -> tauri::Result<()> {
    if crate::presentation::is_hidden(app) {
        return Ok(());
    }
    // Before its page has painted, the panel shows when it does.
    crate::reveal::show(&window(app)?)
}

pub fn hide_for_presentation(app: &AppHandle) -> tauri::Result<bool> {
    let panel = window(app)?;
    let visible = panel.is_visible()?;
    if visible {
        panel.hide()?;
    }
    Ok(visible)
}

pub fn restore_after_presentation(app: &AppHandle) -> tauri::Result<()> {
    let panel = window(app)?;
    panel_window::show_without_focus(&panel)
}

fn window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    app.get_webview_window(PANEL_LABEL)
        .ok_or(Error::WindowNotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_size_stays_between_the_smallest_panel_and_the_screen() {
        let least = Size { width: 1040.0, height: 640.0 };
        let screen = Some(Size { width: 1512.0, height: 945.0 });
        let fit = |width, height| Size { width, height }.fit(least, screen);
        assert_eq!(fit(1200.0, 800.0), Size { width: 1200.0, height: 800.0 });
        assert_eq!(fit(400.0, 300.0), Size { width: 1040.0, height: 640.0 });
        assert_eq!(fit(3000.0, 2000.0), Size { width: 1512.0, height: 945.0 });
        // A screen smaller than the panel still gets the smallest panel.
        let small = Size { width: 3000.0, height: 2000.0 }.fit(least, Some(Size { width: 900.0, height: 600.0 }));
        assert_eq!(small, Size { width: 1040.0, height: 640.0 });
    }

    #[test]
    fn the_size_file_is_private_and_reads_back() {
        let directory = crate::remote::testing::scratch("panel-size");
        let path = directory.join("window.json");
        save(&path, Size { width: 1300.0, height: 820.0 });
        assert_eq!(crate::platform::check_private(&path), Ok(()));
        let read: Size = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(read, Size { width: 1300.0, height: 820.0 });
        fs::remove_dir_all(directory).unwrap();
    }
}
