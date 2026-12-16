//! Keeping the device's own wireless side links quiet while a live picture needs a steady connection.
//!
//! Some systems move the radio away from the network channel at short intervals to serve device-to-device
//! features (file drops, handoff, shared keyboards). Each move stalls the traffic for a moment, which a live
//! picture shows as a hitch. Holding those links paused, on both devices, removes the stalls.

use super::Code;

/// The person did not give the one-time permission that holding needs.
pub const LINK_PRIORITY_CANCELED: Code = "linkPriorityCanceled";
/// The permission could not be given, or the hold could not start.
pub const LINK_PRIORITY_FAILED: Code = "linkPriorityFailed";

pub trait LinkPriority: Send + Sync {
    /// The one-time step that holding needs is done, so `hold` asks for nothing. Reading it asks for nothing.
    fn ready(&self) -> bool;

    /// Does that step, through one prompt for an administrator.
    fn authorize(&self) -> Result<(), Code>;

    /// Keeps the side links paused until the returned value is dropped, and then lets them come back. Dropping
    /// waits until they are released. Fails when `ready` is false.
    fn hold(&self) -> Result<Box<dyn Send>, Code>;
}
