//! The native side of the panel and of a window that controls a device: its material, its buttons, and how it shows.

use serde::Serialize;

pub use super::imp::panel_window::{keeps_size, material, measure_buttons, prepare, show_with_focus, show_without_focus};

/// Where the system drew the window buttons, in points of the page: the vertical center of the buttons from the top of
/// the window, and the right edge of the zoom button. The title bar places its controls from it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct WindowButtons {
    pub center: f64,
    pub end: f64,
}
