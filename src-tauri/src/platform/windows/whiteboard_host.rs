//! The Windows adapter of `WhiteboardHost`.
//!
//! The windows of Boards stay over the ones of other apps, and the bar over the rest of them: Windows raises a window that
//! gets a click, so each other window answers that it goes under the bar (`WM_WINDOWPOSCHANGING`).

mod capture;
mod keyboard;
mod share;
mod watch;

use super::{frames, launcher_window::dress_floating};
use crate::platform::{
    whiteboard_host::{DisplayGeometry, HostEvent, HostWatch, OverlayInputMode, PointerPosition, WhiteboardHost},
    Code, Frame, Look, Native,
};
use std::{
    ffi::c_void,
    ptr::null_mut,
    sync::{
        atomic::{AtomicPtr, Ordering},
        Arc,
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetWindowLongPtrW, IsWindowVisible, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, ShowWindow, GWL_EXSTYLE, LWA_ALPHA,
            SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, WINDOWPOS, WM_NCDESTROY, WM_WINDOWPOSCHANGING, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_EX_TRANSPARENT,
        },
    },
};

const FAILED: Code = "whiteboardHostFailed";
/// The number of our procedure on a window. Another one of the same window has its own.
const UNDER_BAR: usize = 0x4C57;

/// The window of the bar, for the windows that go under it.
static BAR: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

/// The thread that makes the adapter owns the windows: `main` makes it before the event loop starts there.
pub fn adapter() -> Arc<dyn WhiteboardHost> {
    // SAFETY: the call takes nothing.
    Arc::new(Host { main: unsafe { GetCurrentThreadId() }, previous: AtomicPtr::new(null_mut()) })
}

struct Host {
    main: u32,
    /// The window of another app that had the keyboard last.
    previous: AtomicPtr<c_void>,
}

unsafe extern "system" fn under_bar(window: HWND, message: u32, wide: WPARAM, long: LPARAM, _: usize, _: usize) -> LRESULT {
    match message {
        WM_WINDOWPOSCHANGING => {
            let bar = BAR.load(Ordering::Relaxed);
            let order = &mut *(long as *mut WINDOWPOS);
            if order.flags & SWP_NOZORDER == 0 && !bar.is_null() && IsWindowVisible(bar) != 0 {
                order.hwndInsertAfter = bar;
            }
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(window, Some(under_bar), UNDER_BAR);
        }
        _ => {}
    }
    DefSubclassProc(window, message, wide, long)
}

fn go_under_bar(window: HWND) -> Result<(), Code> {
    // SAFETY: the caller has a live window of this thread, and the procedure lives as long as the program.
    (unsafe { SetWindowSubclass(window, Some(under_bar), UNDER_BAR, 0) } != 0).then_some(()).ok_or(FAILED)
}

fn set_style(window: HWND, bits: u32, on: bool) {
    // SAFETY: the calls take plain values.
    unsafe {
        let now = GetWindowLongPtrW(window, GWL_EXSTYLE);
        let next = if on { now | bits as isize } else { now & !(bits as isize) };
        if next != now {
            SetWindowLongPtrW(window, GWL_EXSTYLE, next);
        }
    }
}

/// Lets the clicks through to what is behind. Windows shows a layered window only once it has its opacity.
fn pass_through(window: HWND, on: bool) {
    set_style(window, WS_EX_LAYERED | WS_EX_TRANSPARENT, on);
    if on {
        // SAFETY: the call takes plain values.
        unsafe { SetLayeredWindowAttributes(window, 0, u8::MAX, LWA_ALPHA) };
    }
}

fn hide(window: HWND) {
    // SAFETY: the call takes plain values.
    unsafe { ShowWindow(window, SW_HIDE) };
}

fn show(window: HWND, frame: &Frame) -> Result<(), Code> {
    let target = frames::to_pixels(&frames::screens(), frame).ok_or(FAILED)?;
    frames::place(window, &target, SWP_SHOWWINDOW | SWP_NOACTIVATE).then_some(()).ok_or(FAILED)
}

/// A name that a window label can hold: `display-1` from `\\.\DISPLAY1`.
fn display_id(device: &str) -> String {
    format!("display-{}", device.chars().filter(char::is_ascii_digit).collect::<String>())
}

impl WhiteboardHost for Host {
    fn is_main_thread(&self) -> bool {
        // SAFETY: the call takes nothing.
        unsafe { GetCurrentThreadId() == self.main }
    }

    fn displays(&self) -> Vec<DisplayGeometry> {
        frames::screens()
            .iter()
            .map(|screen| {
                let (whole, work, id) = (screen.frame(&screen.area), screen.frame(&screen.work), display_id(&screen.device));
                DisplayGeometry {
                    name: id.replace("display-", "Display "),
                    id,
                    x: whole.x,
                    y: whole.y,
                    width: whole.width,
                    height: whole.height,
                    visible_x: work.x,
                    visible_y: work.y,
                    visible_width: work.width,
                    visible_height: work.height,
                    scale: screen.scale,
                    primary: screen.primary,
                }
            })
            .collect()
    }

    fn pointer_location(&self) -> Option<PointerPosition> {
        let (x, y) = frames::pointer()?;
        frames::to_point(&frames::screens(), x, y).map(|(x, y)| PointerPosition { x, y })
    }

    fn place_of_pixel(&self, x: i32, y: i32, _: f64) -> PointerPosition {
        let (x, y) = frames::to_point(&frames::screens(), x, y).unwrap_or((x.into(), y.into()));
        PointerPosition { x, y }
    }

    fn remember_previous_app(&self) {
        if let Some(window) = frames::front_of_others() {
            self.previous.store(window, Ordering::Relaxed);
        }
    }

    fn restore_previous_app(&self) {
        let window = self.previous.load(Ordering::Relaxed);
        if !window.is_null() {
            // SAFETY: a window that is gone only makes the call fail.
            unsafe { SetForegroundWindow(window) };
        }
    }

    fn forget_previous_app(&self) {
        self.previous.store(null_mut(), Ordering::Relaxed);
    }

    fn dress_overlay(&self, native: Native) -> Result<(), Code> {
        dress_floating(native.window, false);
        pass_through(native.window, true);
        go_under_bar(native.window)
    }

    fn configure_overlay(&self, native: Native, frame: Frame, mode: OverlayInputMode) -> Result<(), Code> {
        let window = native.window;
        if mode == OverlayInputMode::Hidden {
            hide(window);
            return Ok(());
        }
        let draws = mode == OverlayInputMode::Interactive;
        pass_through(window, !draws);
        show(window, &frame)?;
        if draws {
            // SAFETY: the caller has a live window.
            unsafe { SetForegroundWindow(window) };
        }
        Ok(())
    }

    fn dress_controls(&self, native: Native) -> Result<Look, Code> {
        dress_floating(native.window, false);
        // A click on the bar leaves the keyboard where it is.
        set_style(native.window, WS_EX_NOACTIVATE, true);
        BAR.store(native.window, Ordering::Relaxed);
        keyboard::keep_out_of_bar();
        Ok(Look::Plain)
    }

    fn configure_controls(&self, native: Native, frame: Frame, visible: bool) -> Result<(), Code> {
        if visible {
            show(native.window, &frame)
        } else {
            hide(native.window);
            Ok(())
        }
    }

    fn dress_board(&self, native: Native) -> Result<Look, Code> {
        dress_floating(native.window, true);
        go_under_bar(native.window)?;
        Ok(Look::Plain)
    }

    fn configure_board(&self, native: Native, frame: Frame, visible: bool, focus: bool) -> Result<(), Code> {
        if !visible {
            hide(native.window);
            return Ok(());
        }
        show(native.window, &frame)?;
        if focus {
            // SAFETY: the caller has a live window.
            unsafe { SetForegroundWindow(native.window) };
        }
        Ok(())
    }

    fn restore(&self, native: Native) -> Result<(), Code> {
        if BAR.compare_exchange(native.window, null_mut(), Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            keyboard::let_bar_go();
        }
        Ok(())
    }

    fn watch(&self, on_event: Box<dyn Fn(HostEvent) + Send + Sync>) -> Result<Box<dyn HostWatch>, Code> {
        watch::start(on_event)
    }

    fn share_png(&self, app: &tauri::AppHandle, bytes: Vec<u8>) -> Result<(), Code> {
        share::open(app, bytes)
    }

    fn capture_rect_png(&self, frame: Frame) -> Result<Vec<u8>, Code> {
        if !(frame.width > 0.0 && frame.height > 0.0 && frame.x.is_finite() && frame.y.is_finite()) {
            return Err("badRequest");
        }
        capture::png(&frames::to_pixels(&frames::screens(), &frame).ok_or("captureFailed")?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_of_a_display_can_be_part_of_a_window_label() {
        assert_eq!(display_id(r"\\.\DISPLAY1"), "display-1");
        assert_eq!(display_id(r"\\.\DISPLAY12"), "display-12");
    }

    #[test]
    fn only_the_thread_that_made_it_is_the_one_of_the_windows() {
        let host = adapter();
        assert!(host.is_main_thread());
        assert!(!std::thread::spawn(move || host.is_main_thread()).join().unwrap());
    }
}
