//! The panel window of Linux: a solid page under the title bar that the desktop draws.

use crate::platform::panel_window::WindowButtons;
use gtk::prelude::GtkWindowExt;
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

/// Shows the window where it was, with the focus left as it is.
pub fn show_without_focus(window: &WebviewWindow) -> tauri::Result<()> {
    let own = window.clone();
    window.run_on_main_thread(move || {
        let Ok(panel) = own.gtk_window() else { return };
        panel.set_focus_on_map(false);
        let _ = own.show();
        panel.set_focus_on_map(true);
    })
}
