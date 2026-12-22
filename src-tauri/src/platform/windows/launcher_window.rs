//! The Windows adapter of `LauncherWindow`. All calls run on the thread that owns windows.
//!
//! Windows gives the keyboard to the process that got the last input, so the press of the shortcut lets the launcher take
//! it (`SetForegroundWindow`), and the launcher gives it back while it still has it.

use super::frames::{self, Screen};
use crate::platform::{Code, Frame, LauncherWindow, Look, Native};
use std::{
    ffi::c_void,
    ptr::null_mut,
    sync::{
        atomic::{AtomicPtr, Ordering},
        Arc,
    },
};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND},
    UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowLongPtrW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, GWL_EXSTYLE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
        WS_EX_TOOLWINDOW,
    },
};

const FAILED: Code = "launcherWindowFailed";
/// Where the top of the window goes, as a part of the height of the screen.
const TOP_FRACTION: f64 = 0.18;
const MARGIN: f64 = 16.0;

pub fn adapter() -> Arc<dyn LauncherWindow> {
    Arc::new(Launcher { previous: AtomicPtr::new(null_mut()) })
}

struct Launcher {
    /// The window that had the keyboard before.
    previous: AtomicPtr<c_void>,
}

/// Keeps a window out of the taskbar and of Alt+Tab, and says whether its corners are round. Windows 10 does not know the attribute, and its
/// windows are square.
pub(super) fn dress_floating(window: HWND, round: bool) {
    let corners = if round { DWMWCP_ROUND } else { DWMWCP_DONOTROUND };
    // SAFETY: the caller has a live window, and `corners` outlives the call that is told its size.
    unsafe {
        SetWindowLongPtrW(window, GWL_EXSTYLE, GetWindowLongPtrW(window, GWL_EXSTYLE) | WS_EX_TOOLWINDOW as isize);
        DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&raw const corners).cast(), size_of_val(&corners) as u32);
    }
}

/// The place in the upper part of a screen, without its taskbar.
fn spot(screen: &Screen, width: f64, height: f64) -> Frame {
    let area = screen.frame(&screen.work);
    let (width, height) = (width.min(area.width - MARGIN * 2.0), height.min(area.height - MARGIN * 2.0));
    let top = (area.height * TOP_FRACTION).min(area.height - MARGIN - height);
    Frame { x: area.x + ((area.width - width) / 2.0).round(), y: area.y + top.round(), width, height }
}

impl LauncherWindow for Launcher {
    fn dress(&self, native: Native) -> Result<Look, Code> {
        dress_floating(native.window, true);
        Ok(Look::Plain)
    }

    fn show(&self, native: Native, width: f64, height: f64) -> Result<(), Code> {
        self.previous.store(frames::front_of_others().unwrap_or(null_mut()), Ordering::Relaxed);
        let screens = frames::screens();
        let (x, y) = frames::pointer().unwrap_or_default();
        let screen = frames::screen_at(&screens, x, y).ok_or(FAILED)?;
        let target = frames::to_pixels(&screens, &spot(screen, width, height)).ok_or(FAILED)?;
        if !frames::place(native.window, &target, SWP_SHOWWINDOW) {
            return Err(FAILED);
        }
        // SAFETY: the caller has a live window.
        unsafe { SetForegroundWindow(native.window) };
        Ok(())
    }

    fn resize(&self, native: Native, height: f64) -> Result<(), Code> {
        let screens = frames::screens();
        let mut target = frames::page_of(native.window).ok_or(FAILED)?;
        let screen = frames::screen_at(&screens, target.left, target.top).ok_or(FAILED)?;
        let lowest = screen.work.bottom - (MARGIN * screen.scale).round() as i32;
        let bottom = (target.top + (height * screen.scale).round() as i32).min(lowest);
        if bottom != target.bottom {
            target.bottom = bottom;
            frames::place(native.window, &target, SWP_NOACTIVATE).then_some(()).ok_or(FAILED)?;
        }
        Ok(())
    }

    fn hide(&self, native: Native, restore_previous: bool) -> Result<(), Code> {
        let previous = self.previous.swap(null_mut(), Ordering::Relaxed);
        // SAFETY: the calls take live windows. A previous window that is gone only makes its call fail.
        unsafe {
            // Only the process in front may hand the keyboard over, so it goes before the window does.
            if restore_previous && !previous.is_null() && GetForegroundWindow() == native.window {
                SetForegroundWindow(previous);
            }
            ShowWindow(native.window, SW_HIDE);
        }
        Ok(())
    }

    fn restore(&self, _: Native) -> Result<(), Code> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{super::frames::tests::screen, *};

    #[test]
    fn the_launcher_goes_to_the_upper_part_of_the_screen_and_always_fits() {
        let at = |area, scale| {
            let Frame { x, y, width, height } = spot(&screen(area, scale), 640.0, 420.0);
            [x, y, width, height]
        };
        assert_eq!(at([-1920, 0, 0, 1080], 1.0), [-1280.0, 187.0, 640.0, 420.0]);
        assert_eq!(at([0, 0, 600, 440], 1.0), [16.0, 16.0, 568.0, 368.0]);
        assert_eq!(at([0, 0, 2880, 1840], 2.0), [400.0, 162.0, 640.0, 420.0]);
    }
}
