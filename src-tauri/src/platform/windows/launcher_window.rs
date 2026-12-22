//! The Windows adapter of `LauncherWindow`. All calls run on the thread that owns windows.
//!
//! Windows gives the keyboard to the process that got the last input, so the press of the shortcut lets the launcher take
//! it (`SetForegroundWindow`), and the launcher gives it back while it still has it.

use crate::platform::{Code, LauncherWindow, Look, Native};
use std::{
    ffi::c_void,
    mem::size_of,
    ptr::null_mut,
    sync::{
        atomic::{AtomicPtr, Ordering},
        Arc,
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::{
        Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND},
        Gdi::{GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST},
    },
    System::Threading::GetCurrentProcessId,
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            GetClientRect, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, SetForegroundWindow, SetWindowLongPtrW,
            SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
            WS_EX_TOOLWINDOW,
        },
    },
};

const FAILED: Code = "launcherWindowFailed";
/// Where the top of the window goes, as a part of the height of the screen.
const TOP_FRACTION: f64 = 0.18;
const MARGIN: f64 = 16.0;
/// The dots per inch at which one logical point is one pixel.
const PLAIN_DPI: f64 = 96.0;

pub fn adapter() -> Arc<dyn LauncherWindow> {
    Arc::new(Launcher { previous: AtomicPtr::new(null_mut()) })
}

struct Launcher {
    /// The window that had the keyboard before.
    previous: AtomicPtr<c_void>,
}

fn work_area(screen: HMONITOR) -> Option<RECT> {
    // SAFETY: the struct is plain data, and `info` says its own size and outlives the call.
    unsafe {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..std::mem::zeroed() };
        (GetMonitorInfoW(screen, &mut info) != 0).then_some(info.rcWork)
    }
}

/// The screen with the pointer.
fn active_area() -> Option<RECT> {
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: `at` outlives the call. With no pointer to read, it stays on the main screen.
    let screen = unsafe {
        GetCursorPos(&mut at);
        MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST)
    };
    work_area(screen)
}

/// The pixels of a logical point on the screen where the window is.
fn scale(window: HWND) -> f64 {
    // SAFETY: the caller has a live window.
    match unsafe { GetDpiForWindow(window) } {
        0 => 1.0,
        dpi => f64::from(dpi) / PLAIN_DPI,
    }
}

/// The place and size in pixels, in the upper part of `area`.
fn place(area: &RECT, scale: f64, width: f64, height: f64) -> (i32, i32, i32, i32) {
    let (wide, high, margin) = (f64::from(area.right - area.left), f64::from(area.bottom - area.top), MARGIN * scale);
    let width = (width * scale).min(wide - margin * 2.0);
    let height = (height * scale).min(high - margin * 2.0);
    let top = (high * TOP_FRACTION).min(high - margin - height);
    (area.left + ((wide - width) / 2.0).round() as i32, area.top + top.round() as i32, width.round() as i32, height.round() as i32)
}

/// What Windows adds around the page: the border that nobody sees of a window with a shadow.
fn border(window: HWND) -> Option<(i32, i32)> {
    let (mut outer, mut inner) = (RECT::default(), RECT::default());
    // SAFETY: the rectangles outlive the calls.
    let read = unsafe { GetWindowRect(window, &mut outer) != 0 && GetClientRect(window, &mut inner) != 0 };
    read.then(|| (outer.right - outer.left - inner.right, outer.bottom - outer.top - inner.bottom))
}

fn is_ours(window: HWND) -> bool {
    let mut process = 0;
    // SAFETY: `process` outlives the call. A window that is gone leaves it at 0.
    unsafe {
        GetWindowThreadProcessId(window, &mut process);
        process == GetCurrentProcessId()
    }
}

impl LauncherWindow for Launcher {
    /// Windows 11 rounds the corners. Windows 10 does not know the attribute, and its windows are square.
    fn dress(&self, native: Native) -> Result<Look, Code> {
        let corners = DWMWCP_ROUND;
        // SAFETY: the caller has a live window, and `corners` outlives the call that is told its size.
        unsafe {
            SetWindowLongPtrW(native.window, GWL_EXSTYLE, GetWindowLongPtrW(native.window, GWL_EXSTYLE) | WS_EX_TOOLWINDOW as isize);
            DwmSetWindowAttribute(
                native.window,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&raw const corners).cast(),
                size_of_val(&corners) as u32,
            );
        }
        Ok(Look::Plain)
    }

    fn show(&self, native: Native, width: f64, height: f64) -> Result<(), Code> {
        let window = native.window;
        // SAFETY: the calls take plain values and a live window.
        unsafe {
            let front = GetForegroundWindow();
            self.previous.store(if front.is_null() || is_ours(front) { null_mut() } else { front }, Ordering::Relaxed);
            let area = active_area().ok_or(FAILED)?;
            // It goes to its screen first, because each screen has a scale of its own.
            SetWindowPos(window, HWND_TOPMOST, area.left, area.top, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            let (x, y, width, height) = place(&area, scale(window), width, height);
            let (sides, ends) = border(window).ok_or(FAILED)?;
            if SetWindowPos(window, HWND_TOPMOST, x - sides / 2, y, width + sides, height + ends, SWP_SHOWWINDOW) == 0 {
                return Err(FAILED);
            }
            SetForegroundWindow(window);
        }
        Ok(())
    }

    fn resize(&self, native: Native, height: f64) -> Result<(), Code> {
        let window = native.window;
        // SAFETY: as in `show`, and `now` outlives the call.
        unsafe {
            let mut now = RECT::default();
            if GetWindowRect(window, &mut now) == 0 {
                return Err(FAILED);
            }
            let area = work_area(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST)).ok_or(FAILED)?;
            let scale = scale(window);
            let room = f64::from(area.bottom - now.top) - MARGIN * scale;
            let (_, ends) = border(window).ok_or(FAILED)?;
            let height = (height * scale).min(room).round() as i32 + ends;
            if height == now.bottom - now.top {
                return Ok(());
            }
            let moved = SetWindowPos(window, null_mut(), 0, 0, now.right - now.left, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            (moved != 0).then_some(()).ok_or(FAILED)
        }
    }

    fn hide(&self, native: Native, restore_previous: bool) -> Result<(), Code> {
        let previous = self.previous.swap(null_mut(), Ordering::Relaxed);
        // SAFETY: as in `show`. A previous window that is gone only makes its call fail.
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
    use super::*;

    #[test]
    fn the_launcher_goes_to_the_upper_part_of_the_screen_and_always_fits() {
        let screen = RECT { left: -1920, top: 0, right: 0, bottom: 1040 };
        assert_eq!(place(&screen, 1.0, 640.0, 420.0), (-1280, 187, 640, 420));
        assert_eq!(place(&screen, 1.5, 640.0, 420.0), (-1440, 187, 960, 630));
        let small = RECT { left: 0, top: 0, right: 600, bottom: 400 };
        assert_eq!(place(&small, 1.0, 640.0, 420.0), (16, 16, 568, 368));
    }
}
