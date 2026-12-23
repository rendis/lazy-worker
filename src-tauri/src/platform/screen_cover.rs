//! Whether another program captures this device's screen now. On Linux the media server says who gets the pictures of the
//! desktop. macOS does not tell a program, so its adapter reads the signal that the system itself shows (the
//! Control Center item "Screen Recording is in use", read through Accessibility;
//! `poc/meetings/p5-capture/RESULTS.md`: about 70 ms after the capture starts, so the first 2 or 3 frames are taken
//! before any cover can react). The read needs the permission that the person already gave the app
//! for it. Without it nothing is reported and nothing is asked.

use super::Code;

/// What a capture signal says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cover {
    /// Another program captures or shares the screen: cover the windows.
    Covered,
    /// The capture ended: the windows can show again.
    Clear,
}

/// Gets each change of the signal. `None` says that the watch ended by itself.
pub type Report = Box<dyn FnMut(Option<Cover>) + Send>;

/// A watch that runs. Dropping it ends it.
pub trait Watching: Send {
    /// Tells the watch that this app captures the screen itself (on or off). The system item cannot say who captures, so
    /// while it is on the adapter ignores that item and reacts to the other sources only: a capture by another program at
    /// the same time is then not covered by it.
    fn own_capture(&self, _on: bool) {}
}

pub trait ScreenCover: Send + Sync {
    /// The system keeps a protected window (`set_content_protected`) out of every capture, from its first frame. Then no
    /// watch is needed, and there is nothing to hide.
    fn protects_windows(&self) -> bool {
        false
    }
    /// Starts watching. The reports come from a thread of the adapter.
    fn watch(&self, report: Report) -> Result<Box<dyn Watching>, Code>;
}
