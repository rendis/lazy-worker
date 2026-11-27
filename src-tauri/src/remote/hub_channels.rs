//! The device side of the services that the hub shares with this device.
//!
//! The hub is the device that controls this one. This device never connects to it, in any sense,
//! and the hub needs no Remote Login. The hub opens standby channels here instead, over its own
//! SSH to this device: `ssh <this device> -- stream serve:<service>` (`super::hub`). The helper
//! brings each one to the app socket like any stream, and the socket checks that the caller is
//! this app's own program and that the peer is paired and has Control here (`server.rs`). Then the
//! channel waits here, idle, in `HubChannels`.
//!
//! An app on this device reaches a shared service through a listener of its launch on `127.0.0.1`
//! (`providers::pass_through` or `providers::relay`), which opens a stream through
//! `HubChannels` as `DeviceStreams`. That takes one idle channel, hands this one connection to it,
//! and gives it back to nobody: one channel carries one connection. When no channel waits, the
//! connection fails after a short wait with `hubChannelUnavailable`, which is logged.
//!
//! On an idle channel only this device speaks: one `PING` byte now and then, so a channel whose
//! hub went away is found and dropped. Handing a connection over is one `HANDOFF` byte. The hub
//! answers it with one status line, `{"ok":"stream"}` or `{"error":"<code>"}`, and then the bytes of
//! the connection go both ways, as on any stream.
//!
//! The hub also sends what it shares, as data only (`setHubShares`), which the route list shows.
//! Nothing it sends runs here.

use super::{
    log::{Entry, Log},
    stream::Service,
};
use crate::providers::{DeviceStream, DeviceStreams, SharedServer, StreamEnd, StreamTarget, MAX_SERVERS};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    io::{Cursor, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

/// The byte that keeps an idle channel alive.
pub const PING: u8 = b'.';
/// The byte that hands one connection to a channel.
pub const HANDOFF: u8 = b'>';
/// How often an idle channel is pinged.
pub const PING_EVERY: Duration = Duration::from_secs(15);
/// How long a connection waits for an idle channel.
pub const TAKE_WAIT: Duration = Duration::from_secs(5);
/// How long the hub has to answer a hand-off.
pub const ANSWER_WAIT: Duration = Duration::from_secs(5);
/// A hub that handed a channel this recently still serves, even while a burst uses every idle one:
/// it opens a new channel for each one used.
pub const READY_RECENT: Duration = Duration::from_secs(60);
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
}

impl HubShares {
    /// Keeps only servers that a launch here could use, as `SharedServer::stand_in` checks them,
    /// at most `MAX_SERVERS`, each id once.
    pub fn sanitized(mut self) -> Self {
        let mut kept: Vec<SharedServer> = Vec::new();
        for server in std::mem::take(&mut self.providers) {
            let server = SharedServer { name: super::peers::clean_name(&server.name), ..server };
            let mut on = server.clone();
            on.on = true;
            let usable = on.models.is_some() && on.stand_in().is_ok();
            if usable && kept.len() < MAX_SERVERS && kept.iter().all(|other| other.id != server.id) {
                kept.push(server);
            }
        }
        self.providers = kept;
        if !self.pass_through {
            self.pass_through_on = false;
        }
        self
    }

    pub fn is_empty(&self) -> bool {
        !self.pass_through && self.providers.is_empty()
    }

    /// Whether the hub shares this service.
    pub fn covers(&self, service: &Service) -> bool {
        match service {
            Service::PassThrough => self.pass_through,
            Service::Provider(id) => self.providers.iter().any(|server| server.id == *id),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Idle,
    Taken,
    Done,
}

/// One standby channel: the app socket connection of a helper that the hub opened.
struct Channel {
    stream: UnixStream,
    state: Mutex<State>,
    changed: Condvar,
}

impl Channel {
    fn finish(&self) {
        let _ = self.stream.shutdown(Shutdown::Both);
        if let Ok(mut state) = self.state.lock() {
            *state = State::Done;
        }
        self.changed.notify_all();
    }
}

type Key = (String, Service);

#[derive(Default)]
struct Inner {
    idle: HashMap<Key, VecDeque<Arc<Channel>>>,
    /// When the hub last opened a channel for each service.
    arrived: HashMap<Key, Instant>,
    shares: HashMap<String, HubShares>,
}

/// The waits of `HubChannels`. A test uses shorter ones.
#[derive(Clone, Copy)]
pub struct Waits {
    pub ping: Duration,
    pub take: Duration,
    pub answer: Duration,
}

pub const WAITS: Waits = Waits { ping: PING_EVERY, take: TAKE_WAIT, answer: ANSWER_WAIT };

/// The standby channels of the hubs of this device, and what each hub shares.
pub struct HubChannels {
    inner: Mutex<Inner>,
    available: Condvar,
    waits: Waits,
    log: Option<Arc<Log>>,
}

impl HubChannels {
    pub fn new(log: Option<Arc<Log>>) -> Self {
        Self::with(log, WAITS)
    }

    pub fn with(log: Option<Arc<Log>>, waits: Waits) -> Self {
        Self { inner: Mutex::default(), available: Condvar::new(), waits, log }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn record(&self, hub: &str, event: &str, outcome: &str, service: &Service) {
        if let Some(log) = &self.log {
            let _ = log.append(&Entry::new(Some(hub), None, event, outcome).with_detail(&service.argument()));
        }
    }

    /// Holds one channel that `hub` opened, until a connection takes it and ends, or it dies. It
    /// blocks the thread of that socket connection, which keeps it listed, so losing Control,
    /// a removal, or Cut all ends it.
    pub fn hold(&self, hub: &str, service: Service, stream: UnixStream) {
        let channel = Arc::new(Channel { stream, state: Mutex::new(State::Idle), changed: Condvar::new() });
        let key = (hub.to_owned(), service);
        {
            let mut inner = self.lock();
            inner.idle.entry(key.clone()).or_default().push_back(channel.clone());
            inner.arrived.insert(key.clone(), Instant::now());
        }
        self.available.notify_all();
        let lock = || channel.state.lock().unwrap_or_else(|error| error.into_inner());
        let mut state = lock();
        loop {
            match *state {
                State::Idle => {
                    drop(state);
                    // The hub sends nothing on an idle channel, so anything readable is its end. The
                    // wait only looks: a taker that comes meanwhile reads the answer itself.
                    let readable = readable_within(&channel.stream, self.waits.ping);
                    state = lock();
                    if *state != State::Idle {
                        continue;
                    }
                    if readable {
                        *state = State::Done;
                    } else if (&channel.stream).write_all(&[PING]).is_err() {
                        // Only this thread writes while the channel is idle, and a taker changes the
                        // state under the same lock first, so a ping never mixes into a connection.
                        *state = State::Done;
                    }
                }
                State::Taken => {
                    state = channel.changed.wait(state).unwrap_or_else(|error| error.into_inner());
                }
                State::Done => break,
            }
        }
        drop(state);
        let _ = channel.stream.shutdown(Shutdown::Both);
        let mut inner = self.lock();
        if let Some(queue) = inner.idle.get_mut(&key) {
            queue.retain(|other| !Arc::ptr_eq(other, &channel));
            if queue.is_empty() {
                inner.idle.remove(&key);
            }
        }
    }

    /// Idle channels of a hub for a service now.
    #[cfg(test)]
    pub fn idle(&self, hub: &str, service: &Service) -> usize {
        self.lock().idle.get(&(hub.to_owned(), service.clone())).map_or(0, VecDeque::len)
    }

    /// Whether the hub serves a service now: a channel waits, or one arrived within `READY_RECENT`.
    /// A desktop app can use every idle channel at once, and a connection then waits for the next.
    pub fn ready(&self, hub: &str, service: &Service) -> bool {
        let key = (hub.to_owned(), service.clone());
        let inner = self.lock();
        inner.idle.get(&key).is_some_and(|queue| !queue.is_empty())
            || inner.arrived.get(&key).is_some_and(|at| at.elapsed() < READY_RECENT)
    }

    /// Takes an idle channel and hands it one connection. It waits `waits.take` for one. A channel
    /// whose hub is gone is dropped, and the next one is tried.
    pub fn take(&self, hub: &str, service: &Service) -> Result<DeviceStream, &'static str> {
        let deadline = Instant::now() + self.waits.take;
        let key = (hub.to_owned(), service.clone());
        loop {
            let mut inner = self.lock();
            let channel = inner.idle.get_mut(&key).and_then(VecDeque::pop_front);
            let Some(channel) = channel else {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    drop(inner);
                    self.record(hub, "hubChannelUnavailable", "hubChannelUnavailable", service);
                    return Err("hubChannelUnavailable");
                }
                let _ = self.available.wait_timeout(inner, left).unwrap_or_else(|error| error.into_inner());
                continue;
            };
            drop(inner);
            if let Some(stream) = self.hand_off(&channel) {
                return Ok(stream);
            }
        }
    }

    /// Hands one connection to a channel: the hand-off byte, then the status line of the hub.
    fn hand_off(&self, channel: &Arc<Channel>) -> Option<DeviceStream> {
        {
            let mut state = channel.state.lock().ok()?;
            if *state != State::Idle {
                return None;
            }
            *state = State::Taken;
            if (&channel.stream).write_all(&[HANDOFF]).is_err() {
                drop(state);
                channel.finish();
                return None;
            }
        }
        let line = read_answer(&channel.stream, self.waits.answer);
        let (Some(line), Ok(reader), Ok(writer)) = (line, channel.stream.try_clone(), channel.stream.try_clone()) else {
            channel.finish();
            return None;
        };
        let _ = reader.set_read_timeout(None);
        Some(DeviceStream {
            reader: Box::new(Cursor::new(line).chain(reader)),
            writer: Box::new(writer),
            end: Arc::new(ChannelEnd(channel.clone())),
        })
    }

    /// Keeps what a hub shares now. An empty share forgets it.
    pub fn set_shares(&self, hub: &str, shares: HubShares) -> HubShares {
        let shares = shares.sanitized();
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

    /// Forgets a hub: what it shares and its idle channels, when it is removed, loses Control, or
    /// access is cut. The socket ends the channels that are in use.
    pub fn forget(&self, hub: &str) {
        let mut inner = self.lock();
        inner.shares.remove(hub);
        inner.arrived.retain(|(owner, _), _| owner != hub);
        let keys: Vec<Key> = inner.idle.keys().filter(|(owner, _)| owner == hub).cloned().collect();
        let mut gone = Vec::new();
        for key in keys {
            gone.extend(inner.idle.remove(&key).unwrap_or_default());
        }
        drop(inner);
        for channel in gone {
            channel.finish();
        }
    }

    /// Forgets every hub, when all access is cut or the app quits.
    pub fn forget_all(&self) {
        let hubs: Vec<String> = {
            let inner = self.lock();
            inner.shares.keys().cloned().chain(inner.idle.keys().map(|(hub, _)| hub.clone())).collect()
        };
        for hub in hubs {
            self.forget(&hub);
        }
    }
}

/// Whether the socket has something to read, or has ended, within `wait`. It reads nothing.
fn readable_within(stream: &UnixStream, wait: Duration) -> bool {
    use std::os::fd::AsRawFd;
    let mut poll = libc::pollfd { fd: stream.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let millis = libc::c_int::try_from(wait.as_millis()).unwrap_or(libc::c_int::MAX);
    // SAFETY: one valid `pollfd` for a descriptor that `stream` keeps open during the call.
    let ready = unsafe { libc::poll(&mut poll, 1, millis) };
    ready > 0 && poll.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
}

/// Reads the status line of the hub after a hand-off, within `wait`. Only `{"ok":"stream"}` or
/// `{"error":"<word>"}` goes on, so text of the hub never reaches an app as anything else.
fn read_answer(stream: &UnixStream, wait: Duration) -> Option<Vec<u8>> {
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

/// Ends the connection on a channel. The channel is not used again.
struct ChannelEnd(Arc<Channel>);

impl StreamEnd for ChannelEnd {
    fn close(&self) {
        self.0.finish();
    }

    fn reason(&self) -> &'static str {
        "hubChannelEnded"
    }
}

/// The streams of a launch here whose route goes to the hub: each takes one idle channel of that hub.
pub struct HubStreams(pub Arc<HubChannels>);

impl DeviceStreams for HubStreams {
    fn open(&self, hub: &str, target: StreamTarget) -> Result<DeviceStream, &'static str> {
        let service = match target {
            StreamTarget::PassThrough => Service::PassThrough,
            StreamTarget::Provider(server) => Service::parse(&format!("provider:{server}")).ok_or("streamInvalid")?,
        };
        // Only what the hub shares now, as it last said.
        if !self.0.shares(hub).is_some_and(|shares| shares.covers(&service)) {
            self.0.record(hub, "hubChannelUnavailable", "hubNotShared", &service);
            return Err("hubNotShared");
        }
        self.0.take(hub, &service)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::testing::scratch;
    use std::{io::BufRead, thread};

    const HUB: &str = "0123456789abcdef0123456789abcdef";

    fn fast() -> Waits {
        Waits { ping: Duration::from_millis(50), take: Duration::from_millis(300), answer: Duration::from_millis(300) }
    }

    fn shares() -> HubShares {
        HubShares { pass_through: true, pass_through_on: true, providers: Vec::new() }
    }

    /// Opens one standby channel as the hub would, and answers each hand-off with `answer`. Returns
    /// the hub's end, which reads what the app sends after the answer.
    fn standby(channels: &Arc<HubChannels>, service: Service, answer: &'static str) -> thread::JoinHandle<Vec<u8>> {
        let (app, hub) = UnixStream::pair().unwrap();
        let holder = channels.clone();
        thread::spawn(move || holder.hold(HUB, service, app));
        thread::spawn(move || {
            let mut hub = hub;
            let mut byte = [0u8; 1];
            loop {
                if hub.read(&mut byte).unwrap_or(0) == 0 {
                    return Vec::new();
                }
                match byte[0] {
                    PING => continue,
                    HANDOFF => break,
                    other => panic!("unexpected byte {other}"),
                }
            }
            hub.write_all(answer.as_bytes()).unwrap();
            let mut rest = Vec::new();
            let mut reader = std::io::BufReader::new(hub.try_clone().unwrap());
            let _ = reader.read_until(b'!', &mut rest);
            hub.write_all(b"back").unwrap();
            let _ = hub.shutdown(Shutdown::Both);
            rest
        })
    }

    fn wait_idle(channels: &HubChannels, service: &Service, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while channels.idle(HUB, service) != count {
            assert!(Instant::now() < deadline, "idle {} of {count}", channels.idle(HUB, service));
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_hub_that_just_handed_a_channel_stays_ready_while_every_channel_is_in_use() {
        let channels = Arc::new(HubChannels::with(None, fast()));
        channels.set_shares(HUB, shares());
        assert!(!channels.ready(HUB, &Service::PassThrough), "no channel came yet");
        let hub = standby(&channels, Service::PassThrough, "{\"ok\":\"stream\"}\n");
        wait_idle(&channels, &Service::PassThrough, 1);
        let DeviceStream { mut writer, .. } = HubStreams(channels.clone()).open(HUB, StreamTarget::PassThrough).unwrap();
        assert_eq!(channels.idle(HUB, &Service::PassThrough), 0);
        assert!(channels.ready(HUB, &Service::PassThrough), "the hub serves, and the next connection waits");
        writer.write_all(b"!").unwrap();
        hub.join().unwrap();
        channels.forget(HUB);
        assert!(!channels.ready(HUB, &Service::PassThrough), "a forgotten hub is not ready");
    }

    #[test]
    fn each_connection_takes_one_channel_and_bytes_go_both_ways() {
        let channels = Arc::new(HubChannels::with(None, fast()));
        channels.set_shares(HUB, shares());
        let first = standby(&channels, Service::PassThrough, "{\"ok\":\"stream\"}\n");
        let second = standby(&channels, Service::PassThrough, "{\"ok\":\"stream\"}\n");
        wait_idle(&channels, &Service::PassThrough, 2);
        // Pings go out while they wait, and never reach a connection.
        thread::sleep(Duration::from_millis(150));
        let streams = HubStreams(channels.clone());
        let DeviceStream { reader, mut writer, end } = streams.open(HUB, StreamTarget::PassThrough).unwrap();
        assert_eq!(channels.idle(HUB, &Service::PassThrough), 1, "one channel carries one connection");
        writer.write_all(b"CONNECT a:443!").unwrap();
        let mut answer = String::new();
        let mut reader = std::io::BufReader::new(reader);
        reader.read_line(&mut answer).unwrap();
        assert_eq!(answer, "{\"ok\":\"stream\"}\n");
        let mut rest = String::new();
        reader.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "back");
        end.close();
        assert_eq!(first.join().unwrap(), b"CONNECT a:443!");
        let _again = streams.open(HUB, StreamTarget::PassThrough).unwrap();
        assert_eq!(channels.idle(HUB, &Service::PassThrough), 0);
        drop(second);
    }

    #[test]
    fn without_a_channel_a_connection_fails_after_a_short_wait_and_is_logged() {
        let root = scratch("hub-none");
        let log = Arc::new(Log::open(root.join("log.jsonl")).unwrap());
        let channels = Arc::new(HubChannels::with(Some(log.clone()), fast()));
        let streams = HubStreams(channels.clone());
        // Nothing shared: the device never reaches the hub.
        assert_eq!(streams.open(HUB, StreamTarget::PassThrough).err(), Some("hubNotShared"));
        channels.set_shares(HUB, shares());
        let started = Instant::now();
        assert_eq!(streams.open(HUB, StreamTarget::PassThrough).err(), Some("hubChannelUnavailable"));
        assert!(started.elapsed() >= fast().take && started.elapsed() < Duration::from_secs(3));
        let entries = log.read();
        assert!(entries.iter().any(|entry| entry.request == "hubChannelUnavailable" && entry.outcome == "hubNotShared"));
        assert!(entries.iter().any(|entry| entry.request == "hubChannelUnavailable" && entry.outcome == "hubChannelUnavailable"));
    }

    #[test]
    fn a_dead_channel_is_skipped_and_a_refusal_of_the_hub_goes_on_as_a_word() {
        let channels = Arc::new(HubChannels::with(None, fast()));
        channels.set_shares(HUB, shares());
        // A channel whose hub went away.
        let (app, hub) = UnixStream::pair().unwrap();
        let holder = channels.clone();
        thread::spawn(move || holder.hold(HUB, Service::PassThrough, app));
        wait_idle(&channels, &Service::PassThrough, 1);
        drop(hub);
        let refusing = standby(&channels, Service::PassThrough, "{\"error\":\"passThroughOff\",\"x\":\"<b>\"}\n");
        let streams = HubStreams(channels.clone());
        let stream = streams.open(HUB, StreamTarget::PassThrough).unwrap();
        let mut line = String::new();
        std::io::BufReader::new(stream.reader).read_line(&mut line).unwrap();
        assert_eq!(line, "{\"error\":\"passThroughOff\"}\n");
        stream.end.close();
        let _ = refusing.join();
    }

    #[test]
    fn forgetting_a_hub_ends_its_idle_channels_and_its_shares() {
        let channels = Arc::new(HubChannels::with(None, fast()));
        channels.set_shares(HUB, shares());
        let (app, mut hub) = UnixStream::pair().unwrap();
        let holder = channels.clone();
        let held = thread::spawn(move || holder.hold(HUB, Service::PassThrough, app));
        wait_idle(&channels, &Service::PassThrough, 1);
        hub.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        channels.forget(HUB);
        held.join().unwrap();
        assert_eq!(channels.idle(HUB, &Service::PassThrough), 0);
        assert!(channels.shares(HUB).is_none());
        let mut rest = Vec::new();
        let _ = hub.read_to_end(&mut rest);
        assert!(rest.iter().all(|byte| *byte == PING));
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
        }
        .sanitized();
        assert!(!shares.pass_through_on);
        assert_eq!(shares.providers.len(), 1);
        assert_eq!(shares.providers[0].name, "Kimi");
        assert!(shares.covers(&Service::Provider("p-kimi".into())));
        assert!(!shares.covers(&Service::PassThrough));
    }
}
