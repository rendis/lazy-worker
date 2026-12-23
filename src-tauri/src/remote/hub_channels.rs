//! The device side of the services that the hub shares with this device.
//!
//! The hub is the device that controls this one. This device never connects to it, in any sense,
//! and the hub needs no Remote Login. For each service it shares, the hub opens one link here
//! instead, over its own SSH to this device: a link `mux:hub:<service>`, named in the first line of the session
//! (`super::hub`). The helper brings it to the app socket like any stream, and the socket checks
//! that the caller is this app's own program and that the peer is paired and has Control here
//! (`server.rs`). Then the link stays here, in `HubChannels`, until it ends. A new link of the same
//! hub and service replaces the old one.
//!
//! A link carries every connection of its service as a stream of its own (`super::mux`). An app on
//! this device reaches a shared service through a listener of its launch on `127.0.0.1`
//! (`providers::pass_through` or `providers::relay`), which opens a stream through `HubChannels` as
//! `DeviceStreams`. This device opens the stream, and the hub answers it with one status line,
//! `{"ok":"stream"}` or `{"error":"<code>"}`, and then serves its bytes. Without a link up, a new
//! connection waits up to `RECONNECT_WAIT` for the hub to open it again, as it does after a network
//! change, so a short cut goes unseen; then it fails with `hubChannelUnavailable`. Past
//! `mux::MAX_STREAMS` streams it fails with `hubStreamsFull`. Both are logged.
//!
//! The hub also sends what it shares, as data only (`setHubShares`), which the route list shows.
//! Nothing it sends runs here.
//!
//! The hub may also bridge a service of another device it controls (`HubShares::bridged`): its
//! Pass-through or a provider server, named `via:<device id>:<service>`. It comes on a link of its own
//! from the hub, as any shared service does, and the hub splices each stream to that device. This
//! device never connects to the other one.

use crate::platform::LocalStream;
use super::{
    log::{Entry, Log},
    mux,
    stream::Service,
};
use crate::platform::Duplex;
use crate::providers::{DeviceStream, DeviceStreams, SharedServer, StreamEnd, StreamTarget, MAX_SERVERS};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
    net::Shutdown,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// How long the hub has to answer a new stream. A bridged one waits for the device that serves it, a
/// new SSH connection to it included (`hub::BRIDGE_ANSWER`).
pub const ANSWER_WAIT: Duration = Duration::from_secs(25);
/// How long a new connection waits for the link of the hub to come back. The hub notices a dead
/// link within about 15 s (`ServerAliveInterval` in `ssh.rs`) and opens it again within its backoff.
pub const RECONNECT_WAIT: Duration = Duration::from_secs(20);
/// How often a waiting connection looks for the link again.
const RECONNECT_POLL: Duration = Duration::from_millis(250);
/// How often this side asks a control link for a sign of life, and how long the answer may take. The SSH of
/// the device that dialed notices a dead connection within about 15 s, but the server here never asks, so
/// the device would look reachable long after it left the network. The two together keep that same time.
const BEAT: Duration = Duration::from_secs(5);
const BEAT_ANSWER: Duration = Duration::from_secs(10);
/// The longest status line of the hub.
const MAX_ANSWER: usize = 256;
/// Tells the main window that a hub sent what it shares: when its link comes up, and on each change.
pub const CHANGED_EVENT: &str = "hub-shares-changed";

/// What the hub shares with this device, as it sent it: whether its Pass-through is shared and on,
/// and the provider servers it shares, with their model names. Never an address, a header, or a key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HubShares {
    #[serde(default)]
    pub pass_through: bool,
    #[serde(default)]
    pub pass_through_on: bool,
    #[serde(default)]
    pub providers: Vec<SharedServer>,
    /// What the hub bridges from other devices it controls, each with the name of that device as text.
    /// Left out when empty, so a device of a version before bridging still reads the rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bridged: Vec<BridgedShares>,
}

/// What the hub bridges from one other device it controls: only what is on there now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BridgedShares {
    /// The id of the device that serves it.
    pub device: String,
    /// Its name, as text only.
    pub name: String,
    #[serde(default)]
    pub pass_through: bool,
    #[serde(default)]
    pub providers: Vec<SharedServer>,
}

/// The most devices whose services one hub bridges.
pub const MAX_BRIDGED_DEVICES: usize = 16;

/// Keeps only servers that a launch here could use, as `SharedServer::stand_in` checks them, at most
/// `MAX_SERVERS`, each id once, with a clean name.
fn usable(servers: Vec<SharedServer>) -> Vec<SharedServer> {
    let mut kept: Vec<SharedServer> = Vec::new();
    for server in servers {
        let server = SharedServer { name: super::peers::clean_name(&server.name), ..server };
        let mut on = server.clone();
        on.on = true;
        let usable = on.models.is_some() && on.stand_in().is_ok();
        if usable && kept.len() < MAX_SERVERS && kept.iter().all(|other| other.id != server.id) {
            kept.push(server);
        }
    }
    kept
}

impl HubShares {
    /// Keeps only servers that a launch here could use (`usable`). A bridged device has a valid id,
    /// once, never `hub` itself, and only what is on there.
    pub fn sanitized_for(mut self, hub: &str) -> Self {
        self.providers = usable(std::mem::take(&mut self.providers));
        if !self.pass_through {
            self.pass_through_on = false;
        }
        let mut bridged: Vec<BridgedShares> = Vec::new();
        for device in std::mem::take(&mut self.bridged) {
            let valid = super::identity::DeviceId::parse(&device.device).is_ok() && device.device != hub;
            if !valid || bridged.len() >= MAX_BRIDGED_DEVICES || bridged.iter().any(|other| other.device == device.device) {
                continue;
            }
            let providers = usable(device.providers.into_iter().filter(|server| server.on).collect());
            let device = BridgedShares { name: super::peers::clean_name(&device.name), providers, ..device };
            if device.pass_through || !device.providers.is_empty() {
                bridged.push(device);
            }
        }
        self.bridged = bridged;
        self
    }

    pub fn is_empty(&self) -> bool {
        !self.pass_through && self.providers.is_empty() && self.bridged.is_empty()
    }

    /// What the hub bridges from `device`.
    pub fn bridged_from(&self, device: &str) -> Option<&BridgedShares> {
        self.bridged.iter().find(|bridged| bridged.device == device)
    }

    /// Whether the hub shares this service.
    pub fn covers(&self, service: &Service) -> bool {
        match service {
            Service::PassThrough => self.pass_through,
            Service::Provider(id) => self.providers.iter().any(|server| server.id == *id),
            // A hub shares no screen and no application.
            Service::Screen | Service::UseApplication | Service::Control => false,
            Service::Bridged { device, service } => self.bridged_from(device).is_some_and(|bridged| match &**service {
                Service::PassThrough => bridged.pass_through,
                Service::Provider(id) => bridged.providers.iter().any(|server| server.id == *id),
                Service::Screen | Service::UseApplication | Service::Control | Service::Bridged { .. } => false,
            }),
        }
    }
}

type Key = (String, Service);

#[derive(Default)]
struct Inner {
    links: HashMap<Key, Arc<mux::Link>>,
    shares: HashMap<String, HubShares>,
}

/// The links of the hubs of this device, and what each hub shares.
pub struct HubChannels {
    inner: Mutex<Inner>,
    /// How long the hub has to answer a new stream. A test uses a shorter one.
    answer: Duration,
    /// How long a new connection waits for a link that is down. A test uses a shorter one.
    reconnect: Duration,
    /// `BEAT` and `BEAT_ANSWER`. A test uses shorter ones.
    beat: (Duration, Duration),
    log: Option<Arc<Log>>,
}

impl HubChannels {
    pub fn new(log: Option<Arc<Log>>) -> Self {
        Self::with(log, ANSWER_WAIT)
    }

    pub fn with(log: Option<Arc<Log>>, answer: Duration) -> Self {
        Self { inner: Mutex::default(), answer, reconnect: RECONNECT_WAIT.min(answer), beat: (BEAT, BEAT_ANSWER), log }
    }

    #[cfg(test)]
    pub fn beating(mut self, every: Duration, answer: Duration) -> Self {
        self.beat = (every, answer);
        self
    }

    /// The link of a hub for a service while it is up, waiting up to `reconnect` for one that is down.
    fn link_up(&self, hub: &str, service: &Service) -> Option<Arc<mux::Link>> {
        let key = (hub.to_owned(), service.clone());
        let deadline = Instant::now() + self.reconnect;
        loop {
            if let Some(link) = self.lock().links.get(&key).filter(|link| link.is_up()).cloned() {
                return Some(link);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            std::thread::sleep(RECONNECT_POLL.min(left));
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn record(&self, hub: &str, event: &str, outcome: &str, service: &Service) {
        if let Some(log) = &self.log {
            let _ = log.append(&Entry::new(Some(hub), None, event, outcome).with_detail(&service.argument()));
        }
    }

    /// Holds the link that `hub` opened for `service`, until it ends. It blocks the thread of that
    /// socket connection, which keeps it listed, so losing Control, a removal, or Cut all ends it.
    #[cfg(test)]
    pub fn hold(&self, hub: &str, service: Service, stream: LocalStream) {
        self.hold_with(hub, service, stream, |_| {});
    }

    /// Like `hold`, calling `on_change(true)` once the link is live and `on_change(false)` when it ends.
    pub fn hold_with(&self, hub: &str, service: Service, stream: LocalStream, on_change: impl Fn(bool)) {
        let Ok(link) = mux::Link::start(stream, None) else { return };
        let key = (hub.to_owned(), service);
        let replaced = self.lock().links.insert(key.clone(), link.clone());
        if let Some(old) = replaced {
            old.close();
        }
        on_change(true);
        if key.1 == Service::Control {
            self.watch(&link);
        }
        link.wait();
        let removed = {
            let mut inner = self.lock();
            if inner.links.get(&key).is_some_and(|listed| Arc::ptr_eq(listed, &link)) {
                inner.links.remove(&key);
                true
            } else {
                false
            }
        };
        if removed {
            on_change(false);
        }
    }

    /// Asks a control link for a sign of life until it ends, and ends one that gives none: a stream that the
    /// other side accepts and says so, like any other.
    fn watch(&self, link: &mux::Link) {
        let (every, answer) = self.beat;
        while !link.wait_timeout(every) {
            let alive = match link.open() {
                Ok(stream) => {
                    let answered = read_answer(&stream, answer).is_some();
                    stream.end();
                    answered
                }
                // A full link is a busy one.
                Err(code) => code == "streamsFull",
            };
            if !alive {
                link.close();
            }
        }
    }

    /// Whether the link of a hub for a service is up now.
    pub fn ready(&self, hub: &str, service: &Service) -> bool {
        self.lock().links.get(&(hub.to_owned(), service.clone())).is_some_and(|link| link.is_up())
    }

    /// Streams open now on the link of a hub for a service.
    pub fn streams(&self, hub: &str, service: &Service) -> usize {
        self.lock().links.get(&(hub.to_owned(), service.clone())).map_or(0, |link| link.streams())
    }

    /// Opens one stream on the link that the device `device`, which this one controls, keeps open here
    /// (`super::control_link`), past its status line. It never waits for a link that is down: the screens
    /// say that the device is out of reach, and look again.
    pub fn open_control(&self, device: &str) -> Result<DeviceStream, &'static str> {
        if !self.ready(device, &Service::Control) {
            return Err("sshUnreachable");
        }
        let mut stream = self.open(device, &Service::Control)?;
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        while matches!(stream.reader.read(&mut byte), Ok(1)) && byte[0] != b'\n' && line.len() < MAX_ANSWER {
            line.push(byte[0]);
        }
        if line == b"{\"ok\":\"stream\"}" {
            return Ok(stream);
        }
        stream.end.close();
        Err("notPermitted")
    }

    /// Opens one stream on the link of a hub for a service, and reads the status line of the hub.
    fn open(&self, hub: &str, service: &Service) -> Result<DeviceStream, &'static str> {
        let link = self.link_up(hub, service);
        let refuse = |code: &'static str| {
            self.record(hub, "hubChannelUnavailable", code, service);
            Err(code)
        };
        let Some(link) = link else { return refuse("hubChannelUnavailable") };
        let stream = match link.open() {
            Ok(stream) => stream,
            Err("streamsFull") => return refuse("hubStreamsFull"),
            Err(_) => return refuse("hubChannelUnavailable"),
        };
        let line = read_answer(&stream, self.answer);
        let (Some(line), Ok(reader), Ok(writer)) = (line, stream.try_clone(), stream.try_clone()) else {
            stream.end();
            return refuse("hubChannelUnavailable");
        };
        let _ = reader.set_read_timeout(None);
        Ok(DeviceStream {
            reader: Box::new(Cursor::new(line).chain(reader)),
            writer: Box::new(HalfClose(writer)),
            end: Arc::new(StreamClose(stream)),
        })
    }

    /// Keeps what a hub shares now. An empty share forgets it.
    pub fn set_shares(&self, hub: &str, shares: HubShares) -> HubShares {
        let shares = shares.sanitized_for(hub);
        let mut inner = self.lock();
        if shares.is_empty() {
            inner.shares.remove(hub);
        } else {
            inner.shares.insert(hub.to_owned(), shares.clone());
        }
        shares
    }

    pub fn shares(&self, hub: &str) -> Option<HubShares> {
        self.lock().shares.get(hub).cloned()
    }

    /// Every hub that shares something now, by id.
    pub fn all_shares(&self) -> Vec<(String, HubShares)> {
        let mut list: Vec<_> = self.lock().shares.iter().map(|(hub, shares)| (hub.clone(), shares.clone())).collect();
        list.sort_by(|a, b| a.0.cmp(&b.0));
        list
    }

    /// Forgets a hub: what it shares and its links, when it is removed, loses Control, or access is
    /// cut. Closing a link ends every stream in it.
    pub fn forget(&self, hub: &str) {
        self.close_links(hub, |_| true);
    }

    /// Forgets what a hub shares, and leaves the link by which this device controls it.
    pub fn stop_sharing(&self, hub: &str) {
        self.close_links(hub, |service| *service != Service::Control);
    }

    fn close_links(&self, hub: &str, which: impl Fn(&Service) -> bool) {
        let gone: Vec<Arc<mux::Link>> = {
            let mut inner = self.lock();
            inner.shares.remove(hub);
            let keys: Vec<Key> = inner.links.keys().filter(|(owner, service)| owner == hub && which(service)).cloned().collect();
            keys.iter().filter_map(|key| inner.links.remove(key)).collect()
        };
        for link in gone {
            link.close();
        }
    }

    /// Forgets every hub, when all access is cut or the app quits.
    pub fn forget_all(&self) {
        let hubs: Vec<String> = {
            let inner = self.lock();
            inner.shares.keys().cloned().chain(inner.links.keys().map(|(hub, _)| hub.clone())).collect()
        };
        for hub in hubs {
            self.forget(&hub);
        }
    }
}

/// Reads the status line of the hub on a new stream, within `wait`. Only `{"ok":"stream"}` or
/// `{"error":"<word>"}` goes on, so text of the hub never reaches an app as anything else.
fn read_answer(stream: &Duplex, wait: Duration) -> Option<Vec<u8>> {
    let deadline = Instant::now() + wait;
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return None;
        }
        match (&*stream).read(&mut byte) {
            Ok(1) if byte[0] == b'\n' => break,
            Ok(1) if line.len() < MAX_ANSWER => line.push(byte[0]),
            _ => return None,
        }
    }
    let value: serde_json::Value = serde_json::from_slice(&line).ok()?;
    let answer = if value.get("ok").and_then(|ok| ok.as_str()) == Some("stream") {
        serde_json::json!({ "ok": "stream" })
    } else {
        let code = value
            .get("error")
            .and_then(|code| code.as_str())
            .filter(|code| code.len() <= 48 && code.bytes().all(|byte| byte.is_ascii_alphanumeric()))
            .unwrap_or("streamFailed");
        serde_json::json!({ "error": code })
    };
    Some(format!("{answer}\n").into_bytes())
}

/// The writing half of a stream. Dropping it ends the request, as closing the input of ssh does,
/// and the answer goes on.
struct HalfClose(Duplex);

impl std::io::Write for HalfClose {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.0.write(buffer)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl Drop for HalfClose {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Write);
    }
}

/// Ends one stream on a link. The link goes on.
struct StreamClose(Duplex);

impl StreamEnd for StreamClose {
    fn close(&self) {
        self.0.end();
    }

    fn reason(&self) -> &'static str {
        "hubChannelEnded"
    }
}

/// The streams of a launch here whose route goes to the hub: each is one stream on its link.
pub struct HubStreams(pub Arc<HubChannels>);

/// The streams of a launch here whose route goes through the hub to a service of the device `.1`,
/// which the hub bridges: each is one stream on the link of the hub for that service.
pub struct BridgedStreams(pub Arc<HubChannels>, pub String);

fn service_of(target: StreamTarget) -> Result<Service, &'static str> {
    match target {
        StreamTarget::PassThrough => Ok(Service::PassThrough),
        StreamTarget::Provider(server) => Service::parse(&format!("provider:{server}")).ok_or("streamInvalid"),
    }
}

impl HubChannels {
    /// One stream to what the hub shares now, as it last said.
    fn open_shared(&self, hub: &str, service: Service) -> Result<DeviceStream, &'static str> {
        if !self.shares(hub).is_some_and(|shares| shares.covers(&service)) {
            self.record(hub, "hubChannelUnavailable", "hubNotShared", &service);
            return Err("hubNotShared");
        }
        self.open(hub, &service)
    }
}

impl DeviceStreams for HubStreams {
    fn open(&self, hub: &str, target: StreamTarget) -> Result<DeviceStream, &'static str> {
        self.0.open_shared(hub, service_of(target)?)
    }
}

impl DeviceStreams for BridgedStreams {
    fn open(&self, hub: &str, target: StreamTarget) -> Result<DeviceStream, &'static str> {
        super::identity::DeviceId::parse(&self.1).map_err(|_| "streamInvalid")?;
        self.0.open_shared(hub, Service::bridged(&self.1, service_of(target)?))
    }
}

#[cfg(test)]
mod tests {
    use crate::platform::LocalStream;
    use super::*;
    use crate::remote::testing::scratch;
    use std::{io::Write, thread};

    const HUB: &str = "0123456789abcdef0123456789abcdef";

    fn shares() -> HubShares {
        HubShares { pass_through: true, pass_through_on: true, ..HubShares::default() }
    }

    /// Holds one link as the hub would open it, and answers each stream with `answer` and then an echo.
    fn link(channels: &Arc<HubChannels>, answer: &'static str) -> (Arc<mux::Link>, thread::JoinHandle<()>) {
        let (app, hub) = LocalStream::pair().unwrap();
        let holder = channels.clone();
        let held = thread::spawn(move || holder.hold(HUB, Service::PassThrough, app));
        let served = mux::Link::start(
            hub,
            Some(Arc::new(move |mut stream: Duplex| {
                let _ = stream.write_all(answer.as_bytes());
                let mut chunk = [0u8; 256];
                while let Ok(read) = stream.read(&mut chunk) {
                    if read == 0 || stream.write_all(&chunk[..read]).is_err() {
                        break;
                    }
                }
            })),
        )
        .unwrap();
        let deadline = Instant::now() + crate::test_support::WAIT_BOUND;
        while !channels.ready(HUB, &Service::PassThrough) {
            assert!(Instant::now() < deadline, "the link never came up");
            thread::sleep(Duration::from_millis(5));
        }
        (served, held)
    }

    #[test]
    fn each_connection_is_one_stream_on_the_link_and_bytes_go_both_ways() {
        let channels = Arc::new(HubChannels::with(None, Duration::from_secs(2)));
        channels.set_shares(HUB, shares());
        let (_hub, _held) = link(&channels, "{\"ok\":\"stream\"}\n");
        let streams = HubStreams(channels.clone());
        let mut open: Vec<DeviceStream> = (0..3).map(|_| streams.open(HUB, StreamTarget::PassThrough).unwrap()).collect();
        assert_eq!(channels.streams(HUB, &Service::PassThrough), 3);
        for (index, stream) in open.iter_mut().enumerate() {
            write!(stream.writer, "CONNECT {index}").unwrap();
            let mut answer = vec![0u8; "{\"ok\":\"stream\"}\n".len() + 9];
            stream.reader.read_exact(&mut answer).unwrap();
            assert_eq!(String::from_utf8(answer).unwrap(), format!("{{\"ok\":\"stream\"}}\nCONNECT {index}"));
        }
        for stream in open {
            stream.end.close();
        }
    }

    #[test]
    fn without_a_link_a_connection_waits_for_it_then_fails_and_is_logged() {
        let root = scratch("hub-none");
        let log = Arc::new(Log::open(root.join("log.jsonl")).unwrap());
        let channels = Arc::new(HubChannels::with(Some(log.clone()), Duration::from_secs(2)));
        let streams = HubStreams(channels.clone());
        // Nothing shared: the device never reaches the hub.
        assert_eq!(streams.open(HUB, StreamTarget::PassThrough).err(), Some("hubNotShared"));
        channels.set_shares(HUB, shares());
        let started = Instant::now();
        assert_eq!(streams.open(HUB, StreamTarget::PassThrough).err(), Some("hubChannelUnavailable"));
        // It waited for the hub to open the link again, here the test's 2 s, then gave up.
        assert!(started.elapsed() >= Duration::from_millis(1900) && started.elapsed() < Duration::from_secs(4));
        let entries = log.read();
        assert!(entries.iter().any(|entry| entry.request == "hubChannelUnavailable" && entry.outcome == "hubNotShared"));
        assert!(entries.iter().any(|entry| entry.request == "hubChannelUnavailable" && entry.outcome == "hubChannelUnavailable"));
    }

    #[test]
    fn a_connection_made_while_the_link_is_down_goes_through_once_the_hub_opens_it_again() {
        let channels = Arc::new(HubChannels::with(None, Duration::from_secs(5)));
        channels.set_shares(HUB, shares());
        let streams = HubStreams(channels.clone());
        let waiting = thread::spawn(move || streams.open(HUB, StreamTarget::PassThrough).map(|stream| stream.end.close()));
        thread::sleep(Duration::from_millis(600));
        let (_hub, _held) = link(&channels, "{\"ok\":\"stream\"}\n");
        assert!(waiting.join().unwrap().is_ok(), "the connection waited for the new link instead of failing");
    }

    #[test]
    fn a_refusal_of_the_hub_goes_on_as_a_word_and_a_new_link_replaces_the_old() {
        let channels = Arc::new(HubChannels::with(None, Duration::from_secs(2)));
        channels.set_shares(HUB, shares());
        let (old, old_held) = link(&channels, "{\"error\":\"passThroughOff\",\"x\":\"<b>\"}\n");
        let streams = HubStreams(channels.clone());
        let stream = streams.open(HUB, StreamTarget::PassThrough).unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(stream.reader), &mut line).unwrap();
        assert_eq!(line, "{\"error\":\"passThroughOff\"}\n");
        let (_new, _held) = link(&channels, "{\"ok\":\"stream\"}\n");
        old_held.join().unwrap();
        old.wait();
        assert!(channels.ready(HUB, &Service::PassThrough), "the new link stays");
    }

    #[test]
    fn forgetting_a_hub_ends_its_links_and_its_shares() {
        let channels = Arc::new(HubChannels::with(None, Duration::from_secs(2)));
        channels.set_shares(HUB, shares());
        let (hub, held) = link(&channels, "{\"ok\":\"stream\"}\n");
        let stream = HubStreams(channels.clone()).open(HUB, StreamTarget::PassThrough).unwrap();
        channels.forget(HUB);
        held.join().unwrap();
        hub.wait();
        assert!(!channels.ready(HUB, &Service::PassThrough));
        assert!(channels.shares(HUB).is_none());
        let mut reader = stream.reader;
        let mut rest = Vec::new();
        let _ = reader.read_to_end(&mut rest);
        assert_eq!(rest, b"{\"ok\":\"stream\"}\n", "the stream ended with its link");
    }

    #[test]
    fn shares_from_the_hub_keep_only_usable_servers() {
        let server = |id: &str, models: bool| SharedServer {
            id: id.into(),
            name: "Kimi\u{7}".into(),
            template: "kimi".into(),
            icon: "kimi".into(),
            on: true,
            has_key: true,
            anthropic: true,
            responses: false,
            models: models.then(|| crate::providers::sample_server().models),
        };
        let shares = HubShares {
            pass_through: false,
            pass_through_on: true,
            providers: vec![server("p-kimi", true), server("p-kimi", true), server("../x", true), server("p-b", false)],
            ..HubShares::default()
        }
        .sanitized_for(HUB);
        assert!(!shares.pass_through_on);
        assert_eq!(shares.providers.len(), 1);
        assert_eq!(shares.providers[0].name, "Kimi");
        assert!(shares.covers(&Service::Provider("p-kimi".into())));
        assert!(!shares.covers(&Service::PassThrough));
    }
}
