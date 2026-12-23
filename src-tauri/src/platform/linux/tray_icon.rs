//! The icon in the top bar of the desktop, through the indicators that Ubuntu shows. A click always opens its menu.

use crate::platform::{tray_glyph, tray_icon::Badges};
use tauri::tray::TrayIcon;

pub const CLICK_OPENS_PANEL: bool = false;

/// The side of the picture, which the desktop scales down, and the room that its neighbors leave around their glyphs.
const SIDE: u32 = 64;
const INSET: f64 = 7.0;

/// The top bar of GNOME is dark in both themes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bar;

pub fn bar() -> Bar {
    Bar
}

pub fn draw(tray: &TrayIcon, badges: Badges, _: Bar) -> tauri::Result<()> {
    tray.set_icon(Some(tray_glyph::picture(badges, false, SIDE, INSET)?))
}

pub fn set_visible(tray: &TrayIcon, visible: bool) -> tauri::Result<()> {
    tray.set_visible(visible)
}
