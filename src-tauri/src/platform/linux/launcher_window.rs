//! The Linux adapter of `LauncherWindow`. The desktop gives the keyboard back to the window that had it when the launcher
//! hides, so nothing here remembers it.

use super::window;
use crate::platform::{Code, LauncherWindow, Look, Native};
use gtk::{gdk, prelude::*};
use std::sync::Arc;

const FAILED: Code = "launcherWindowFailed";
/// Where the top of the window goes, as a part of the height of the screen.
const TOP_FRACTION: f64 = 0.18;
const MARGIN: i32 = 16;

pub fn adapter() -> Arc<dyn LauncherWindow> {
    Arc::new(Launcher)
}

struct Launcher;

/// The place in the upper part of a screen: left, top, width and height.
fn spot(area: &gdk::Rectangle, width: i32, height: i32) -> (i32, i32, i32, i32) {
    let (width, height) = (width.min(area.width() - MARGIN * 2), height.min(area.height() - MARGIN * 2));
    let top = ((f64::from(area.height()) * TOP_FRACTION) as i32).min(area.height() - MARGIN - height);
    (area.x() + (area.width() - width) / 2, area.y() + top, width, height)
}

impl LauncherWindow for Launcher {
    fn dress(&self, native: Native) -> Result<Look, Code> {
        let window = window::of(native);
        // A window that the person cannot resize would not follow `resize` either.
        window.set_resizable(true);
        window.set_type_hint(gdk::WindowTypeHint::Dialog);
        window.set_skip_pager_hint(true);
        window.stick();
        Ok(Look::Plain)
    }

    fn show(&self, native: Native, width: f64, height: f64) -> Result<(), Code> {
        let window = window::of(native);
        let (x, y, width, height) = spot(&window::work_area().ok_or(FAILED)?, width.round() as i32, height.round() as i32);
        window.resize(width, height);
        window.move_(x, y);
        window.show_all();
        window.present_with_time(gdk::ffi::GDK_CURRENT_TIME as u32);
        Ok(())
    }

    fn resize(&self, native: Native, height: f64) -> Result<(), Code> {
        let window = window::of(native);
        let area = window::work_area().ok_or(FAILED)?;
        let ((width, now), (_, top)) = (window.size(), window.position());
        let height = (height.round() as i32).min(area.y() + area.height() - MARGIN - top);
        if height != now {
            window.resize(width, height);
        }
        Ok(())
    }

    fn hide(&self, native: Native, _: bool) -> Result<(), Code> {
        window::of(native).hide();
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
        assert_eq!(spot(&gdk::Rectangle::new(-1920, 0, 1920, 1080), 640, 420), (-1280, 194, 640, 420));
        assert_eq!(spot(&gdk::Rectangle::new(0, 32, 600, 440), 640, 420), (16, 48, 568, 408));
    }
}
