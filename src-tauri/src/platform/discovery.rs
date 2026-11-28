//! Finding devices on the local network, and announcing a pairing window.

use super::Code;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceKind {
    /// A Lazy Worker with an open pairing window.
    Pairing,
    /// Any SSH server.
    SshServers,
}

/// One service as the network announced it. Every field is untrusted text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announced {
    pub name: String,
    pub host: String,
    pub port: u16,
    /// The raw TXT record.
    pub txt: Vec<u8>,
}

/// A live announcement. Dropping it ends it.
pub type Announcement = Box<dyn Send>;

pub trait Discovery: Send + Sync {
    fn browse(&self, kind: ServiceKind, wait: Duration) -> Result<Vec<Announced>, Code>;
    /// Announces the open pairing window, the only service this device announces. Nothing when
    /// that failed: the announcement only helps.
    fn announce_pairing(&self, name: &str, txt: &[u8]) -> Option<Announcement>;
}
