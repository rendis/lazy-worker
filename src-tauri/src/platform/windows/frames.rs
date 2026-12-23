//! Where the windows go. The app counts in logical points and Windows in pixels, with a scale of its own per screen.
//!
//! In points a screen starts where it does in pixels, and only its size is divided by its scale. A scale is never under 1,
//! so two screens never overlap in points, and a point belongs to one screen.

use crate::platform::Frame;
use std::{mem::size_of, ptr::null_mut};
use windows_sys::{
    core::BOOL,
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::{ClientToScreen, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW},
        System::Threading::GetCurrentProcessId,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::{
                GetClientRect, GetCursorPos, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, SetWindowPos, HWND_TOPMOST,
                MONITORINFOF_PRIMARY, SET_WINDOW_POS_FLAGS, SWP_NOACTIVATE, SWP_NOSIZE,
            },
        },
    },
};

/// The dots per inch at which one logical point is one pixel.
const PLAIN_DPI: f64 = 96.0;

#[derive(Clone)]
pub struct Screen {
    /// The name of Windows for it, as `\\.\DISPLAY1`.
    pub device: String,
    pub area: RECT,
    /// The area without the taskbar.
    pub work: RECT,
    pub scale: f64,
    pub primary: bool,
}

fn width(rect: &RECT) -> i32 {
    rect.right - rect.left
}

fn height(rect: &RECT) -> i32 {
    rect.bottom - rect.top
}

impl Screen {
    fn point(&self, x: i32, y: i32) -> (f64, f64) {
        let along = |at: i32, start: i32| f64::from(start) + f64::from(at - start) / self.scale;
        (along(x, self.area.left), along(y, self.area.top))
    }

    /// A rectangle of this screen in points.
    pub fn frame(&self, rect: &RECT) -> Frame {
        let (x, y) = self.point(rect.left, rect.top);
        Frame { x, y, width: f64::from(width(rect)) / self.scale, height: f64::from(height(rect)) / self.scale }
    }

    fn pixels(&self, frame: &Frame) -> RECT {
        let along = |at: f64, start: i32| start + ((at - f64::from(start)) * self.scale).round() as i32;
        let (left, top) = (along(frame.x, self.area.left), along(frame.y, self.area.top));
        let size = |points: f64| ((points * self.scale).round() as i32).max(1);
        RECT { left, top, right: left + size(frame.width), bottom: top + size(frame.height) }
    }
}

/// Every screen, the main one first.
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let (mut across, mut down) = (0, 0);
        if GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) != 0 {
            let known = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut across, &mut down) == 0;
            let end = info.szDevice.iter().position(|unit| *unit == 0).unwrap_or(info.szDevice.len());
            (*(list as *mut Vec<Screen>)).push(Screen {
                device: String::from_utf16_lossy(&info.szDevice[..end]),
                area: info.monitorInfo.rcMonitor,
                work: info.monitorInfo.rcWork,
                scale: if known { (f64::from(across) / PLAIN_DPI).max(1.0) } else { 1.0 },
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
        1
    }
    let mut list: Vec<Screen> = Vec::new();
    // SAFETY: the callback runs during the call, so the list that it fills outlives it.
    unsafe { EnumDisplayMonitors(null_mut(), std::ptr::null(), Some(add), (&raw mut list) as LPARAM) };
    list.sort_by_key(|screen| !screen.primary);
    list
}

/// How far a place is from a span, which is nothing inside it.
fn away(at: f64, start: f64, length: f64) -> f64 {
    (start - at).max(at - (start + length)).max(0.0)
}

/// The nearest screen to a pixel.
pub fn screen_at(screens: &[Screen], x: i32, y: i32) -> Option<&Screen> {
    let far = |screen: &Screen| {
        let RECT { left, top, .. } = screen.area;
        away(x.into(), left.into(), (width(&screen.area) - 1).into()) + away(y.into(), top.into(), (height(&screen.area) - 1).into())
    };
    screens.iter().min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// A pixel in points.
pub fn to_point(screens: &[Screen], x: i32, y: i32) -> Option<(f64, f64)> {
    screen_at(screens, x, y).map(|screen| screen.point(x, y))
}

/// A frame in pixels, by the screen that holds its middle, or the nearest one.
pub fn to_pixels(screens: &[Screen], frame: &Frame) -> Option<RECT> {
    let (x, y) = (frame.x + frame.width / 2.0, frame.y + frame.height / 2.0);
    let far = |screen: &Screen| {
        let area = screen.frame(&screen.area);
        away(x, area.x, area.width) + away(y, area.y, area.height)
    };
    screens.iter().min_by(|a, b| far(a).total_cmp(&far(b))).map(|screen| screen.pixels(frame))
}

pub fn pointer() -> Option<(i32, i32)> {
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: `at` outlives the call.
    (unsafe { GetCursorPos(&mut at) } != 0).then_some((at.x, at.y))
}

/// What Windows adds around the page: the border that nobody sees of a window with a shadow.
fn border(window: HWND) -> Option<RECT> {
    let (mut outer, mut inner, mut corner) = (RECT::default(), RECT::default(), POINT { x: 0, y: 0 });
    // SAFETY: the values outlive the calls. A window that is gone makes them fail.
    let read = unsafe { GetWindowRect(window, &mut outer) != 0 && GetClientRect(window, &mut inner) != 0 && ClientToScreen(window, &mut corner) != 0 };
    read.then(|| RECT {
        left: corner.x - outer.left,
        top: corner.y - outer.top,
        right: outer.right - corner.x - inner.right,
        bottom: outer.bottom - corner.y - inner.bottom,
    })
}

/// Puts the page of `window` on `target`, over the windows of other apps. False when Windows refuses.
pub fn place(window: HWND, target: &RECT, flags: SET_WINDOW_POS_FLAGS) -> bool {
    // It goes to its screen first: when the scale changes there, the window gets another size and another border.
    let put = |border: RECT, flags| {
        let (x, y) = (target.left - border.left, target.top - border.top);
        let (wide, high) = (width(target) + border.left + border.right, height(target) + border.top + border.bottom);
        // SAFETY: the call takes plain values.
        unsafe { SetWindowPos(window, HWND_TOPMOST, x, y, wide, high, flags) != 0 }
    };
    border(window).is_some_and(|border| put(border, SWP_NOSIZE | SWP_NOACTIVATE)) && border(window).is_some_and(|border| put(border, flags))
}

/// The page of `window` in pixels.
pub fn page_of(window: HWND) -> Option<RECT> {
    let (mut inner, mut corner) = (RECT::default(), POINT { x: 0, y: 0 });
    // SAFETY: as in `border`.
    let read = unsafe { GetClientRect(window, &mut inner) != 0 && ClientToScreen(window, &mut corner) != 0 };
    read.then(|| RECT { left: corner.x, top: corner.y, right: corner.x + inner.right, bottom: corner.y + inner.bottom })
}

/// The window in front, unless it is one of this app.
pub fn front_of_others() -> Option<HWND> {
    // SAFETY: `process` outlives the calls. A window that is gone leaves it at 0.
    unsafe {
        let front = GetForegroundWindow();
        let mut process = 0;
        GetWindowThreadProcessId(front, &mut process);
        (!front.is_null() && process != GetCurrentProcessId()).then_some(front)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn screen(area: [i32; 4], scale: f64) -> Screen {
        let [left, top, right, bottom] = area;
        let area = RECT { left, top, right, bottom };
        Screen { device: String::new(), area, work: RECT { bottom: bottom - 40, ..area }, scale, primary: left == 0 && top == 0 }
    }

    fn sides(rect: RECT) -> [i32; 4] {
        [rect.left, rect.top, rect.right, rect.bottom]
    }

    #[test]
    fn points_and_pixels_go_both_ways_on_screens_of_different_scales() {
        let screens = [screen([0, 0, 2560, 1440], 1.5), screen([2560, 0, 4480, 1080], 1.0), screen([-3840, -200, 0, 1960], 2.0)];
        for one in &screens {
            let frame = one.frame(&one.area);
            assert_eq!(sides(to_pixels(&screens, &frame).unwrap()), sides(one.area));
            let RECT { left, top, right, bottom } = one.area;
            for (x, y) in [(left, top), (right - 1, bottom - 1), (left + 333, top + 77)] {
                let (px, py) = to_point(&screens, x, y).unwrap();
                let dot = Frame { x: px, y: py, width: 1.0 / one.scale, height: 1.0 / one.scale };
                assert_eq!(sides(to_pixels(&screens, &dot).unwrap()), [x, y, x + 1, y + 1]);
            }
        }
        let frames = screens.each_ref().map(|one| one.frame(&one.area));
        for (index, a) in frames.iter().enumerate() {
            for b in &frames[index + 1..] {
                assert!(a.x + a.width <= b.x || b.x + b.width <= a.x, "{a:?} and {b:?} overlap");
            }
        }
    }

    #[test]
    fn a_place_off_every_screen_takes_the_nearest() {
        let screens = [screen([0, 0, 1920, 1080], 1.0), screen([1920, 0, 3840, 1080], 1.0)];
        assert_eq!(screen_at(&screens, 9000, -50).unwrap().area.left, 1920);
        assert_eq!(screen_at(&screens, 1919, 500).unwrap().area.left, 0);
        assert!(screen_at(&[], 0, 0).is_none());
    }

    #[test]
    fn this_device_has_a_main_screen() {
        let screens = screens();
        assert!(screens.first().is_none_or(|first| first.primary && first.scale >= 1.0 && width(&first.area) > 0));
    }
}
