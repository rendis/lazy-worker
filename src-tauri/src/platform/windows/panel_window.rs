//! The panel window of Windows: a solid page under the title bar that the system draws.

use crate::platform::panel_window::WindowButtons;
use tauri::{utils::config::WindowEffectsConfig, WebviewWindow};
use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE};

/// None: Windows 10 has no Mica, and the page is solid on both.
pub fn material() -> WindowEffectsConfig {
    WindowEffectsConfig::default()
}

/// The page places nothing by the buttons, because they are in the title bar of the system.
pub fn measure_buttons(_: &WebviewWindow) -> Option<WindowButtons> {
    None
}

pub fn prepare(_: &WebviewWindow) {}

/// Whether the size of the window now is the one the person gave it. A maximized window goes back to the one it had.
pub fn keeps_size(window: &WebviewWindow) -> bool {
    !window.is_maximized().unwrap_or(false) && !window.is_minimized().unwrap_or(false)
}

/// Shows the window in front of the rest, with the keyboard.
pub fn show_with_focus(window: &WebviewWindow) -> tauri::Result<()> {
    window.show()?;
    window.set_focus()
}

/// Shows the window where it was, with the focus left as it is.
pub fn show_without_focus(window: &WebviewWindow) -> tauri::Result<()> {
    // SAFETY: the handle belongs to a window that the caller keeps alive.
    unsafe { ShowWindow(window.hwnd()?.0, SW_SHOWNOACTIVATE) };
    Ok(())
}
