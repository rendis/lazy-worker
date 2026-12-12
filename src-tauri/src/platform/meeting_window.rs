//! The window that floats over a meeting. It stays above other windows on every desktop, takes keyboard focus only to edit notes, is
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

/// Where a window goes and how large it is, in logical points from the top left of the main screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub trait FloatingWindow: Send + Sync {
    /// Dresses `window`. Call it from the thread that owns windows. It answers the material that the system gave.
    fn float(&self, window: Native) -> Result<Look, Code>;

    /// Shows or hides the window without taking focus and without bringing the app forward. Call it from the thread
    /// that owns windows.
    fn present(&self, window: Native, visible: bool) -> Result<(), Code>;

    /// Give the editor keyboard input while the person is writing, without activating the rest of the app.
    fn edit_notes(&self, window: Native, editing: bool) -> Result<(), Code>;

    /// Change the opacity of the entire floating window, including its material.
    fn set_opacity(&self, window: Native, opacity: u8) -> Result<(), Code>;

    /// Moves and sizes the window to `frame` (logical points, from the top left of the main screen) in a glide of a fixed
    /// time, so a change of shape never jumps, and calls `done` on the same thread when it ends: a size limit that the
    /// new shape needs goes on then, since the framework resizes a window at once to meet a new limit. Call it from the
    /// thread that owns windows. `done` is not called on an error.
    fn reshape(&self, window: Native, frame: Frame, done: Box<dyn FnOnce() + Send>) -> Result<(), Code>;

    /// Gives the window back to the framework as it made it, so that closing it is the ordinary close. Call it from
    /// the thread that owns windows, right before the window closes.
    fn restore(&self, window: Native) -> Result<(), Code>;
}
