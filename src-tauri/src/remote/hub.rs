//! The hub side of the services that this Mac shares with the devices it controls.
//!
//! This Mac is the hub. The devices it controls never control it and never connect to it, in any
//! sense, so the hub needs no Remote Login. A service flows from the hub to a device only through
//! SSH sessions that the hub opens to that device.
//!
//! For each device it controls, the hub shares everything that is on here, less what the person
//! here kept back from that device (`controlled::Share`). For each device and each service shared
//! with it, the hub keeps exactly one link open, `mux:hub:<service>` (`ssh -- lw-<device id> lw`, named in its first line), on an
//! SSH connection of its own (`stream::SshStreams::open_link`). The device holds it
//! (`super::hub_channels`). Every connection of an app there to that service is one stream inside
//! the link (`super::mux`): the device opens it, and the hub accepts it. The hub then checks again
//! that it shares that service with that device, answers one status line, and serves the bytes as
//! its own service does: the Pass-through with its public-internet-only filter
//! (`proxy::Streams::serve`), a provider server through its gateway session, which puts the key
//! of this Mac in (`providers::Providers::serve_stream`). The key never leaves this Mac.
//!
//! A link that drops opens again after `Limits::backoff`, and one that cannot open is tried again,
//! each time a little later, up to `Limits::backoff_max`. Unsharing, removing the device, losing
//! Control there, and quitting end the link of that device at once, and every stream in it.

use super::{mux, stream::Service};
use crate::providers::{DeviceStream, StreamEnd};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{Read, Write},
    os::unix::net::UnixStream,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Condvar, Mutex, Weak,
    },
    thread,
    time::{Duration, Instant},
};

/// Opens the SSH session of one link to a device for a service. The app opens it over SSH. A test
/// gives its own.
pub trait LinkOpener: Send + Sync + 'static {
    fn open(&self, device: &str, service: &Service) -> Result<DeviceStream, &'static str>;
}

/// Serves one connection of a device. It gets this side's end of its stream.
pub type Serve = Box<dyn FnOnce(UnixStream) + Send>;

/// What the hub shares with one device now: the services, and the data the device shows of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub services: Vec<Service>,
    /// What `setHubShares` sends to that device. Data only.
    pub shares: Value,
}

/// The app around the links: what it shares, how it serves, how it tells the device, and its log.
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

/// The times of the links. A test uses shorter ones.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// A link that is not up after this long closes, and counts as one that could not open.
    pub open_timeout: Duration,
    /// How often the hub looks at its links.
    pub tick: Duration,
    /// The wait before a link that dropped opens again, and the first wait after one could not open,
    /// which doubles up to `backoff_max`.
    pub backoff: Duration,
    pub backoff_max: Duration,
}

pub const LIMITS: Limits = Limits {
    open_timeout: Duration::from_secs(30),
    tick: Duration::from_secs(2),
    backoff: Duration::from_secs(3),
    // A device that restarts, as after an update, is back within seconds, and an app opened there meanwhile
    // waits for this link. A device that is gone costs one connection attempt each time.
    backoff_max: Duration::from_secs(15),
};

/// The longest status line of a link when it opens.
const MAX_LINE: usize = 256;
/// What the device gets when the hub shares nothing with it.
pub fn nothing_shared() -> Value {
    serde_json::json!({ "passThrough": false, "passThroughOn": false, "providers": [] })
}

/// One link of a device for one service: opening, up, or waiting to open again.
#[derive(Default)]
struct LinkState {
    /// Which try this is, so a try that ends late changes nothing.
    attempt: u64,
    /// When the try that is opening now began.
    opening: Option<Instant>,
    /// The ssh of the try, once it runs.
    end: Option<Arc<dyn StreamEnd>>,
    link: Option<Arc<mux::Link>>,
    /// No try begins before this time.
    retry_at: Option<Instant>,
    failures: u32,
}

impl LinkState {
    fn up(&self) -> bool {
        self.link.as_ref().is_some_and(|link| link.is_up())
    }

    /// Takes what must be closed, so it closes outside the lock.
    fn take(&mut self) -> Closing {
        self.opening = None;
        Closing { link: self.link.take(), end: self.end.take() }
    }
}

/// A link and its ssh, to close.
struct Closing {
    link: Option<Arc<mux::Link>>,
    end: Option<Arc<dyn StreamEnd>>,
}

impl Closing {
    fn close(self) {
        if let Some(link) = self.link {
            link.close();
        }
        if let Some(end) = self.end {
            end.close();
        }
    }
}

#[derive(Default)]
struct Device {
    links: HashMap<Service, LinkState>,
    /// What the device was last told, and whether it must be told again.
    pushed: Option<Value>,
    pushing: bool,
    /// A device that could not be told, such as one with an older version, is told again after this.
    push_retry_at: Option<Instant>,
    /// The services shared with the device at the last look.
    services: usize,
}

impl Device {
    fn up(&self) -> usize {
        self.links.values().filter(|state| state.up()).count()
    }
}

struct Inner {
    opener: Box<dyn LinkOpener>,
    services: Box<dyn HubServices>,
    limits: Limits,
    devices: Mutex<HashMap<String, Device>>,
    next: AtomicU64,
    stopped: AtomicBool,
    wake: (Mutex<bool>, Condvar),
}

/// The links of this hub, by device and service.
#[derive(Clone)]
pub struct Hub(Arc<Inner>);

/// What the hub holds for one device now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Links that are opening, and links that are up.
    pub opening: usize,
    pub up: usize,
    /// Streams open now on all links of the device.
    pub streams: usize,
    /// The services shared with the device now. None when nothing is on for it here.
    pub services: usize,
}

impl Hub {
    pub fn start(opener: impl LinkOpener, services: impl HubServices, limits: Limits) -> Self {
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
        let _ = thread::Builder::new().name("hub-links".into()).spawn(move || maintain(weak));
        Self(inner)
    }

    /// Looks at the shares now, for example right after one changed: what is no longer shared ends
    /// at once, and what is new starts to open.
    pub fn sync(&self) {
        wake(&self.0);
    }

    /// Runs one pass in this thread, for a caller that must see its effect at once.
    pub fn sync_now(&self) {
        pass(&self.0);
    }

    /// Ends every link of a device, and the streams in them, and forgets it.
    pub fn cut(&self, device: &str) {
        let gone = self.0.lock().remove(device);
        for (_, mut state) in gone.into_iter().flat_map(|device| device.links) {
            state.take().close();
        }
    }

    pub fn counts(&self, device: &str) -> Counts {
        let devices = self.0.lock();
        let Some(device) = devices.get(device) else { return Counts::default() };
        let mut counts = Counts { services: device.services, ..Counts::default() };
        for state in device.links.values() {
            match &state.link {
                Some(link) if link.is_up() => {
                    counts.up += 1;
                    counts.streams += link.streams();
                }
                _ if state.opening.is_some() => counts.opening += 1,
                _ => {}
            }
        }
        counts
    }

    /// Streams open now on the link of a device for one service. A link carries `mux::MAX_STREAMS` at most.
    pub fn streams(&self, device: &str, service: &Service) -> usize {
        let devices = self.0.lock();
        let link = devices.get(device).and_then(|device| device.links.get(service)).and_then(|state| state.link.as_ref());
        link.filter(|link| link.is_up()).map_or(0, |link| link.streams())
    }

    /// Ends every link, when the app quits.
    pub fn stop(&self) {
        self.0.stopped.store(true, Ordering::SeqCst);
        let gone: Vec<Device> = self.0.lock().drain().map(|(_, device)| device).collect();
        for (_, mut state) in gone.into_iter().flat_map(|device| device.links) {
            state.take().close();
        }
        self.sync();
    }
}

impl Inner {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Device>> {
        self.devices.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// The state of one try, when it is still the current one.
    fn with_try<T>(&self, device: &str, service: &Service, attempt: u64, change: impl FnOnce(&mut Device) -> T) -> Option<T> {
        let mut devices = self.lock();
        let entry = devices.get_mut(device)?;
        if entry.links.get(service)?.attempt != attempt {
            return None;
        }
        Some(change(entry))
    }
}

fn wake(inner: &Inner) {
    let (lock, changed) = &inner.wake;
    if let Ok(mut woken) = lock.lock() {
        *woken = true;
    }
    changed.notify_all();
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

/// One look at the links: ends what is no longer shared or did not open in time, opens what is
/// missing, and tells a device what changed.
fn pass(inner: &Arc<Inner>) {
    if inner.stopped.load(Ordering::SeqCst) {
        return;
    }
    let wanted = inner.services.wanted();
    let now = Instant::now();
    let limits = inner.limits;
    let mut to_close: Vec<Closing> = Vec::new();
    let mut to_open: Vec<(String, Service, u64)> = Vec::new();
    let mut to_push: Vec<(String, Value)> = Vec::new();
    {
        let mut devices = inner.lock();
        // A device that shares nothing now loses its links, and is told once.
        let gone: Vec<String> = devices.keys().filter(|id| !wanted.contains_key(*id)).cloned().collect();
        for id in gone {
            let Some(device) = devices.get_mut(&id) else { continue };
            device.services = 0;
            for (_, mut state) in device.links.drain() {
                to_close.push(state.take());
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
            device.links.retain(|service, state| {
                let keep = want.services.contains(service);
                if !keep {
                    to_close.push(state.take());
                }
                keep
            });
            // A try that hangs is cut. Its thread then counts it as one that could not open.
            for state in device.links.values_mut() {
                if state.opening.is_some_and(|at| now.duration_since(at) >= limits.open_timeout) {
                    to_close.push(Closing { link: None, end: state.end.take() });
                }
            }
            if device.pushed.as_ref() != Some(&want.shares)
                && !device.pushing
                && device.up() > 0
                && device.push_retry_at.is_none_or(|at| at <= now)
            {
                device.pushing = true;
                to_push.push((id.clone(), want.shares.clone()));
            }
            for service in &want.services {
                let state = device.links.entry(service.clone()).or_default();
                if state.link.is_some() || state.opening.is_some() || state.retry_at.is_some_and(|at| at > now) {
                    continue;
                }
                state.attempt = inner.next.fetch_add(1, Ordering::Relaxed);
                state.opening = Some(now);
                to_open.push((id.clone(), service.clone(), state.attempt));
            }
        }
    }
    for closing in to_close {
        closing.close();
    }
    for (device, service, attempt) in to_open {
        let inner = inner.clone();
        let _ = thread::Builder::new().name("hub-link".into()).spawn(move || run_link(&inner, &device, &service, attempt));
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

/// Opens one link and lives with it: serves every stream that the device opens in it, until it
/// drops or is closed.
fn run_link(inner: &Arc<Inner>, device: &str, service: &Service, attempt: u64) {
    let DeviceStream { mut reader, writer, end } = match inner.opener.open(device, service) {
        Ok(stream) => stream,
        Err(code) => return failed(inner, device, service, attempt, code),
    };
    // The hub may have dropped the try while it opened, so its end is kept only while it is current.
    let current = inner.with_try(device, service, attempt, |entry| {
        if let Some(state) = entry.links.get_mut(service) {
            state.end = Some(end.clone());
        }
    });
    if current.is_none() || inner.stopped.load(Ordering::SeqCst) {
        return end.close();
    }
    match read_line(&mut reader) {
        Some(line) if is_ok(&line) => {}
        Some(line) => {
            end.close();
            return failed(inner, device, service, attempt, refusal(&line));
        }
        None => {
            let reason = end.reason();
            end.close();
            return failed(inner, device, service, attempt, reason);
        }
    }
    let weak = Arc::downgrade(inner);
    let (owner, shared) = (device.to_owned(), service.clone());
    let accept: mux::Accept = Arc::new(move |stream| {
        if let Some(inner) = weak.upgrade() {
            serve(&inner, &owner, &shared, stream);
        }
    });
    let link = match mux::join_pipes(reader, writer).map_err(|_| "streamFailed").and_then(|transport| mux::Link::start(transport, Some(accept))) {
        Ok(link) => link,
        Err(code) => {
            end.close();
            return failed(inner, device, service, attempt, code);
        }
    };
    let listed = inner.with_try(device, service, attempt, |entry| {
        if let Some(state) = entry.links.get_mut(service) {
            state.link = Some(link.clone());
            state.opening = None;
            state.failures = 0;
            state.retry_at = None;
        }
    });
    if listed.is_none() || inner.stopped.load(Ordering::SeqCst) {
        link.close();
        return end.close();
    }
    // The device is told what is shared as soon as a link is up.
    wake(inner);
    link.wait();
    link.close();
    end.close();
    inner.with_try(device, service, attempt, |entry| {
        if let Some(state) = entry.links.get_mut(service) {
            state.take();
            state.retry_at = Some(Instant::now() + inner.limits.backoff);
        }
        // A device whose links are all gone, such as one that restarted, is told again.
        if entry.up() == 0 {
            entry.pushed = None;
        }
    });
    wake(inner);
}

/// Checks the share again, answers the status line, and serves one stream. The log holds the
/// service and the outcome, never content.
fn serve(inner: &Arc<Inner>, device: &str, service: &Service, mut stream: UnixStream) {
    let shared = inner.services.shares_now(device, service);
    let ready = if shared { inner.services.ready(device, service) } else { Err("hubNotShared") };
    let serve = match ready {
        Ok(serve) => serve,
        Err(code) => {
            let _ = stream.write_all(format!("{}\n", serde_json::json!({ "error": code })).as_bytes());
            inner.services.record(device, "hubShareRefused", code, service);
            return;
        }
    };
    if stream.write_all(b"{\"ok\":\"stream\"}\n").is_err() {
        return;
    }
    inner.services.record(device, "hubShareServed", "ok", service);
    serve(stream);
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

/// A link that did not open. It is tried again later, each time a little later.
fn failed(inner: &Inner, device: &str, service: &Service, attempt: u64, code: &'static str) {
    // Counted per minute, so a link that cannot open says why instead of staying unseen.
    inner.services.record(device, "hubChannelFailed", code, service);
    inner.with_try(device, service, attempt, |entry| {
        if let Some(state) = entry.links.get_mut(service) {
            state.take();
            state.failures = state.failures.saturating_add(1);
            let doubled = inner.limits.backoff.saturating_mul(1u32 << state.failures.min(8).saturating_sub(1));
            state.retry_at = Some(Instant::now() + doubled.min(inner.limits.backoff_max));
        }
        if entry.up() == 0 {
            entry.pushed = None;
        }
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::providers::{DeviceStreams, StreamTarget};
    use crate::remote::hub_channels::{HubChannels, HubShares, HubStreams};
    use std::sync::atomic::AtomicUsize;

    pub const DEVICE: &str = "0123456789abcdef0123456789abcdef";

    pub fn fast() -> Limits {
        Limits {
            open_timeout: Duration::from_secs(5),
            tick: Duration::from_millis(20),
            backoff: Duration::from_millis(50),
            backoff_max: Duration::from_millis(200),
        }
    }

    /// Closes a socket end, as killing ssh does.
    struct SocketEnd(UnixStream);

    impl StreamEnd for SocketEnd {
        fn close(&self) {
            mux::end(&self.0);
        }
    }

    /// Opens links straight into the `HubChannels` of a device in this process, as the helper and
    /// the app socket do, without SSH. It keeps the device's end of each, so a test can drop one.
    pub struct Loopback {
        pub channels: Arc<HubChannels>,
        pub opened: Arc<AtomicUsize>,
        pub refuse: Arc<Mutex<Option<&'static str>>>,
        pub ends: Arc<Mutex<Vec<UnixStream>>>,
    }

    impl LinkOpener for Loopback {
        fn open(&self, device: &str, service: &Service) -> Result<DeviceStream, &'static str> {
            if let Some(code) = *self.refuse.lock().unwrap() {
                return Err(code);
            }
            self.opened.fetch_add(1, Ordering::SeqCst);
            let (hub, app) = UnixStream::pair().map_err(|_| "streamFailed")?;
            self.ends.lock().unwrap().push(app.try_clone().map_err(|_| "streamFailed")?);
            let (channels, service, device) = (self.channels.clone(), service.clone(), device.to_owned());
            // The app socket answers `ok` and holds the link.
            thread::spawn(move || {
                let mut app = app;
                let _ = app.write_all(b"{\"ok\":\"stream\"}\n");
                channels.hold(&device, service, app);
            });
            Ok(DeviceStream {
                reader: Box::new(hub.try_clone().map_err(|_| "streamFailed")?),
                writer: Box::new(hub.try_clone().map_err(|_| "streamFailed")?),
                end: Arc::new(SocketEnd(hub)),
            })
        }
    }

    /// Shares what `shared` holds with `DEVICE`, and echoes each served connection until it ends.
    /// While `refuse` holds a code, it refuses the next connection with it.
    pub struct Echo {
        pub shared: Arc<Mutex<Vec<Service>>>,
        pub log: Arc<Mutex<Vec<(String, String)>>>,
        pub pushed: Arc<Mutex<Vec<Value>>>,
        pub channels: Arc<HubChannels>,
        pub refuse: Arc<Mutex<Option<&'static str>>>,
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
            if let Some(code) = self.refuse.lock().unwrap().take() {
                return Err(code);
            }
            Ok(Box::new(|mut stream: UnixStream| {
                let _ = stream.write_all(b"echo:");
                let mut chunk = [0u8; 4096];
                while let Ok(read) = stream.read(&mut chunk) {
                    if read == 0 || stream.write_all(&chunk[..read]).is_err() {
                        break;
                    }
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
        pub refuse_link: Arc<Mutex<Option<&'static str>>>,
        pub refuse_stream: Arc<Mutex<Option<&'static str>>>,
        pub ends: Arc<Mutex<Vec<UnixStream>>>,
    }

    pub fn rig(services: Vec<Service>) -> Rig {
        let channels = Arc::new(HubChannels::with(None, Duration::from_secs(2)));
        let shared = Arc::new(Mutex::new(services));
        let (log, pushed, opened, refuse_link, refuse_stream, ends) =
            (Arc::default(), Arc::default(), Arc::default(), Arc::default(), Arc::default(), Arc::default());
        let hub = Hub::start(
            Loopback { channels: channels.clone(), opened: Arc::clone(&opened), refuse: Arc::clone(&refuse_link), ends: Arc::clone(&ends) },
            Echo {
                shared: shared.clone(),
                log: Arc::clone(&log),
                pushed: Arc::clone(&pushed),
                channels: channels.clone(),
                refuse: Arc::clone(&refuse_stream),
            },
            fast(),
        );
        Rig { hub, channels, shared, log, pushed, opened, refuse_link, refuse_stream, ends }
    }

    pub fn until(what: &str, check: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !check() {
            assert!(Instant::now() < deadline, "timed out: {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn open(rig: &Rig) -> DeviceStream {
        HubStreams(rig.channels.clone()).open(DEVICE, StreamTarget::PassThrough).unwrap()
    }

    /// Sends `text`, ends the request, and reads the whole answer.
    fn echo(rig: &Rig, text: &str) -> String {
        let DeviceStream { mut reader, writer, end } = open(rig);
        let mut writer = writer;
        writer.write_all(text.as_bytes()).unwrap();
        drop(writer);
        let mut answer = String::new();
        let _ = reader.read_to_string(&mut answer);
        end.close();
        answer
    }

    fn served(rig: &Rig) -> usize {
        rig.log.lock().unwrap().iter().filter(|(event, _)| event == "hubShareServed").count()
    }

    #[test]
    fn one_link_carries_two_hundred_connections_at_once_and_each_echoes_intact() {
        let rig = rig(vec![Service::PassThrough]);
        until("up", || rig.channels.ready(DEVICE, &Service::PassThrough));
        until("told the device", || rig.channels.shares(DEVICE).is_some_and(|shares| shares.pass_through));
        let rig_ref = &rig;
        thread::scope(|scope| {
            for index in 0..200 {
                scope.spawn(move || {
                    let text = format!("connection {index} ").repeat(20);
                    assert_eq!(echo(rig_ref, &text), format!("{{\"ok\":\"stream\"}}\necho:{text}"), "{index}");
                });
            }
        });
        assert_eq!(rig.opened.load(Ordering::SeqCst), 1, "one SSH session for the service");
        assert_eq!(served(&rig), 200);
        until("streams ended", || rig.hub.counts(DEVICE).streams == 0);
        assert_eq!(rig.hub.counts(DEVICE), Counts { opening: 0, up: 1, streams: 0, services: 1 });
        rig.hub.stop();
    }

    #[test]
    fn each_service_has_exactly_one_link() {
        let rig = rig(vec![Service::PassThrough, Service::Provider("p-a".into()), Service::Provider("p-b".into())]);
        until("up", || rig.hub.counts(DEVICE).up == 3);
        thread::sleep(Duration::from_millis(200));
        assert_eq!(rig.opened.load(Ordering::SeqCst), 3);
        rig.hub.stop();
    }

    #[test]
    fn a_refused_share_refuses_that_stream_only() {
        let rig = rig(vec![Service::PassThrough]);
        until("up", || rig.channels.ready(DEVICE, &Service::PassThrough));
        until("told", || rig.channels.shares(DEVICE).is_some());
        let mut open = open(&rig);
        *rig.refuse_stream.lock().unwrap() = Some("passThroughOff");
        assert_eq!(echo(&rig, "no"), "{\"error\":\"passThroughOff\"}\n");
        // The stream that was open, and the next one, go on.
        open.writer.write_all(b"still").unwrap();
        let mut answer = vec![0u8; "{\"ok\":\"stream\"}\necho:still".len()];
        open.reader.read_exact(&mut answer).unwrap();
        assert!(answer.ends_with(b"echo:still"));
        assert_eq!(echo(&rig, "yes"), "{\"ok\":\"stream\"}\necho:yes");
        assert!(rig.log.lock().unwrap().contains(&("hubShareRefused".into(), "passThroughOff".into())));
        assert_eq!(rig.opened.load(Ordering::SeqCst), 1);
        rig.hub.stop();
    }

    #[test]
    fn a_link_that_drops_ends_its_streams_and_opens_again() {
        let rig = rig(vec![Service::PassThrough]);
        until("up", || rig.channels.ready(DEVICE, &Service::PassThrough));
        until("told", || rig.channels.shares(DEVICE).is_some());
        let busy = open(&rig);
        // The SSH session drops, as when the network goes.
        for end in rig.ends.lock().unwrap().drain(..) {
            mux::end(&end);
        }
        let mut reader = busy.reader;
        let mut rest = Vec::new();
        let _ = reader.read_to_end(&mut rest);
        assert_eq!(rest, b"{\"ok\":\"stream\"}\necho:", "the stream ended with its link");
        until("opened again", || rig.opened.load(Ordering::SeqCst) == 2 && rig.channels.ready(DEVICE, &Service::PassThrough));
        assert_eq!(echo(&rig, "back"), "{\"ok\":\"stream\"}\necho:back");
        rig.hub.stop();
    }

    #[test]
    fn unsharing_cuts_the_link_at_once_and_tells_the_device() {
        let rig = rig(vec![Service::PassThrough]);
        until("up", || rig.channels.ready(DEVICE, &Service::PassThrough));
        until("told", || rig.channels.shares(DEVICE).is_some());
        // A connection in use ends too.
        let busy = open(&rig);
        rig.shared.lock().unwrap().clear();
        rig.hub.sync_now();
        until("cut", || !rig.channels.ready(DEVICE, &Service::PassThrough));
        let mut rest = Vec::new();
        let mut reader = busy.reader;
        let _ = reader.read_to_end(&mut rest);
        until("told nothing", || rig.channels.shares(DEVICE).is_none());
        assert_eq!(rig.pushed.lock().unwrap().last(), Some(&nothing_shared()));
        until("forgotten", || rig.hub.counts(DEVICE) == Counts::default());
        rig.hub.stop();
    }

    #[test]
    fn removing_the_device_and_quitting_close_the_link() {
        let rig = rig(vec![Service::PassThrough]);
        until("up", || rig.channels.ready(DEVICE, &Service::PassThrough));
        until("told", || rig.channels.shares(DEVICE).is_some());
        let busy = open(&rig);
        rig.hub.cut(DEVICE);
        let mut rest = Vec::new();
        let mut reader = busy.reader;
        let _ = reader.read_to_end(&mut rest);
        assert_eq!(rest, b"{\"ok\":\"stream\"}\necho:", "the stream ended with its link");
        // The share is still on in this test, so the next look opens it again.
        until("again", || rig.opened.load(Ordering::SeqCst) == 2 && rig.channels.ready(DEVICE, &Service::PassThrough));
        assert_eq!(rig.opened.load(Ordering::SeqCst), 2);
        rig.hub.stop();
        until("stopped", || !rig.channels.ready(DEVICE, &Service::PassThrough));
        thread::sleep(Duration::from_millis(200));
        assert_eq!(rig.opened.load(Ordering::SeqCst), 2, "nothing opens after quit");
    }

    #[test]
    fn a_device_that_refuses_is_tried_again_later_and_each_failure_is_logged() {
        let rig = rig(vec![Service::PassThrough]);
        *rig.refuse_link.lock().unwrap() = Some("sshUnreachable");
        thread::sleep(Duration::from_millis(300));
        assert!(!rig.channels.ready(DEVICE, &Service::PassThrough));
        assert!(rig.pushed.lock().unwrap().is_empty(), "a device that never answered is not told");
        let failures = rig.log.lock().unwrap().iter().filter(|entry| **entry == ("hubChannelFailed".into(), "sshUnreachable".into())).count();
        // 50, 100, 200, 200 ms: a few tries, not one per tick.
        assert!((2..=6).contains(&failures), "{failures}");
        *rig.refuse_link.lock().unwrap() = None;
        until("recovered", || rig.channels.ready(DEVICE, &Service::PassThrough));
        rig.hub.stop();
    }

    #[test]
    fn the_device_refuses_a_stream_past_the_bound_with_its_code() {
        let rig = rig(vec![Service::PassThrough]);
        until("up", || rig.channels.ready(DEVICE, &Service::PassThrough));
        until("told", || rig.channels.shares(DEVICE).is_some());
        let streams = HubStreams(rig.channels.clone());
        let mut open: Vec<DeviceStream> = (0..mux::MAX_STREAMS).map(|_| streams.open(DEVICE, StreamTarget::PassThrough).unwrap()).collect();
        assert_eq!(streams.open(DEVICE, StreamTarget::PassThrough).err(), Some("hubStreamsFull"));
        // Both sides count the streams in use, as the Pass-through card shows them.
        assert_eq!(rig.channels.streams(DEVICE, &Service::PassThrough), mux::MAX_STREAMS);
        until("counted on the hub", || rig.hub.streams(DEVICE, &Service::PassThrough) == mux::MAX_STREAMS);
        assert_eq!(rig.hub.streams(DEVICE, &Service::Provider("p-none".into())), 0);
        if let Some(stream) = open.pop() {
            stream.end.close();
        }
        until("a place freed", || rig.channels.streams(DEVICE, &Service::PassThrough) < mux::MAX_STREAMS);
        assert!(streams.open(DEVICE, StreamTarget::PassThrough).is_ok());
        rig.hub.stop();
    }
}
