//! The icon in the notification area of Windows. Windows has no templates, so `tray_glyph` colors the glyph
//! for the taskbar behind it.

use super::registry;
use crate::platform::{tray_glyph, tray_icon::Badges};
use tauri::tray::TrayIcon;

/// A click opens the panel and a right click the menu, as in the rest of the notification area.
pub const CLICK_OPENS_PANEL: bool = true;

/// The side of the picture. Windows scales it down to what the display asks for.
const SIDE: u32 = 32;

/// Whether the taskbar is light, which the person sets apart from the theme of the apps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    light: bool,
}

pub fn bar() -> Bar {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    Bar { light: registry::read_number(KEY, "SystemUsesLightTheme") == Some(1) }
}

pub fn draw(tray: &TrayIcon, badges: Badges, bar: Bar) -> tauri::Result<()> {
    tray.set_icon(Some(tray_glyph::picture(badges, bar.light, SIDE, 0.0)?))
}

pub fn set_visible(tray: &TrayIcon, visible: bool) -> tauri::Result<()> {
    tray.set_visible(visible)
}
