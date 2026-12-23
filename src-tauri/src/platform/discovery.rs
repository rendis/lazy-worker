//! Finding devices on the local network, and announcing a pairing window.

use super::Code;
use std::{net::Ipv4Addr, time::Duration};

pub const DISCOVERY_FAILED: Code = "discoveryFailed";
/// The port of the SSH server that a pairing window announces.
#[cfg_attr(windows, allow(dead_code))]
pub const SSH_PORT: u16 = 22;
/// The most services that one search follows, so a hostile network cannot make it grow.
pub const MAX_ANNOUNCED: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceKind {
    /// A Lazy Worker with an open pairing window.
    Pairing,
    /// A Lazy Worker that waits for a device whose code was typed there, and that dials it.
    Waiting,
    /// Any SSH server.
    SshServers,
}

impl ServiceKind {
    /// The DNS-SD type of the service.
    pub fn dns_type(self) -> &'static str {
        match self {
            Self::Pairing => "_lazyworker-pair._tcp",
            Self::Waiting => "_lazyworker-wait._tcp",
            Self::SshServers => "_ssh._tcp",
        }
    }
}

/// One service as the network announced it. Every field is untrusted text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announced {
    pub name: String,
    pub host: String,
    pub port: u16,
    /// Its IPv4 address, when the system gives it with the answer.
    pub address: Option<Ipv4Addr>,
    /// The raw TXT record.
    pub txt: Vec<u8>,
}

/// A live announcement. Dropping it ends it.
pub type Announcement = Box<dyn Send>;

pub trait Discovery: Send + Sync {
    /// Searches the local network for `wait`. It blocks.
    fn browse(&self, kind: ServiceKind, wait: Duration) -> Result<Vec<Announced>, Code>;
    /// Announces a step of a pairing that is open here, at the port of the SSH server: `Pairing` or `Waiting`, the
    /// only services this device announces. Nothing when that failed: the person can type the address.
    fn announce(&self, kind: ServiceKind, name: &str, txt: &[u8]) -> Option<Announcement>;
}
