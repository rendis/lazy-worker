//! Whether another program captures this device's screen now. No system tells a program directly, so an adapter reads
//! the signal that the system itself shows (on macOS the Control Center item "Screen Recording is in use", read through
//! Accessibility; `poc/meetings/p5-capture/RESULTS.md`: about 70 ms after the capture starts, so the first 2 or 3
//! frames are taken before any cover can react). The read needs the permission that the person already gave the app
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
pub trait Watching: Send {}

pub trait ScreenCover: Send + Sync {
    /// Starts watching. The reports come from a thread of the adapter.
    fn watch(&self, report: Report) -> Result<Box<dyn Watching>, Code>;
}
