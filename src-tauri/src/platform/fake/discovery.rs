use super::Calls;
use crate::platform::{self, Announced, Announcement, Code, ServiceKind};
use std::time::Duration;

/// Answers the services the test sets. Records each announcement.
#[derive(Default)]
pub struct Discovery {
    pub pairing: Vec<Announced>,
    pub waiting: Vec<Announced>,
    pub ssh_servers: Vec<Announced>,
    pub announced: Calls<(ServiceKind, String, Vec<u8>)>,
}

impl platform::Discovery for Discovery {
    fn browse(&self, kind: ServiceKind, _: Duration) -> Result<Vec<Announced>, Code> {
        Ok(match kind {
            ServiceKind::Pairing => self.pairing.clone(),
            ServiceKind::Waiting => self.waiting.clone(),
            ServiceKind::SshServers => self.ssh_servers.clone(),
        })
    }

    fn announce(&self, kind: ServiceKind, name: &str, txt: &[u8]) -> Option<Announcement> {
        self.announced.push((kind, name.to_owned(), txt.to_vec()));
        Some(Box::new(()))
    }
}
