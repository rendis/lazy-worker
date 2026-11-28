//! Facts about a local channel: who is at the other end, and where a channel of this user can be.
//!
//! The kernel answers these facts, so a process cannot claim them. What the domain does with them
//! (which program and user it trusts) stays in the domain.

use super::{Code, ProcessId, UserId};

/// The code of a channel path that this system cannot bind.
pub const CHANNEL_PATH_TOO_LONG: Code = "socketPathTooLong";

/// The process at the other end of a local channel, as the kernel says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub user: UserId,
    /// Nothing where the system does not say which process it is.
    pub process: Option<ProcessId>,
}
