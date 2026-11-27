//! The hub side of the services that this Mac shares with the devices it controls.
//!
//! This Mac is the hub. The devices it controls never control it and never connect to it, in any
//! sense, so the hub needs no Remote Login. A service flows from the hub to a device only through
//! SSH channels that the hub opens to that device.
//!
//! For each device it controls, the hub shares everything that is on here, less what the person
//! here kept back from that device (`controlled::Share`). For each device with something shared, it keeps a few standby
//! channels open to the helper of the device, `ssh <device> -- stream serve:<service>`, on the pool
//! of stream masters of that device (`super::stream`). The device holds them idle
//! (`super::hub_channels`). When an app there connects to the listener of its launch, the device
//! hands that one connection to one idle channel with a `HANDOFF` byte. The hub then checks again
//! that it shares that service with that device, answers one status line, and serves the bytes as
//! its own service does: the Pass-through with its public-internet-only filter
//! (`proxy::Streams::serve`), a provider server through its gateway session, which puts the key
//! of this Mac in (`providers::Providers::serve_stream`). The key never leaves this Mac.
//!
//! The pool opens a new channel for each one used, so a few always wait. It keeps at most
//! `Limits::per_device` channels for one device, and the masters carry at most
//! `stream::SESSIONS_PER_MASTER` each. An idle channel that sends no ping within
//! `Limits::silence`, or that waited `Limits::max_idle`, closes, and another one opens. A device
//! that does not answer is tried again later, each time a little later. Unsharing, removing the
//! device, losing Control there, and quitting end the channels of that device, those in use too.

use super::{
    hub_channels::{HANDOFF, PING},
    stream::Service,
};
use crate::providers::{DeviceStream, StreamEnd};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Condvar, Mutex, Weak,
    },
    thread,
    time::{Duration, Instant},
};

/// Opens one standby channel to a device for a service. The app opens it over SSH. A test gives its own.
pub trait ChannelOpener: Send + Sync + 'static {
    fn open(&self, device: &str, service: &Service) -> Result<DeviceStream, &'static str>;
}

/// Serves one connection that a device handed over. It gets one end of a socket pair.
pub type Serve = Box<dyn FnOnce(UnixStream) + Send>;

/// What the hub shares with one device now: the services, and the data the device shows of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub services: Vec<Service>,
    /// What `setHubShares` sends to that device. Data only.
    pub shares: Value,
}

/// The app around the pool: what it shares, how it serves, how it tells the device, and its log.
pub trait HubServices: Send + Sync + 'static {
    /// Every device that this Mac controls and shares something with now.
    fn wanted(&self) -> HashMap<String, Wanted>;
    /// Whether this Mac shares `service` with `device` now. It is asked on every connection, so an app
    /// keeps it cheap.
    fn shares_now(&self, device: &str, service: &Service) -> bool {
        self.wanted().get(device).is_some_and(|want| want.services.contains(service))
    }
    /// Readies one connection of `device` to `service`, or answers why it is refused now.
    fn ready(&self, device: &str, service: &Service) -> Result<Serve, &'static str>;
    /// Sends what is shared to the device, over the dispatch of this Mac to it.
    fn push(&self, device: &str, shares: &Value) -> Result<(), &'static str>;
    /// Adds an entry to the security log of this Mac. It never holds content.
    fn record(&self, device: &str, event: &str, outcome: &str, service: &Service);
}

/// The bounds of the pool. A test uses shorter times.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Idle channels kept for the Pass-through of one device. A desktop app opens many tunnels at once.
    pub idle_pass_through: usize,
    /// Idle channels kept for each provider server of one device.
    pub idle_provider: usize,
    /// Channels of one device at most, idle, opening, and in use.
    pub per_device: usize,
    /// An idle channel that sends nothing for this long is gone.
    pub silence: Duration,
    /// An idle channel closes after this long, and a new one replaces it.
    pub max_idle: Duration,
    /// A channel that is not ready after this long closes.
    pub open_timeout: Duration,
    /// How often the pool looks at its channels.
    pub tick: Duration,
    /// The first wait after a device did not answer, which doubles up to `backoff_max`.
    pub backoff: Duration,
    pub backoff_max: Duration,
}

pub const LIMITS: Limits = Limits {
    idle_pass_through: 8,
    idle_provider: 2,
    per_device: super::stream::MAX_MASTERS * super::stream::SESSIONS_PER_MASTER,
    silence: Duration::from_secs(45),
    max_idle: Duration::from_secs(10 * 60),
    open_timeout: Duration::from_secs(30),
    tick: Duration::from_secs(2),
    backoff: Duration::from_secs(3),
    // A device that restarts, as after an update, is back within seconds, and an app opened there meanwhile
    // waits for these channels. A device that is gone costs one connection attempt each time.
    backoff_max: Duration::from_secs(15),
};

/// How long the device has to close a served connection after the answer ended.
const DRAIN: Duration = Duration::from_secs(30);
/// The longest status line of a channel when it opens.
const MAX_LINE: usize = 256;
/// What the device gets when the hub shares nothing with it.
pub fn nothing_shared() -> Value {
    serde_json::json!({ "passThrough": false, "passThroughOn": false, "providers": [] })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Opening,
    Idle,
    Busy,
}

struct Channel {
    service: Service,
    state: State,
    created: Instant,
    last_seen: Instant,
    end: Option<Arc<dyn StreamEnd>>,
}

impl Channel {
    fn close(&self) {
        if let Some(end) = &self.end {
            end.close();
        }
    }
}

#[derive(Default)]
struct Device {
    channels: HashMap<u64, Channel>,
    /// No channel opens before this time, after the device did not answer.
    retry_at: Option<Instant>,
    failures: u32,
    /// What the device was last told, and whether it must be told again.
    pushed: Option<Value>,
    pushing: bool,
    /// A device that could not be told, such as one with an older version, is told again after this.
    push_retry_at: Option<Instant>,
    /// The services shared with the device at the last look.
    services: usize,
}

impl Device {
    fn live(&self) -> usize {
        self.channels.values().filter(|channel| channel.state != State::Opening).count()
    }
}

struct Inner {
    opener: Box<dyn ChannelOpener>,
    services: Box<dyn HubServices>,
    limits: Limits,
    devices: Mutex<HashMap<String, Device>>,
    next: AtomicU64,
    stopped: AtomicBool,
    wake: (Mutex<bool>, Condvar),
}

/// The standby channels of this hub, by device.
#[derive(Clone)]
pub struct Hub(Arc<Inner>);

/// What the pool holds for one device now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub opening: usize,
    pub idle: usize,
    pub busy: usize,
    /// The services shared with the device now. None when nothing is on for it here.
    pub services: usize,
}

impl Hub {
    pub fn start(opener: impl ChannelOpener, services: impl HubServices, limits: Limits) -> Self {
        let inner = Arc::new(Inner {
            opener: Box::new(opener),
            services: Box::new(services),
            limits,
            devices: Mutex::default(),
            next: AtomicU64::new(1),
            stopped: AtomicBool::new(false),
            wake: (Mutex::new(false), Condvar::new()),
        });
        let weak = Arc::downgrade(&inner);
        let _ = thread::Builder::new().name("hub-pool".into()).spawn(move || maintain(weak));
        Self(inner)
    }

    /// Looks at the shares now, for example right after one changed: what is no longer shared ends
    /// at once, and what is new starts to open.
    pub fn sync(&self) {
        let (lock, changed) = &self.0.wake;
        if let Ok(mut woken) = lock.lock() {
            *woken = true;
        }
        changed.notify_all();
    }

    /// Runs one pass in this thread, for a caller that must see its effect at once.
    pub fn sync_now(&self) {
        pass(&self.0);
    }

    /// Ends every channel of a device, those in use too, and forgets it.
    pub fn cut(&self, device: &str) {
        let gone = self.0.lock().remove(device);
        for channel in gone.iter().flat_map(|device| device.channels.values()) {
            channel.close();
        }
    }

    pub fn counts(&self, device: &str) -> Counts {
        let devices = self.0.lock();
        let mut counts = Counts { services: devices.get(device).map_or(0, |device| device.services), ..Counts::default() };
        for channel in devices.get(device).iter().flat_map(|device| device.channels.values()) {
            match channel.state {
                State::Opening => counts.opening += 1,
                State::Idle => counts.idle += 1,
                State::Busy => counts.busy += 1,
            }
        }
        counts
    }

    /// Ends every channel, when the app quits.
    pub fn stop(&self) {
        self.0.stopped.store(true, Ordering::SeqCst);
        let gone: Vec<Device> = self.0.lock().drain().map(|(_, device)| device).collect();
        for channel in gone.iter().flat_map(|device| device.channels.values()) {
            channel.close();
        }
        self.sync();
    }
}

impl Inner {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Device>> {
        self.devices.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn idle_target(&self, service: &Service) -> usize {
        match service {
            Service::PassThrough => self.limits.idle_pass_through,
            Service::Provider(_) => self.limits.idle_provider,
        }
    }
}

fn maintain(inner: Weak<Inner>) {
    loop {
        let Some(strong) = inner.upgrade() else { return };
        if strong.stopped.load(Ordering::SeqCst) {
            return;
        }
        pass(&strong);
        let tick = strong.limits.tick;
        let (lock, changed) = &strong.wake;
        let woken = lock.lock().unwrap_or_else(|error| error.into_inner());
        let (mut woken, _) = changed
            .wait_timeout_while(woken, tick, |woken| !*woken)
            .unwrap_or_else(|error| error.into_inner());
        *woken = false;
    }
}

/// One look at the pool: ends what is no longer shared or has gone quiet, opens what is missing,
/// and tells a device what changed.
fn pass(inner: &Arc<Inner>) {
    if inner.stopped.load(Ordering::SeqCst) {
        return;
    }
    let wanted = inner.services.wanted();
    let now = Instant::now();
    let limits = inner.limits;
    let mut to_close: Vec<Arc<dyn StreamEnd>> = Vec::new();
    let mut to_open: Vec<(String, Service)> = Vec::new();
    let mut to_push: Vec<(String, Value)> = Vec::new();
    {
        let mut devices = inner.lock();
        // A device that shares nothing now loses its channels, and is told once.
        let gone: Vec<String> = devices.keys().filter(|id| !wanted.contains_key(*id)).cloned().collect();
        for id in gone {
            let Some(device) = devices.get_mut(&id) else { continue };
            device.services = 0;
            for (_, channel) in device.channels.drain() {
                to_close.extend(channel.end);
            }
            let told_nothing = device.pushed.as_ref() == Some(&nothing_shared());
            if device.pushed.is_none() || told_nothing {
                devices.remove(&id);
            } else if !device.pushing && device.push_retry_at.is_none_or(|at| at <= now) {
                device.pushing = true;
                to_push.push((id, nothing_shared()));
            }
        }
        for (id, want) in &wanted {
            let device = devices.entry(id.clone()).or_default();
            device.services = want.services.len();
            device.channels.retain(|_, channel| {
                let keep = want.services.contains(&channel.service)
                    && match channel.state {
                        State::Opening => now.duration_since(channel.created) < limits.open_timeout,
                        State::Idle => {
                            now.duration_since(channel.last_seen) < limits.silence
                                && now.duration_since(channel.created) < limits.max_idle
                        }
                        State::Busy => true,
                    };
                if !keep {
                    to_close.extend(channel.end.clone());
                }
                keep
            });
            if device.pushed.as_ref() != Some(&want.shares)
                && !device.pushing
                && device.live() > 0
                && device.push_retry_at.is_none_or(|at| at <= now)
            {
                device.pushing = true;
                to_push.push((id.clone(), want.shares.clone()));
            }
            if device.retry_at.is_some_and(|at| at > now) {
                continue;
            }
            for service in &want.services {
                let waiting = device
                    .channels
                    .values()
                    .filter(|channel| channel.service == *service && channel.state != State::Busy)
                    .count();
                let mut missing = inner.idle_target(service).saturating_sub(waiting);
                // While a device has no channel that answered, one channel tries for all of them. A device with
                // live channels keeps up with its connections even after one channel failed to open.
                if device.live() == 0 {
                    let opening = device.channels.values().any(|channel| channel.state == State::Opening);
                    missing = usize::from(!opening).min(missing);
                }
                for _ in 0..missing {
                    if device.channels.len() >= limits.per_device {
                        break;
                    }
                    let id_channel = inner.next.fetch_add(1, Ordering::Relaxed);
                    device.channels.insert(
                        id_channel,
                        Channel { service: service.clone(), state: State::Opening, created: now, last_seen: now, end: None },
                    );
                    to_open.push((format!("{id}/{id_channel}"), service.clone()));
                }
            }
        }
    }
    for end in to_close {
        end.close();
    }
    for (key, service) in to_open {
        let inner = inner.clone();
        let _ = thread::Builder::new().name("hub-channel".into()).spawn(move || run_channel(&inner, &key, &service));
    }
    for (device, shares) in to_push {
        let inner = inner.clone();
        let _ = thread::Builder::new().name("hub-push".into()).spawn(move || {
            let outcome = inner.services.push(&device, &shares);
            let mut devices = inner.lock();
            if let Some(state) = devices.get_mut(&device) {
                state.pushing = false;
                if outcome.is_ok() {
                    state.pushed = Some(shares);
                    state.push_retry_at = None;
                } else {
                    state.push_retry_at = Some(Instant::now() + inner.limits.backoff_max);
                }
            }
        });
    }
}

/// Splits `<device>/<channel id>`.
fn split(key: &str) -> Option<(&str, u64)> {
    let (device, id) = key.split_once('/')?;
    Some((device, id.parse().ok()?))
}

/// Opens one channel and lives with it: waits while it is idle, and serves the one connection that
/// the device hands to it.
fn run_channel(inner: &Arc<Inner>, key: &str, service: &Service) {
    let Some((device, id)) = split(key) else { return };
    let opened = inner.opener.open(device, service);
    let DeviceStream { mut reader, writer, end } = match opened {
        Ok(stream) => stream,
        Err(code) => return failed(inner, device, id, code, service),
    };
    // The pool may have dropped it while it opened, so its end is set only while it is still listed.
    let listed = {
        let mut devices = inner.lock();
        match devices.get_mut(device).and_then(|state| state.channels.get_mut(&id)) {
            Some(channel) => {
                channel.end = Some(end.clone());
                true
            }
            None => false,
        }
    };
    if !listed || inner.stopped.load(Ordering::SeqCst) {
        return end.close();
    }
    match read_line(&mut reader) {
        Some(line) if is_ok(&line) => {}
        Some(line) => {
            end.close();
            return failed(inner, device, id, refusal(&line), service);
        }
        None => {
            let reason = end.reason();
            end.close();
            return failed(inner, device, id, reason, service);
        }
    }
    if !set_state(inner, device, id, State::Idle, true) {
        return end.close();
    }
    // Idle: the device sends only pings, then one hand-off.
    let mut byte = [0u8; 1];
    loop {
        match reader.read(&mut byte) {
            Ok(1) if byte[0] == PING => {
                if !touch(inner, device, id) {
                    return end.close();
                }
            }
            Ok(1) if byte[0] == HANDOFF => break,
            _ => {
                end.close();
                return drop_channel(inner, device, id);
            }
        }
    }
    if !set_state(inner, device, id, State::Busy, false) {
        return end.close();
    }
    // A new channel takes its place at once.
    inner_sync(inner);
    serve(inner, device, service, reader, writer, &end);
    end.close();
    drop_channel(inner, device, id);
    inner_sync(inner);
}

fn inner_sync(inner: &Arc<Inner>) {
    let (lock, changed) = &inner.wake;
    if let Ok(mut woken) = lock.lock() {
        *woken = true;
    }
    changed.notify_all();
}

/// Checks the share again, answers the status line, and serves the connection. The log holds the
/// service and the outcome, never content.
fn serve(
    inner: &Arc<Inner>,
    device: &str,
    service: &Service,
    reader: Box<dyn Read + Send>,
    mut writer: Box<dyn Write + Send>,
    end: &Arc<dyn StreamEnd>,
) {
    let shared = inner.services.shares_now(device, service);
    let ready = if shared { inner.services.ready(device, service) } else { Err("hubNotShared") };
    let serve = match ready {
        Ok(serve) => serve,
        Err(code) => {
            let _ = writer.write_all(format!("{}\n", serde_json::json!({ "error": code })).as_bytes());
            let _ = writer.flush();
            inner.services.record(device, "hubShareRefused", code, service);
            return;
        }
    };
    if writer.write_all(b"{\"ok\":\"stream\"}\n").and_then(|()| writer.flush()).is_err() {
        return;
    }
    inner.services.record(device, "hubShareServed", "ok", service);
    let Ok((ours, theirs)) = UnixStream::pair() else { return };
    let (Ok(mut into), Ok(mut out)) = (ours.try_clone(), ours.try_clone()) else { return };
    // The bytes of the device go to the service, and its answer goes back.
    let mut reader = reader;
    let (done, ended) = std::sync::mpsc::channel::<()>();
    let _ = thread::Builder::new().name("hub-in".into()).spawn(move || {
        let mut chunk = vec![0u8; 16 * 1024];
        while let Ok(read) = reader.read(&mut chunk) {
            if read == 0 || into.write_all(&chunk[..read]).is_err() {
                break;
            }
        }
        let _ = into.shutdown(Shutdown::Write);
        let _ = done.send(());
    });
    let answers = thread::Builder::new().name("hub-out".into()).spawn(move || {
        let mut chunk = vec![0u8; 16 * 1024];
        while let Ok(read) = out.read(&mut chunk) {
            if read == 0 || writer.write_all(&chunk[..read]).and_then(|()| writer.flush()).is_err() {
                break;
            }
        }
        // The end of the answer: the device reads it all before its side closes.
        drop(writer);
    });
    serve(theirs);
    if let Ok(answers) = answers {
        let _ = answers.join();
    }
    // Closing at once could drop the end of the answer on its way, so the device closes first.
    let _ = ended.recv_timeout(DRAIN);
    let _ = (ours, end);
}

fn read_line(reader: &mut Box<dyn Read + Send>) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match reader.read(&mut byte) {
            Ok(1) if byte[0] == b'\n' => return Some(line),
            Ok(1) if line.len() < MAX_LINE => line.push(byte[0]),
            _ => return None,
        }
    }
}

fn is_ok(line: &[u8]) -> bool {
    serde_json::from_slice::<Value>(line).ok().and_then(|value| value.get("ok").and_then(Value::as_str).map(str::to_owned)).as_deref()
        == Some("stream")
}

/// The word of a refusal of the device, and nothing else of its text.
fn refusal(line: &[u8]) -> &'static str {
    let code = serde_json::from_slice::<Value>(line).ok().and_then(|value| value.get("error").and_then(Value::as_str).map(str::to_owned));
    match code.as_deref() {
        Some("notPermitted") => "notPermitted",
        Some("notPaired") => "notPaired",
        Some("busy") => "busy",
        Some("streamCaller") => "streamCaller",
        Some("appNotRunning") => "appNotRunning",
        _ => "streamFailed",
    }
}

fn set_state(inner: &Inner, device: &str, id: u64, state: State, opened: bool) -> bool {
    let mut devices = inner.lock();
    let Some(entry) = devices.get_mut(device) else { return false };
    if opened {
        entry.failures = 0;
        entry.retry_at = None;
    }
    let Some(channel) = entry.channels.get_mut(&id) else { return false };
    channel.state = state;
    channel.last_seen = Instant::now();
    if state == State::Idle {
        channel.created = Instant::now();
    }
    true
}

fn touch(inner: &Inner, device: &str, id: u64) -> bool {
    let mut devices = inner.lock();
    match devices.get_mut(device).and_then(|entry| entry.channels.get_mut(&id)) {
        Some(channel) => {
            channel.last_seen = Instant::now();
            true
        }
        None => false,
    }
}

fn drop_channel(inner: &Inner, device: &str, id: u64) {
    let mut devices = inner.lock();
    if let Some(entry) = devices.get_mut(device) {
        entry.channels.remove(&id);
        // A device whose channels are all gone, such as one that restarted, is told again.
        if entry.live() == 0 {
            entry.pushed = None;
        }
    }
}

/// A channel that did not open. The device is tried again later, each time a little later, except
/// when its masters were only full.
fn failed(inner: &Inner, device: &str, id: u64, code: &'static str, service: &Service) {
    // Counted per minute, so a channel that cannot open says why instead of staying unseen.
    inner.services.record(device, "hubChannelFailed", code, service);
    let mut devices = inner.lock();
    let Some(entry) = devices.get_mut(device) else { return };
    entry.channels.remove(&id);
    if entry.live() == 0 {
        entry.pushed = None;
    }
    let wait = if code == "streamsFull" {
        inner.limits.backoff
    } else {
        entry.failures = entry.failures.saturating_add(1);
        let doubled = inner.limits.backoff.saturating_mul(1u32 << entry.failures.min(8).saturating_sub(1));
        doubled.min(inner.limits.backoff_max)
    };
    entry.retry_at = Some(Instant::now() + wait);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::remote::hub_channels::{HubChannels, HubShares, HubStreams, Waits};
    use crate::providers::{DeviceStreams, StreamTarget};
    use std::sync::atomic::AtomicUsize;

    pub const DEVICE: &str = "0123456789abcdef0123456789abcdef";

    pub fn fast() -> Limits {
        Limits {
            idle_pass_through: 3,
            idle_provider: 1,
            per_device: 6,
            silence: Duration::from_millis(600),
            max_idle: Duration::from_secs(30),
            open_timeout: Duration::from_secs(5),
            tick: Duration::from_millis(20),
            backoff: Duration::from_millis(50),
            backoff_max: Duration::from_millis(200),
        }
    }

    pub fn device_waits() -> Waits {
        Waits { ping: Duration::from_millis(100), take: Duration::from_millis(2000), answer: Duration::from_millis(2000) }
    }

    /// Closes a socket end, as killing ssh does.
    struct SocketEnd(UnixStream);

    /// Ends the writing half when dropped, as closing the input of ssh does.
    struct HalfClose(UnixStream);

    impl Write for HalfClose {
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

    impl StreamEnd for SocketEnd {
        fn close(&self) {
            let _ = self.0.shutdown(Shutdown::Both);
        }
    }

    /// Opens channels straight into the `HubChannels` of a device in this process, as the helper
    /// and the app socket do, without SSH.
    pub struct Loopback {
        pub channels: Arc<HubChannels>,
        pub opened: Arc<AtomicUsize>,
        pub refuse: Arc<Mutex<Option<&'static str>>>,
    }

    impl ChannelOpener for Loopback {
        fn open(&self, device: &str, service: &Service) -> Result<DeviceStream, &'static str> {
            if let Some(code) = *self.refuse.lock().unwrap() {
                return Err(code);
            }
            self.opened.fetch_add(1, Ordering::SeqCst);
            let (hub, app) = UnixStream::pair().map_err(|_| "streamFailed")?;
            let channels = self.channels.clone();
            let (service, device) = (service.clone(), device.to_owned());
            // The app socket answers `ok` and holds the channel.
            let mut answer = app.try_clone().map_err(|_| "streamFailed")?;
            thread::spawn(move || {
                let _ = answer.write_all(b"{\"ok\":\"stream\"}\n");
                channels.hold(&device, service, app);
            });
            let _ = device;
            Ok(DeviceStream {
                reader: Box::new(hub.try_clone().map_err(|_| "streamFailed")?),
                writer: Box::new(HalfClose(hub.try_clone().map_err(|_| "streamFailed")?)),
                end: Arc::new(SocketEnd(hub)),
            })
        }
    }

    /// Shares what `shared` holds with `DEVICE`, and echoes each served connection.
    pub struct Echo {
        pub shared: Arc<Mutex<Vec<Service>>>,
        pub log: Arc<Mutex<Vec<(String, String)>>>,
        pub pushed: Arc<Mutex<Vec<Value>>>,
        pub channels: Arc<HubChannels>,
    }

    impl HubServices for Echo {
        fn wanted(&self) -> HashMap<String, Wanted> {
            let services = self.shared.lock().unwrap().clone();
            if services.is_empty() {
                return HashMap::new();
            }
            let shares = serde_json::json!({ "passThrough": services.contains(&Service::PassThrough), "passThroughOn": true, "providers": [] });
            HashMap::from([(DEVICE.to_owned(), Wanted { services, shares })])
        }

        fn ready(&self, _device: &str, _service: &Service) -> Result<Serve, &'static str> {
            Ok(Box::new(|mut stream: UnixStream| {
                let mut chunk = [0u8; 64];
                if let Ok(read) = stream.read(&mut chunk) {
                    let _ = stream.write_all(&[b"echo:", &chunk[..read]].concat());
                }
            }))
        }

        fn push(&self, device: &str, shares: &Value) -> Result<(), &'static str> {
            self.pushed.lock().unwrap().push(shares.clone());
            let parsed: HubShares = serde_json::from_value(shares.clone()).map_err(|_| "badRequest")?;
            self.channels.set_shares(device, parsed);
            Ok(())
        }

        fn record(&self, _device: &str, event: &str, outcome: &str, _service: &Service) {
            self.log.lock().unwrap().push((event.to_owned(), outcome.to_owned()));
        }
    }

    pub struct Rig {
        pub hub: Hub,
        pub channels: Arc<HubChannels>,
        pub shared: Arc<Mutex<Vec<Service>>>,
        pub log: Arc<Mutex<Vec<(String, String)>>>,
        pub pushed: Arc<Mutex<Vec<Value>>>,
        pub opened: Arc<AtomicUsize>,
        pub refuse: Arc<Mutex<Option<&'static str>>>,
    }

    pub fn rig(services: Vec<Service>) -> Rig {
        let channels = Arc::new(HubChannels::with(None, device_waits()));
        let shared = Arc::new(Mutex::new(services));
        let (log, pushed, opened, refuse) = (Arc::default(), Arc::default(), Arc::default(), Arc::default());
        let hub = Hub::start(
            Loopback { channels: channels.clone(), opened: Arc::clone(&opened), refuse: Arc::clone(&refuse) },
            Echo { shared: shared.clone(), log: Arc::clone(&log), pushed: Arc::clone(&pushed), channels: channels.clone() },
            fast(),
        );
        Rig { hub, channels, shared, log, pushed, opened, refuse }
    }

    pub fn until(what: &str, check: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !check() {
            assert!(Instant::now() < deadline, "timed out: {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn echo(rig: &Rig, text: &[u8]) -> String {
        let DeviceStream { reader, mut writer, end } = HubStreams(rig.channels.clone()).open(DEVICE, StreamTarget::PassThrough).unwrap();
        writer.write_all(text).unwrap();
        let mut answer = String::new();
        let mut reader = reader;
        let _ = reader.read_to_string(&mut answer);
        end.close();
        answer
    }

    #[test]
    fn the_pool_keeps_its_idle_channels_and_replaces_each_one_used() {
        let rig = rig(vec![Service::PassThrough]);
        until("three idle", || rig.channels.idle(DEVICE, &Service::PassThrough) == 3);
        until("told the device", || rig.channels.shares(DEVICE).is_some_and(|shares| shares.pass_through));
        assert_eq!(echo(&rig, b"one"), "{\"ok\":\"stream\"}\necho:one");
        assert_eq!(echo(&rig, b"two"), "{\"ok\":\"stream\"}\necho:two");
        until("replaced", || rig.channels.idle(DEVICE, &Service::PassThrough) == 3 && rig.hub.counts(DEVICE).busy == 0);
        assert_eq!(rig.opened.load(Ordering::SeqCst), 5);
        let served = rig.log.lock().unwrap().iter().filter(|(event, _)| event == "hubShareServed").count();
        assert_eq!(served, 2);
        rig.hub.stop();
    }

    #[test]
    fn the_pool_never_passes_its_bound_for_one_device() {
        let rig = rig(vec![Service::PassThrough, Service::Provider("p-a".into()), Service::Provider("p-b".into()), Service::Provider("p-c".into())]);
        until("full", || rig.hub.counts(DEVICE).idle == 6);
        thread::sleep(Duration::from_millis(200));
        let counts = rig.hub.counts(DEVICE);
        assert_eq!(counts.idle + counts.opening + counts.busy, 6);
        rig.hub.stop();
    }

    #[test]
    fn unsharing_cuts_the_channels_at_once_and_tells_the_device() {
        let rig = rig(vec![Service::PassThrough]);
        until("idle", || rig.channels.idle(DEVICE, &Service::PassThrough) == 3);
        until("told", || rig.channels.shares(DEVICE).is_some());
        // A connection in use ends too.
        let busy = HubStreams(rig.channels.clone()).open(DEVICE, StreamTarget::PassThrough).unwrap();
        rig.shared.lock().unwrap().clear();
        rig.hub.sync_now();
        until("cut", || rig.channels.idle(DEVICE, &Service::PassThrough) == 0);
        let mut rest = Vec::new();
        let mut reader = busy.reader;
        let _ = reader.read_to_end(&mut rest);
        until("told nothing", || rig.channels.shares(DEVICE).is_none());
        assert_eq!(rig.pushed.lock().unwrap().last(), Some(&nothing_shared()));
        until("forgotten", || rig.hub.counts(DEVICE) == Counts::default());
        rig.hub.stop();
    }

    #[test]
    fn a_device_that_refuses_is_tried_again_later_with_one_channel() {
        let rig = rig(vec![Service::PassThrough]);
        *rig.refuse.lock().unwrap() = Some("sshUnreachable");
        thread::sleep(Duration::from_millis(300));
        assert_eq!(rig.channels.idle(DEVICE, &Service::PassThrough), 0);
        assert!(rig.pushed.lock().unwrap().is_empty(), "a device that never answered is not told");
        *rig.refuse.lock().unwrap() = None;
        until("recovered", || rig.channels.idle(DEVICE, &Service::PassThrough) == 3);
        rig.hub.stop();
    }

    #[test]
    fn a_quiet_channel_is_replaced() {
        let rig = rig(vec![Service::Provider("p-a".into())]);
        let provider = Service::Provider("p-a".into());
        until("idle", || rig.hub.counts(DEVICE).idle == 1);
        let first = rig.opened.load(Ordering::SeqCst);
        // The device side pings every 100 ms, so a channel stays; one silent for 600 ms goes.
        thread::sleep(Duration::from_millis(900));
        assert_eq!(rig.opened.load(Ordering::SeqCst), first, "a pinged channel stays");
        assert_eq!(rig.channels.idle(DEVICE, &provider), 1);
        rig.hub.stop();
        until("stopped", || rig.channels.idle(DEVICE, &provider) == 0);
    }
}
