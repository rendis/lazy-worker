use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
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

pub fn size_path(app: &AppHandle, file: &str) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|directory| directory.join(file))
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
    adopt(&panel, size_path(app.handle(), "window.json"), true)
}

/// Gives a window the behavior of the panel: it can be resized and zoomed, it asks for a full screen, the
/// yellow button hides it, and its size is kept in `size_file` of the app's folder and restored now. The panel
/// hides when it is closed (`hide_on_close`); a window of a device closes as any other.
pub fn adopt(window: &WebviewWindow, size_file: Option<PathBuf>, hide_on_close: bool) -> tauri::Result<()> {
    // The app lives in the menu bar, and macOS gives such a window no full screen of its own: the green
    // button would only zoom. The window asks for one.
    // SAFETY: The window is kept alive by the WebviewWindow and this runs on the main thread.
    let native = unsafe { &*window.ns_window()?.cast::<NSWindow>() };
    native.setCollectionBehavior(native.collectionBehavior() | NSWindowCollectionBehavior::FullScreenPrimary);
    // The yellow button hides the window as the red one does. The app lives in the menu bar, and a minimized
    // window would leave a tile in the Dock. `orderOut:` is the window's own action, so it needs no object of ours.
    // SAFETY: both messages go to live AppKit objects on the main thread, with the types AppKit declares.
    unsafe {
        const MINIATURIZE_BUTTON: usize = 1;
        let button: *mut objc2::runtime::AnyObject = objc2::msg_send![native, standardWindowButton: MINIATURIZE_BUTTON];
        if !button.is_null() {
            let _: () = objc2::msg_send![button, setTarget: native];
            let _: () = objc2::msg_send![button, setAction: objc2::sel!(orderOut:)];
        }
    }
    let path = size_file;
    if let Some(path) = &path {
        restore(window, path);
    }

    let panel_to_hide = window.clone();
    // Each resize gets a number. Only the last one of a drag saves, after `SAVE_DELAY`.
    let resizes = Arc::new(AtomicU64::new(0));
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
