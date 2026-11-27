//! Streams: one byte stream from a paired Lazy Worker to a service of this one, over SSH, for a
//! device with Control here. The services are a provider server (`provider:<id>`) and the
//! Pass-through (`passthrough`).
//!
//! The Pass-through takes the same path. Its step 3 checks that the Pass-through is on here
//! (`passThroughOff` otherwise), and step 4 serves the connection as the Pass-through does
//! (`proxy::Streams::serve`): one CONNECT tunnel or one plain HTTP request, to the public internet
//! only, on ports 443 and 80. The controller's side is a loopback listener of one launch, which
//! takes only connections with the proxy key of that launch (`providers::pass_through`).
//!
//! # The path of one stream
//!
//! 1. The controller runs `ssh <peer> -- stream provider:<server id>` (`ssh::stream_command`) over a
//!    master connection of the streams of that peer, so a new stream costs a channel, not a handshake.
//!    sshd takes 10 sessions on one connection by default (`MaxSessions`), and a desktop app opens
//!    dozens of tunnels at once. So the streams of a peer have a pool of masters of their own
//!    (`Pool`): each carries at most `SESSIONS_PER_MASTER`, a new one opens only when all are full,
//!    one at a time, and an extra one closes `MASTER_PERSIST` seconds after its last stream. Over one
//!    master, OpenSSH 10.3 falls back to a connection per stream after the tenth, and sshd drops
//!    the handshakes past 10 at once (`MaxStartups`) before the app there hears of them.
//! 2. sshd runs the forced command of the peer's `authorized_keys` line, `<app> remote --peer <id>`,
//!    which stays as it is: `restrict` keeps every kind of forwarding off. The helper reads
//!    `SSH_ORIGINAL_COMMAND` and accepts exactly `stream provider:<id>`, with a slug id
//!    (`StreamName::from_command`). Anything else is refused before the app hears of it.
//! 3. The helper opens the app socket after the usual checks that it is ours, and says
//!    `{"hello":{"peer":"<id>","stream":"provider:<server>"}}`. The app checks, in this order, that
//!    the caller is this app's own program, that the peer is paired and has Control, and that the
//!    server's gateway is on here: a server that is off serves nobody (`providerOff`). It lists the connection, so a revoke, an expiry, a removal, or
//!    Cut all ends it, and reads the grant again. A refusal is a security event.
//! 4. The app answers `{"ok":"stream"}` and serves that same socket connection as a gateway does
//!    (`providers::Providers::serve_stream`): listed paths only, the caller's credentials dropped, the
//!    key of this Mac put in, the answer streamed back, no redirect, and a log with no header or body.
//! 5. The helper copies the status line to ssh, and then bytes both ways until either side closes.
//!
//! No TCP port is opened for a stream, and no port number ever comes from the peer. The device is
//! known by its SSH key, which `authorized_keys` binds to its id, and by the grant that only the
//! person here sets. The key never leaves this Mac, and the token of a launch on the controller
//! never leaves that Mac: its gateway drops it before the request goes out (`providers::relay`).

use super::{
    client,
    destination::Destination,
    identity::DeviceId,
    ssh, Layout,
};
use crate::providers::{DeviceStream, DeviceStreams, StreamEnd, StreamTarget};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

/// The word of a stream in the remote command.
pub const WORD: &str = "stream";
const PROVIDER: &str = "provider:";
const PASS_THROUGH: &str = "passthrough";
/// A multiplexed link of the hub that controls this device, which serves its own service to apps here.
const HUB_LINK: &str = "mux:hub:";

/// A service that one device offers another: a provider server, by its id, or the Pass-through.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    PassThrough,
    Provider(String),
}

impl Service {
    /// Reads `passthrough` or `provider:<slug id>`, and nothing else.
    pub fn parse(text: &str) -> Option<Self> {
        if text == PASS_THROUGH {
            return Some(Self::PassThrough);
        }
        let server = text.strip_prefix(PROVIDER)?;
        crate::providers::is_slug(server).then(|| Self::Provider(server.to_owned()))
    }

    pub fn argument(&self) -> String {
        match self {
            Self::Provider(server) => format!("{PROVIDER}{server}"),
            Self::PassThrough => PASS_THROUGH.to_owned(),
        }
    }
}

/// The service that a stream reaches. Every name is checked here, on both sides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamName {
    /// A provider server, by its id.
    Provider(String),
    /// The Pass-through.
    PassThrough,
    /// The link of the device that controls this one, which serves `Service` of its own to apps
    /// here (`mux:hub:<service>`): one SSH session that carries every connection of that service as a
    /// stream of its own (`super::mux`). The controller opens it, and this device opens the streams
    /// in it. See `super::hub`.
    HubLink(Service),
}

impl StreamName {
    pub fn provider(server: &str) -> Result<Self, &'static str> {
        if crate::providers::is_slug(server) {
            Ok(Self::Provider(server.to_owned()))
        } else {
            Err("streamInvalid")
        }
    }

    /// Reads a remote command: exactly `stream <name>`, with one space and nothing after it.
    pub fn from_command(original: &str) -> Option<Self> {
        Self::parse(original.strip_prefix(WORD)?.strip_prefix(' ')?)
    }

    /// Reads a name alone: `provider:<id>`, `passthrough`, or `mux:hub:` before one of them.
    pub fn parse(text: &str) -> Option<Self> {
        if let Some(service) = text.strip_prefix(HUB_LINK) {
            return Service::parse(service).map(Self::HubLink);
        }
        match Service::parse(text)? {
            Service::PassThrough => Some(Self::PassThrough),
            Service::Provider(server) => Some(Self::Provider(server)),
        }
    }

    /// The name as the remote command and the hello carry it.
    pub fn argument(&self) -> String {
        match self {
            Self::Provider(server) => format!("{PROVIDER}{server}"),
            Self::PassThrough => PASS_THROUGH.to_owned(),
            Self::HubLink(service) => format!("{HUB_LINK}{}", service.argument()),
        }
    }

    fn of(target: StreamTarget) -> Result<Self, &'static str> {
        match target {
            StreamTarget::Provider(server) => Self::provider(server),
            StreamTarget::PassThrough => Ok(Self::PassThrough),
        }
    }
}

/// Streams that one master carries at most. sshd takes 10 sessions on one connection by default, and
/// a session that just ended still counts there for a moment. A desktop app opens and ends tunnels in
/// bursts, so half of the 10 stay free: with 8, the server refused new sessions on a master this count
/// called free, and every new channel failed.
pub const SESSIONS_PER_MASTER: usize = 5;
/// Masters of streams that one device has at most, so it has 60 streams at once.
pub const MAX_MASTERS: usize = 12;
/// How long an idle master of streams stays, in seconds, so a burst of requests reuses it. It counts
/// from its open too, before its first stream rides on it.
pub const MASTER_PERSIST: u64 = 60;

/// The masters of the streams of one device.
#[derive(Default)]
struct Masters {
    /// Streams on each master now, and whether it was found alive since its last stream ended.
    slots: Mutex<[(usize, bool); MAX_MASTERS]>,
    /// One master of a device opens at a time, so one handshake at most waits at its server.
    opening: Mutex<()>,
}

impl Masters {
    /// Takes a place on the first master with room. The first masters fill first, so the extra ones
    /// go idle and close.
    fn reserve(self: &Arc<Self>) -> Result<Lease, &'static str> {
        let mut slots = self.slots.lock().map_err(|_| "streamUnavailable")?;
        let slot = slots.iter().position(|(used, _)| *used < SESSIONS_PER_MASTER).ok_or("streamsFull")?;
        slots[slot].0 += 1;
        Ok(Lease { masters: self.clone(), slot, held: AtomicBool::new(true) })
    }

    fn ready(&self, slot: usize) -> bool {
        self.slots.lock().is_ok_and(|slots| slots[slot].1)
    }

    fn set_ready(&self, slot: usize) {
        if let Ok(mut slots) = self.slots.lock() {
            slots[slot].1 = true;
        }
    }

    #[cfg(test)]
    fn used(&self) -> [usize; MAX_MASTERS] {
        self.slots.lock().map(|slots| slots.map(|(used, _)| used)).unwrap_or_default()
    }
}

/// A place of one stream on a master. It is given back once, when the stream ends.
struct Lease {
    masters: Arc<Masters>,
    slot: usize,
    held: AtomicBool,
}

impl Lease {
    fn release(&self) {
        if !self.held.swap(false, Ordering::SeqCst) {
            return;
        }
        if let Ok(mut slots) = self.masters.slots.lock() {
            let (used, ready) = &mut slots[self.slot];
            *used = used.saturating_sub(1);
            // An idle master closes after its time, so the next stream checks it again.
            if *used == 0 {
                *ready = false;
            }
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.release();
    }
}

/// Ends the ssh of one stream, and gives its place on the master back.
struct SshStreamEnd {
    end: Arc<dyn client::End>,
    lease: Option<Lease>,
}

impl StreamEnd for SshStreamEnd {
    fn close(&self) {
        self.end.close();
        if let Some(lease) = &self.lease {
            lease.release();
        }
    }

    fn reason(&self) -> &'static str {
        self.end.reason()
    }
}

/// Finds where a controlled device answers now.
pub type Addresses = dyn Fn(&str) -> Result<Destination, &'static str> + Send + Sync;

/// Streams to the services of devices that this one controls, over the system ssh.
pub struct SshStreams {
    layout: Layout,
    addresses: Box<Addresses>,
    configured: AtomicBool,
    persist: u64,
}

/// The masters of every device, by their socket folder and device. Each launch has `SshStreams` of
/// its own, and the sockets are shared, so their counts are too.
fn all_masters() -> &'static Mutex<HashMap<(std::path::PathBuf, String), Arc<Masters>>> {
    static ALL: std::sync::OnceLock<Mutex<HashMap<(std::path::PathBuf, String), Arc<Masters>>>> = std::sync::OnceLock::new();
    ALL.get_or_init(Mutex::default)
}

impl SshStreams {
    pub fn new(layout: Layout, addresses: Box<Addresses>) -> Self {
        Self::with_persist(layout, addresses, MASTER_PERSIST)
    }

    /// The same, with masters that stay `persist` seconds after their last stream.
    pub fn with_persist(layout: Layout, addresses: Box<Addresses>, persist: u64) -> Self {
        Self { layout, addresses, configured: AtomicBool::new(false), persist }
    }

    fn masters(&self, device: &str) -> Result<Arc<Masters>, &'static str> {
        let folder = self.layout.control_dir().ok_or("streamUnavailable")?.to_path_buf();
        let mut all = all_masters().lock().map_err(|_| "streamUnavailable")?;
        Ok(all.entry((folder, device.to_owned())).or_default().clone())
    }

    /// Streams on each master of a device now.
    #[cfg(test)]
    pub fn used(&self, device: &str) -> [usize; MAX_MASTERS] {
        self.masters(device).map(|masters| masters.used()).unwrap_or_default()
    }
}

impl DeviceStreams for SshStreams {
    fn open(&self, device: &str, target: StreamTarget) -> Result<DeviceStream, &'static str> {
        self.open_name(device, &StreamName::of(target)?)
    }
}

impl SshStreams {
    /// Opens the link of the hub to one service of its own, on an SSH connection of its own: one
    /// session for the whole link, so it never shares a master with anything else.
    pub fn open_link(&self, device: &str, service: &Service) -> Result<DeviceStream, &'static str> {
        let peer = DeviceId::parse(device)?;
        if !self.configured.load(Ordering::Acquire) {
            ssh::write_config(&self.layout)?;
            self.configured.store(true, Ordering::Release);
        }
        let destination = (self.addresses)(device)?;
        let name = StreamName::HubLink(service.clone());
        let pipes = client::spawn(ssh::stream_command(&self.layout, &destination, &peer, &name, None)?)?;
        Ok(DeviceStream { reader: pipes.reader, writer: pipes.writer, end: Arc::new(SshStreamEnd { end: pipes.end, lease: None }) })
    }

    /// Opens one stream on the masters of the device.
    fn open_name(&self, device: &str, name: &StreamName) -> Result<DeviceStream, &'static str> {
        let name = name.clone();
        let peer = DeviceId::parse(device)?;
        if !self.configured.load(Ordering::Acquire) {
            ssh::write_config(&self.layout)?;
            self.configured.store(true, Ordering::Release);
        }
        let destination = (self.addresses)(device)?;
        // Without a folder for sockets, each stream connects alone.
        if self.layout.control_dir().is_none() {
            let pipes = client::spawn(ssh::stream_command(&self.layout, &destination, &peer, &name, None)?)?;
            return Ok(DeviceStream { reader: pipes.reader, writer: pipes.writer, end: Arc::new(SshStreamEnd { end: pipes.end, lease: None }) });
        }
        let masters = self.masters(device)?;
        let lease = masters.reserve()?;
        let pool = ssh::PoolName::new(&peer, lease.slot)?;
        // The master is asked each time, also one this count calls ready: a master ends by itself when it is
        // idle or its connection drops, and a stream sent to one that is gone would connect alone, without
        // the key, and be refused. The check is a local call to its socket.
        if !masters.ready(lease.slot) || !ssh::pool_master_alive(&self.layout, &destination, &peer, &pool) {
            let _opening = masters.opening.lock().map_err(|_| "streamUnavailable")?;
            if !ssh::pool_master_alive(&self.layout, &destination, &peer, &pool) {
                ssh::open_stream_master(&self.layout, &destination, &peer, &pool, self.persist)?;
            }
            masters.set_ready(lease.slot);
        }
        let pipes = client::spawn(ssh::stream_command(&self.layout, &destination, &peer, &name, Some(&pool))?)?;
        Ok(DeviceStream {
            reader: pipes.reader,
            writer: pipes.writer,
            end: Arc::new(SshStreamEnd { end: pipes.end, lease: Some(lease) }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_provider_stream_with_a_slug_id_is_a_name() {
        let name = StreamName::from_command("stream provider:p-0a1b2c3d4e5f").unwrap();
        assert_eq!(name, StreamName::Provider("p-0a1b2c3d4e5f".into()));
        assert_eq!(name.argument(), "provider:p-0a1b2c3d4e5f");
        assert_eq!(StreamName::parse(&name.argument()), Some(name));
        for bad in [
            "stream",
            "stream ",
            "stream provider:",
            "stream  provider:p-a",
            "stream provider:p-a ",
            "stream provider:p-a\n",
            "stream provider:P-A",
            "stream provider:../key",
            "stream provider:p a",
            "stream provider:p-a;id",
            "stream provider:p-a provider:p-b",
            "stream proxy:p-a",
            "stream Provider:p-a",
            "Stream provider:p-a",
            "stream:provider:p-a",
            "dispatch",
        ] {
            assert_eq!(StreamName::from_command(bad), None, "{bad:?}");
        }
        assert_eq!(StreamName::from_command(&format!("stream provider:{}", "a".repeat(65))), None);
        assert!(StreamName::from_command(&format!("stream provider:{}", "a".repeat(64))).is_some());
        assert_eq!(StreamName::provider("p/x").err(), Some("streamInvalid"));
    }

    #[test]
    fn the_pool_fills_the_first_masters_and_refuses_past_its_bound() {
        let masters = Arc::new(Masters::default());
        let leases: Vec<Lease> = (0..MAX_MASTERS * SESSIONS_PER_MASTER).map(|_| masters.reserve().unwrap()).collect();
        assert_eq!(masters.used(), [SESSIONS_PER_MASTER; MAX_MASTERS]);
        assert_eq!(leases[SESSIONS_PER_MASTER].slot, 1);
        assert_eq!(masters.reserve().err(), Some("streamsFull"));
        masters.set_ready(3);
        // A place is given back once, however often its stream ends.
        let lease = &leases[3 * SESSIONS_PER_MASTER];
        lease.release();
        lease.release();
        assert_eq!(masters.used()[3], SESSIONS_PER_MASTER - 1);
        assert!(masters.ready(3), "a master with streams on it stays known");
        assert_eq!(masters.reserve().unwrap().slot, 3);
        drop(leases);
        assert_eq!(masters.used(), [0; MAX_MASTERS]);
        // An idle master may close, so it is checked again before its next stream.
        assert!(!masters.ready(3));
        assert_eq!(masters.reserve().unwrap().slot, 0);
    }

    #[test]
    fn a_hub_link_names_one_service_exactly() {
        assert_eq!(StreamName::from_command("stream mux:hub:passthrough"), Some(StreamName::HubLink(Service::PassThrough)));
        let provider = StreamName::from_command("stream mux:hub:provider:p-kimi").unwrap();
        assert_eq!(provider, StreamName::HubLink(Service::Provider("p-kimi".into())));
        assert_eq!(provider.argument(), "mux:hub:provider:p-kimi");
        assert_eq!(StreamName::parse(&provider.argument()), Some(provider));
        for bad in [
            "stream mux:hub:", "stream mux:hub:mux:hub:passthrough", "stream mux:hub:provider:", "stream mux:hub:provider:../x",
            "stream mux:hub: passthrough", "stream mux:hub:passthrough ", "stream Mux:hub:passthrough", "stream mux:hub:shell",
            "stream mux:hub:provider:p-a;id", "stream mux:hub passthrough", "stream serve:passthrough", "stream mux:Hub:passthrough",
        ] {
            assert_eq!(StreamName::from_command(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_pass_through_is_one_exact_name() {
        assert_eq!(StreamName::from_command("stream passthrough"), Some(StreamName::PassThrough));
        assert_eq!(StreamName::PassThrough.argument(), "passthrough");
        for bad in [
            "stream passthrough ", "stream  passthrough", "stream Passthrough", "stream passthrough:443",
            "stream passthrough\n", "stream pass-through", "stream passthrough provider:p-a", "passthrough",
        ] {
            assert_eq!(StreamName::from_command(bad), None, "{bad:?}");
        }
    }
}
