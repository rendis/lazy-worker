//! The floating command-palette window of the global launcher.
//!
//! It floats over every desktop and full-screen app, accepts keyboard input without bringing the main panel forward,
//! wears the system's glass material, and returns keyboard focus to the previous app when dismissed.

use super::{Code, Look, Native};

pub trait LauncherWindow: Send + Sync {
    /// Dresses `window` as a floating launcher panel with glass material. Call on the main thread.
    fn dress(&self, window: Native) -> Result<Look, Code>;

    /// Positions `window` centered in the upper third of the active screen, gives it keyboard focus without raising
    /// other windows of this app, and remembers the previously active app. Call on the main thread.
    fn show(&self, window: Native, width: f64, height: f64) -> Result<(), Code>;

    /// Keeps the top edge of `window` anchored while updating its height to fit the current results. Call on the main thread.
    fn resize(&self, window: Native, height: f64) -> Result<(), Code>;

    /// Hides `window`. When `restore_previous` is true, returns keyboard focus to the app that was frontmost before `show`.
    /// Call on the main thread.
    fn hide(&self, window: Native, restore_previous: bool) -> Result<(), Code>;

    /// Restores the window's original class before it closes. Call on the main thread.
    fn restore(&self, window: Native) -> Result<(), Code>;
}
