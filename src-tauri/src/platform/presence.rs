//! Looking active: a small input while nobody uses the device, so chat apps do not show the person as away.

use super::{Code, KeepAwake};

/// Whether the system lets this app send input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputPermission {
    Granted,
    Required,
    /// The system did not say.
    Unavailable,
    /// Nothing here can send it.
    Unsupported,
}

/// A running session. Dropping it ends it, and lets the device sleep again.
pub trait PresenceSession: Send {
    fn running(&mut self) -> bool;
}

pub trait Presence: Send + Sync {
    fn supported(&self) -> bool;
    fn permission(&self) -> InputPermission;
    fn request_permission(&self) -> Result<(), Code>;
    /// Starts a session that also keeps the device awake as `awake` says.
    fn start(&self, awake: &KeepAwake) -> Result<Box<dyn PresenceSession>, Code>;
}
