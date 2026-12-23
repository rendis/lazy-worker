//! The panel window of Linux: a solid page under the title bar that the desktop draws.

use crate::platform::panel_window::WindowButtons;
use gtk::prelude::{Cast, GtkWindowExt, WidgetExt};
use tauri::{utils::config::WindowEffectsConfig, WebviewWindow};

/// None: no desktop shows a program what is behind its window.
pub fn material() -> WindowEffectsConfig {
    WindowEffectsConfig::default()
}

/// The page places nothing by the buttons, because they are in the title bar of the desktop.
pub fn measure_buttons(_: &WebviewWindow) -> Option<WindowButtons> {
    None
}

pub fn prepare(_: &WebviewWindow) {}

/// Whether the size of the window now is the one the person gave it.
pub fn keeps_size(window: &WebviewWindow) -> bool {
    !window.is_maximized().unwrap_or(false) && !window.is_minimized().unwrap_or(false) && !window.is_fullscreen().unwrap_or(false)
}

/// Shows the window in front of the rest. The request that Tauri sends does not say when the person asked, so the desktop
/// leaves the window behind the one in use and only tells that it is ready.
pub fn show_with_focus(window: &WebviewWindow) -> tauri::Result<()> {
    let own = window.clone();
    window.run_on_main_thread(move || {
        if let Ok(window) = own.gtk_window() {
            super::window::present(window.upcast_ref());
        }
    })
}

/// Shows the window where it was, with the focus left as it is.
pub fn show_without_focus(window: &WebviewWindow) -> tauri::Result<()> {
    let own = window.clone();
    window.run_on_main_thread(move || {
        let Ok(panel) = own.gtk_window() else { return };
        panel.set_focus_on_map(false);
        panel.show_all();
        panel.set_focus_on_map(true);
    })
}
