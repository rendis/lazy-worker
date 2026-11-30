//! The window that floats over a meeting. It stays above other windows on every desktop, takes no keyboard focus, is
//! never saved by the system for restoring, and wears the system's glass material, so the person reads it without
//! leaving the call. The adapter dresses a window that the app made; it names no framework in these terms.

use super::Code;
use std::ffi::c_void;

/// The corner radius of the window in points. The page draws the same one.
pub const RADIUS: f64 = 16.0;

/// A window and its web view as the system made them. Only an adapter reads them, and only on the thread that owns
/// windows.
#[derive(Clone, Copy, Debug)]
pub struct Native {
    pub window: *mut c_void,
    pub view: *mut c_void,
}

// SAFETY: the pointers are only handed from one thread to the one that owns windows, where an adapter uses them.
unsafe impl Send for Native {}

/// The material that the window got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    /// The system's newest glass (macOS 26).
    Glass,
    /// The system's blurred material of older systems.
    Blur,
    /// No material: the page draws a solid background.
    Plain,
}

pub trait FloatingWindow: Send + Sync {
    /// Dresses `window`. Call it from the thread that owns windows. It answers the material that the system gave.
    fn float(&self, window: Native) -> Result<Look, Code>;

    /// Shows or hides the window without taking focus and without bringing the app forward. Call it from the thread
    /// that owns windows.
    fn present(&self, window: Native, visible: bool) -> Result<(), Code>;

    /// Gives the window back to the framework as it made it, so that closing it is the ordinary close. Call it from
    /// the thread that owns windows, right before the window closes.
    fn restore(&self, window: Native) -> Result<(), Code>;
}
