use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask};
use objc2_foundation::NSRect;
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
use tauri::{App, AppHandle, Emitter, Error, LogicalSize, Manager, WebviewWindow, WindowEvent};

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

/// The event that tells a page where macOS drew its window buttons (`WindowButtons`).
const BUTTONS_EVENT: &str = "window-buttons";

/// Where macOS drew the window buttons, in points of the page: the vertical center of the buttons from the top of
/// the window, and the right edge of the zoom button. The title bar places its controls from it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct WindowButtons {
    center: f64,
    end: f64,
}

impl WindowButtons {
    /// From the frames of the close and zoom buttons in a view of `height` points, whose origin is at its top when
    /// it is `flipped` and at its bottom otherwise.
    fn from_frames(close: NSRect, zoom: NSRect, height: f64, flipped: bool) -> Self {
        let top = |frame: NSRect| if flipped { frame.origin.y } else { height - frame.origin.y - frame.size.height };
        let upper = top(close).min(top(zoom));
        let lower = (top(close) + close.size.height).max(top(zoom) + zoom.size.height);
        let end = (close.origin.x + close.size.width).max(zoom.origin.x + zoom.size.width);
        Self { center: (upper + lower) / 2.0, end }
    }

    /// Where the buttons of this window are now, or `None` while they are not in it, as in full screen, where
    /// macOS moves them to a bar of its own. Runs on the main thread.
    fn measure(window: &WebviewWindow) -> Option<Self> {
        const CLOSE_BUTTON: usize = 0;
        const ZOOM_BUTTON: usize = 2;
        // SAFETY: The window is kept alive by the WebviewWindow, this runs on the main thread, and each message goes
        // to a live AppKit object with the types AppKit declares. A window button is an NSView.
        unsafe {
            let native = &*window.ns_window().ok()?.cast::<NSWindow>();
            if native.styleMask().contains(NSWindowStyleMask::FullScreen) {
                return None;
            }
            let content = native.contentView()?;
            let button = |kind: usize| -> Option<Retained<NSView>> {
                let button: Option<Retained<NSView>> = objc2::msg_send![native, standardWindowButton: kind];
                button.filter(|button| button.window().is_some_and(|owner| std::ptr::eq(&*owner, native)))
            };
            let (close, zoom) = (button(CLOSE_BUTTON)?, button(ZOOM_BUTTON)?);
            let frame = |button: &NSView| content.convertRect_fromView(button.bounds(), Some(button));
            Some(Self::from_frames(frame(&close), frame(&zoom), content.bounds().size.height, content.isFlipped()))
        }
    }
}

/// Tells the page of `window` where its window buttons are, when they are in it. It measures on the main thread,
/// after macOS has placed them. `last` keeps what was sent, so an unchanged place is not sent again.
pub fn send_window_buttons(window: &WebviewWindow, last: Option<Arc<Mutex<Option<WindowButtons>>>>) {
    let target = window.clone();
    let _ = window.run_on_main_thread(move || {
        let Some(buttons) = WindowButtons::measure(&target) else {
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

/// The material behind a panel window: Liquid Glass from macOS 26, and the window background material of
/// `NSVisualEffectView` before it, which Tauri takes when the system has no Liquid Glass. It follows the
/// appearance of the window, which the theme chosen in the app sets.
fn glass() -> tauri::utils::config::WindowEffectsConfig {
    use tauri::window::{Effect, EffectState, EffectsBuilder};
    EffectsBuilder::new()
        .effects([Effect::LiquidGlassRegular, Effect::UnderWindowBackground])
        .state(EffectState::FollowsWindowActiveState)
        .build()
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

/// Asks for a full-screen space and makes the yellow button hide the window. Runs on the main thread.
fn native_setup(window: &WebviewWindow) {
    // The app lives in the menu bar, and macOS gives such a window no full screen of its own: the green
    // button would only zoom. The window asks for one.
    // SAFETY: The window is kept alive by the WebviewWindow and this runs on the main thread.
    let Ok(pointer) = window.ns_window() else { return };
    let native = unsafe { &*pointer.cast::<NSWindow>() };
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
}

/// Gives a window the behavior of the panel: it can be resized and zoomed, it asks for a full screen, the
/// yellow button hides it, and its size is kept in `size_file` of the app's folder and restored now. The panel
/// hides when it is closed (`hide_on_close`); a window of a device closes as any other.
pub fn adopt(window: &WebviewWindow, size_file: Option<PathBuf>, hide_on_close: bool) -> tauri::Result<()> {
    // The window is made transparent, and its page draws on this material with translucent colors.
    window.set_effects(glass())?;
    // AppKit refuses these calls off the main thread, and a device window is made from a request thread.
    let target = window.clone();
    window.run_on_main_thread(move || native_setup(&target))?;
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
    fn the_window_buttons_measure_from_the_top_in_either_coordinate_system() {
        use objc2_foundation::{NSPoint, NSSize};
        let rect = |x, y| NSRect::new(NSPoint::new(x, y), NSSize::new(14.0, 16.0));
        // A view of 640 points with its origin at the bottom: a button 15 points from the top has y = 640 - 15 - 16.
        let bottom = WindowButtons::from_frames(rect(14.0, 609.0), rect(54.0, 609.0), 640.0, false);
        assert_eq!(bottom, WindowButtons { center: 23.0, end: 68.0 });
        // The same buttons in a flipped view.
        let flipped = WindowButtons::from_frames(rect(14.0, 15.0), rect(54.0, 15.0), 640.0, true);
        assert_eq!(flipped, bottom);
        // Buttons that are not level give the center of the band that holds them both.
        let uneven = WindowButtons::from_frames(rect(14.0, 14.0), rect(54.0, 16.0), 640.0, true);
        assert_eq!(uneven, WindowButtons { center: 23.0, end: 68.0 });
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
