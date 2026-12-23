//! Native host primitives for Whiteboard: display geometry, pointer location, focus restoration,
//! transparent pass-through overlays, non-activating controls, movable boards, and OS lifecycle watches.
//!
//! All coordinates use logical points with a top-left origin on the primary display (positive Y downward).
//! Platform adapters perform every native coordinate conversion, Space/level setup, and OS notification subscription.

use super::{Code, Frame, Look, Native};

/// Geometry of a connected monitor in top-left global logical coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayGeometry {
    pub id: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub visible_x: f64,
    pub visible_y: f64,
    pub visible_width: f64,
    pub visible_height: f64,
    pub scale: f64,
    pub primary: bool,
}

/// Global pointer location in top-left logical coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerPosition {
    pub x: f64,
    pub y: f64,
}

/// Native input & visibility mode for a per-display transparent overlay window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayInputMode {
    /// Window is ordered out (`orderOut`) and captures no input.
    Hidden,
    /// Marks remain visible while all mouse/scroll/drag events pass through (`ignoresMouseEvents = true`).
    PassThrough,
    /// Window captures mouse/keyboard events across its current frame (full display or clipped region).
    Interactive,
}

/// OS-level events reported by the host watch to the Whiteboard domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostEvent {
    DisplaysChanged,
    SystemWillSleep,
    ScreenLocked,
}

/// Active subscription for OS host events. Dropping it stops the watch.
pub trait HostWatch: Send {}

pub trait WhiteboardHost: Send + Sync {
    /// Recognize one grayscale crop of selected ink without sending it off the device.
    fn recognize_ink(&self, _width: u32, _height: u32, _pixels: &[u8]) -> Result<String, Code> {
        Err("whiteboardRecognitionUnavailable")
    }

    /// True when the current thread is the OS UI/main thread (used to avoid main-thread dispatch deadlocks).
    fn is_main_thread(&self) -> bool {
        false
    }

    /// Lists every currently connected display in top-left logical coordinates.
    fn displays(&self) -> Vec<DisplayGeometry>;

    /// Reads the current pointer position in top-left logical coordinates, if available.
    fn pointer_location(&self) -> Option<PointerPosition>;

    /// A place of the screen that a window event reports in pixels, in the coordinates of `displays`. `scale` is the one of
    /// that window. Main thread only.
    fn place_of_pixel(&self, x: i32, y: i32, scale: f64) -> PointerPosition {
        PointerPosition { x: f64::from(x) / scale, y: f64::from(y) / scale }
    }

    /// Remembers the frontmost external app, so focus can return to it. With Lazy Worker in front it keeps the last one.
    fn remember_previous_app(&self);

    /// Restores focus to the remembered external app, if still running, and keeps it for the next change of mode.
    fn restore_previous_app(&self);

    /// Drops the remembered app when the session ends.
    fn forget_previous_app(&self);

    /// Dresses a Tauri window as a borderless transparent per-display annotation overlay. Main thread only.
    fn dress_overlay(&self, window: Native) -> Result<(), Code>;

    /// Positions and switches input/visibility mode of an annotation overlay. Main thread only.
    fn configure_overlay(&self, window: Native, frame: Frame, mode: OverlayInputMode) -> Result<(), Code>;

    /// Dresses a Tauri window as the floating non-activating Whiteboard controls panel. Main thread only.
    fn dress_controls(&self, window: Native) -> Result<Look, Code>;

    /// Positions and shows/hides the floating controls panel without stealing focus. Main thread only.
    fn configure_controls(&self, window: Native, frame: Frame, visible: bool) -> Result<(), Code>;

    /// Moves the controls with the pointer until its button is up. False where the system drags them like any window.
    /// Main thread only.
    fn drag_controls(&self, _window: Native) -> bool {
        false
    }

    /// Dresses a Tauri window as the movable/resizable Board window. Main thread only.
    fn dress_board(&self, window: Native) -> Result<Look, Code>;

    /// Positions and shows/hides the Board window. Main thread only.
    fn configure_board(&self, window: Native, frame: Frame, visible: bool, focus: bool) -> Result<(), Code>;

    /// Restores a dressed window's original native class before closing. Main thread only.
    fn restore(&self, window: Native) -> Result<(), Code>;

    /// Subscribes to display-topology, sleep, and screen-lock events.
    fn watch(&self, on_event: Box<dyn Fn(HostEvent) + Send + Sync>) -> Result<Box<dyn HostWatch>, Code>;

    /// Open a system share picker. Never choose a recipient or send automatically.
    fn share_png(&self, app: &tauri::AppHandle, bytes: Vec<u8>) -> Result<(), Code>;

    /// One-shot desktop screenshot of `frame` (global top-left logical coordinates) as raw PNG bytes.
    fn capture_rect_png(&self, frame: Frame) -> Result<Vec<u8>, Code>;
}
