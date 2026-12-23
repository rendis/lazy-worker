//! The native window behind a Tauri window. Windows has no adapter of `FloatingWindow` yet.

use crate::platform::{meeting_window::Native, Code};
use std::ptr::null_mut;

const FAILED: Code = "windowFailed";

/// Runs `run` with the native window of `window`, on the thread that owns windows. The web view takes the focus by itself
/// when its window gets it, so there is no pointer to it.
pub fn with_native(window: &tauri::WebviewWindow, run: impl FnOnce(Native) + Send + 'static) -> Result<(), Code> {
    let own = window.clone();
    window
        .run_on_main_thread(move || {
            if let Ok(handle) = own.hwnd() {
                run(Native { window: handle.0, view: null_mut() });
            }
        })
        .map_err(|_| FAILED)
}
