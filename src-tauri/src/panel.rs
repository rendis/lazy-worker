use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
use objc2_foundation::{ns_string, NSRect, NSUserDefaults};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};
use tauri::{App, AppHandle, Error, LogicalSize, Manager, WebviewWindow, WindowEvent};

const PANEL_LABEL: &str = "main";
/// The smallest panel, as `minWidth` and `minHeight` of `main` in `tauri.conf.json`.
const MIN_SIZE: (f64, f64) = (1040.0, 640.0);
/// How long the size must stay the same before it is saved, so a drag writes the file once.
const SAVE_DELAY: Duration = Duration::from_millis(400);

/// The size of the panel in points, kept in `window.json` of the app's folder.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
struct Size {
    width: f64,
    height: f64,
}

impl Size {
    /// The saved size, at least the smallest panel and at most the screen (`area`), when it is known.
    fn fit(self, area: Option<Size>) -> Self {
        let (max_width, max_height) = area.map_or((10_000.0, 10_000.0), |area| (area.width, area.height));
        Self {
            width: self.width.min(max_width).max(MIN_SIZE.0),
            height: self.height.min(max_height).max(MIN_SIZE.1),
        }
    }
}

fn size_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|directory| directory.join("window.json"))
}

/// Gives the panel the size it had when the person last resized it.
fn restore(panel: &WebviewWindow, path: &Path) {
    let Some(saved) = fs::read(path).ok().and_then(|data| serde_json::from_slice::<Size>(&data).ok()) else {
        return;
    };
    let area = panel.current_monitor().ok().flatten().map(|monitor| {
        let area = monitor.size().to_logical::<f64>(monitor.scale_factor());
        Size { width: area.width, height: area.height }
    });
    let size = saved.fit(area);
    if let Err(error) = panel.set_size(LogicalSize::new(size.width, size.height)) {
        eprintln!("Could not restore the size of the Lazy Worker panel: {error}");
    }
}

/// Writes the size through a private temporary file, as the preferences are written.
fn save(path: &Path, size: Size) {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let Ok(data) = serde_json::to_vec(&size) else {
        return;
    };
    let temporary = path.with_extension("tmp");
    let _ = fs::remove_file(&temporary);
    let written = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .and_then(|mut file| file.write_all(&data));
    if written.is_ok() {
        let _ = fs::rename(&temporary, path);
    }
}

pub fn install(app: &mut App) -> tauri::Result<()> {
    let panel = app
        .get_webview_window(PANEL_LABEL)
        .ok_or(Error::WindowNotFound)?;
    // The app lives in the menu bar, and macOS gives such a window no full screen of its own: the green
    // button would only zoom. The panel asks for one.
    // SAFETY: The window is kept alive by the WebviewWindow and setup runs on the main thread.
    let native = unsafe { &*panel.ns_window()?.cast::<NSWindow>() };
    native.setCollectionBehavior(native.collectionBehavior() | NSWindowCollectionBehavior::FullScreenPrimary);
    let path = size_path(app.handle());
    if let Some(path) = &path {
        restore(&panel, path);
    }

    let panel_to_hide = panel.clone();
    // Each resize gets a number. Only the last one of a drag saves, after `SAVE_DELAY`.
    let resizes = Arc::new(AtomicU64::new(0));
    panel.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            // A panel closed in full screen leaves it first, so no empty space stays behind.
            if panel_to_hide.is_fullscreen().unwrap_or(false) {
                let _ = panel_to_hide.set_fullscreen(false);
            }
            if let Err(error) = panel_to_hide.hide() {
                eprintln!("Could not hide the Lazy Worker panel: {error}");
            }
        }
        WindowEvent::Resized(physical) => {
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
    // SAFETY: The window is kept alive by the WebviewWindow and this runs on the main thread.
    let native = unsafe { &*panel.ns_window()?.cast::<NSWindow>() };
    native.orderFront(None);
    Ok(())
}

/// The frame a window had before a title bar double click zoomed it, by window label.
static ZOOMED_FROM: std::sync::Mutex<Vec<(String, NSRect)>> = std::sync::Mutex::new(Vec::new());

/// A double click on the title bar. It does what the person chose for it in the system settings: minimize,
/// nothing, or zoom. A zoom fills the visible screen at once, and the next one puts the window back. It does
/// not animate: during the system animation the page would trail behind the window and then jump.
pub fn title_bar_double_click(window: &WebviewWindow) -> tauri::Result<()> {
    let target = window.clone();
    window.run_on_main_thread(move || {
        let action = NSUserDefaults::standardUserDefaults()
            .stringForKey(ns_string!("AppleActionOnDoubleClick"))
            .map(|action| action.to_string());
        match action.as_deref() {
            Some("Minimize") => {
                let _ = target.minimize();
                return;
            }
            Some("None") => return,
            _ => {}
        }
        // A window of a fixed size, such as one that controls another device, does not zoom.
        if !target.is_resizable().unwrap_or(false) {
            return;
        }
        let Ok(pointer) = target.ns_window() else { return };
        // SAFETY: AppKit runs on the main thread here, and the WebviewWindow keeps the window alive.
        let native = unsafe { &*pointer.cast::<NSWindow>() };
        let Some(screen) = native.screen() else { return };
        let visible = screen.visibleFrame();
        let current = native.frame();
        let label = target.label().to_owned();
        let mut saved = ZOOMED_FROM.lock().unwrap_or_else(|error| error.into_inner());
        let near = |a: f64, b: f64| (a - b).abs() < 2.0;
        let zoomed = near(current.origin.x, visible.origin.x)
            && near(current.origin.y, visible.origin.y)
            && near(current.size.width, visible.size.width)
            && near(current.size.height, visible.size.height);
        let back = saved.iter().position(|(owner, _)| *owner == label);
        let frame = match (zoomed, back) {
            (true, Some(index)) => saved.remove(index).1,
            _ => {
                saved.retain(|(owner, _)| *owner != label);
                saved.push((label, current));
                visible
            }
        };
        native.setFrame_display_animate(frame, true, false);
    })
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
        let screen = Some(Size { width: 1512.0, height: 945.0 });
        let fit = |width, height| Size { width, height }.fit(screen);
        assert_eq!(fit(1200.0, 800.0), Size { width: 1200.0, height: 800.0 });
        assert_eq!(fit(400.0, 300.0), Size { width: 1040.0, height: 640.0 });
        assert_eq!(fit(3000.0, 2000.0), Size { width: 1512.0, height: 945.0 });
        // A screen smaller than the panel still gets the smallest panel.
        let small = Size { width: 3000.0, height: 2000.0 }.fit(Some(Size { width: 900.0, height: 600.0 }));
        assert_eq!(small, Size { width: 1040.0, height: 640.0 });
    }

    #[test]
    fn the_size_file_is_private_and_reads_back() {
        use std::os::unix::fs::PermissionsExt;
        let directory = crate::remote::testing::scratch("panel-size");
        let path = directory.join("window.json");
        save(&path, Size { width: 1300.0, height: 820.0 });
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let read: Size = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(read, Size { width: 1300.0, height: 820.0 });
        fs::remove_dir_all(directory).unwrap();
    }
}
