//! The hub side of the services that this Mac shares with the devices it controls.
//!
//! This device is the hub. The devices it controls never control it. A service flows from the hub to a device only
//! through links that the hub opens to that device: an SSH session of its own, or one stream on the link that a device
//! without an SSH server keeps open to the hub (`super::route`).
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
//!
//! # Bridges
//!
//! The hub also bridges what another device it controls has on, its Pass-through and each provider
//! server there, to every other device it controls (`Service::Bridged`, `via:<device id>:<service>`).
//! It reads what is on there with its Control (`getSharedProviders`, `Bridge`), and shares it as its
//! own: one link `mux:hub:via:<device id>:<service>` to the device that uses it. For each stream there,
//! the hub checks again that it shares it with that device, that it still controls the device that
//! serves it, and that it is on there (`bridge_covers`). It then opens one stream on its own link to
//! that device (`mux:<service>`, `super::stream::SshStreams`), which checks Control and the service
//! again, and splices the two (`bridge`). Neither device connects to the hub or to the
//! other one. A device never gets a service of its own back, nor anything of a peer the hub does not
//! control. The key of a provider server stays on the device that serves it.

use super::{
    controlled::Controlled,
    hub_channels::BridgedShares,
    mux,
    stream::Service,
};
use crate::platform::Duplex;
use crate::providers::{DeviceStream, SharedServer, StreamEnd};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{Read, Write},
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
pub type Serve = Box<dyn FnOnce(Duplex) + Send>;

/// What the hub shares with one device now: the services, and the data the device shows of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub services: Vec<Service>,
    /// What `setHubShares` sends to that device. Data only. Nothing for a device that this one does not control:
    /// it has only the link that it controls this one with.
    pub shares: Option<Value>,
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
/// How long the device that serves a bridged service has to answer a new stream, a new SSH
/// connection to it included.
pub const BRIDGE_ANSWER: Duration = Duration::from_secs(20);

/// What a device this hub controls has on now, as it answered with Control (`getSharedProviders`).
/// Data only: its name as text, never an address or a key.
#[derive(Clone, Debug, PartialEq)]
pub struct Bridge {
    pub name: String,
    pub pass_through: bool,
    /// Its provider servers, with their model names.
    pub providers: Vec<SharedServer>,
}

impl Bridge {
    /// The servers that are on there and that a launch could use.
    fn on(&self) -> impl Iterator<Item = &SharedServer> {
        self.providers.iter().filter(|server| server.on && server.models.is_some())
    }

    /// Whether a service of that device is on there.
    pub fn serves(&self, service: &Service) -> bool {
        match service {
            Service::PassThrough => self.pass_through,
            Service::Provider(id) => self.on().any(|server| server.id == *id),
            Service::Screen | Service::UseApplication | Service::Control | Service::Bridged { .. } => false,
        }
    }

    /// Whether it has anything on to bridge.
    pub fn is_empty(&self) -> bool {
        !self.pass_through && self.on().next().is_none()
    }
}

/// What the hub bridges to the device `consumer`: what is on at every other device it controls,
/// less what is kept back from `consumer`. Never a service of `consumer` itself, and never one of a
/// device that is not in `devices`, the devices this Mac controls.
pub fn bridged_for(consumer: &Controlled, devices: &[Controlled], bridges: &HashMap<String, Bridge>) -> (Vec<Service>, Vec<BridgedShares>) {
    let (mut services, mut shares) = (Vec::new(), Vec::new());
    for device in devices.iter().filter(|device| device.id != consumer.id) {
        let Some(bridge) = bridges.get(&device.id) else { continue };
        let covered = |service: Service| consumer.share.covers(&Service::bridged(&device.id, service));
        let pass_through = bridge.pass_through && covered(Service::PassThrough);
        let providers: Vec<SharedServer> = bridge.on().filter(|server| covered(Service::Provider(server.id.clone()))).cloned().collect();
        if !pass_through && providers.is_empty() {
            continue;
        }
        if pass_through {
            services.push(Service::bridged(&device.id, Service::PassThrough));
        }
        services.extend(providers.iter().map(|server| Service::bridged(&device.id, Service::Provider(server.id.clone()))));
        shares.push(BridgedShares { device: device.id.clone(), name: bridge.name.clone(), pass_through, providers });
    }
    (services, shares)
}

/// A service that the hub can bridge to a device now, as Customize offers to keep it back: its name
/// (`via:<device id>:<service>`), the name of the device that serves it, and its own. Text only.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeChoice {
    pub name: String,
    pub device: String,
    pub title: Option<String>,
    pub icon: String,
}

/// What the hub can bridge to `consumer` now, kept back or not: what is on at every other device it controls.
pub fn bridge_choices(consumer: &str, devices: &[Controlled], bridges: &HashMap<String, Bridge>) -> Vec<BridgeChoice> {
    let mut choices = Vec::new();
    for device in devices.iter().filter(|device| device.id != consumer) {
        let Some(bridge) = bridges.get(&device.id) else { continue };
        if bridge.pass_through {
            let name = Service::bridged(&device.id, Service::PassThrough).argument();
            choices.push(BridgeChoice { name, device: bridge.name.clone(), title: None, icon: "server".into() });
        }
        for server in bridge.on() {
            let name = Service::bridged(&device.id, Service::Provider(server.id.clone())).argument();
            choices.push(BridgeChoice { name, device: bridge.name.clone(), title: Some(server.name.clone()), icon: server.icon.clone() });
        }
    }
    choices
}

/// Whether the hub bridges `service` to `consumer` now: both are devices it controls, they are not
/// the same device, `consumer` does not keep it back, and it is on there. It is asked on every stream.
pub fn bridge_covers(consumer: &str, service: &Service, devices: &[Controlled], bridges: &HashMap<String, Bridge>) -> bool {
    let Service::Bridged { device, service: inner } = service else { return false };
    let Some(consumer) = devices.iter().find(|found| found.id == consumer) else { return false };
    *device != consumer.id
        && consumer.share.covers(service)
        && devices.iter().any(|found| found.id == *device)
        && bridges.get(device).is_some_and(|bridge| bridge.serves(inner))
}

/// Readies one bridged stream on `opened`, a new stream on the link of this hub to the device that
/// serves it: reads its status line within `wait`, and splices the rest to the stream of the device
/// that uses it. A refusal there goes on as its word.
pub fn bridge(opened: DeviceStream, wait: Duration) -> Result<Serve, &'static str> {
    let DeviceStream { mut reader, writer, end } = opened;
    let (answered, waiting) = std::sync::mpsc::channel::<()>();
    let watched = end.clone();
    thread::spawn(move || {
        if waiting.recv_timeout(wait) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            watched.close();
        }
    });
    let line = read_line(&mut reader);
    let _ = answered.send(());
    let Some(line) = line else {
        end.close();
        return Err("hubBridgeUnavailable");
    };
    if !is_ok(&line) {
        end.close();
        return Err(refusal(&line));
    }
    Ok(Box::new(move |stream: Duplex| {
        splice(stream, reader, writer);
        end.close();
    }))
}

/// Copies the stream of the device that uses a bridged service and the stream to the device that
/// serves it, each direction apart. The end of the request drops `writer`, which ends the writing
/// there (`HalfClose`), so the answer still comes back. A direction that breaks ends both.
fn splice(stream: Duplex, mut reader: Box<dyn Read + Send>, writer: Box<dyn Write + Send>) {
    let (Ok(from_device), Ok(to_device)) = (stream.try_clone(), stream.try_clone()) else {
        return stream.end();
    };
    let request = thread::Builder::new().name("hub-bridge".into()).spawn(move || {
        let (mut from_device, mut writer) = (from_device, writer);
        let mut chunk = vec![0u8; 32 * 1024];
        loop {
            match from_device.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) if writer.write_all(&chunk[..read]).and_then(|()| writer.flush()).is_ok() => {}
                _ => return from_device.end(),
            }
        }
    });
    let mut to_device = to_device;
    let mut chunk = vec![0u8; 32 * 1024];
    let clean = loop {
        match reader.read(&mut chunk) {
            Ok(0) => break true,
            Ok(read) if to_device.write_all(&chunk[..read]).is_ok() => {}
            _ => break false,
        }
    };
    if clean {
        let _ = to_device.shutdown(std::net::Shutdown::Write);
    } else {
        to_device.end();
    }
    if let Ok(request) = request {
        let _ = request.join();
    }
    stream.end();
}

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
    let wanted = inner.services.wanted();
    let now = Instant::now();
    let limits = inner.limits;
    let mut to_close: Vec<Closing> = Vec::new();
    let mut to_open: Vec<(String, Service, u64)> = Vec::new();
    let mut to_push: Vec<(String, Value)> = Vec::new();
    {
        let mut devices = inner.lock();
        // Read with the lock held: `stop` empties the list after it says so, and nothing may fill it again.
        if inner.stopped.load(Ordering::SeqCst) {
            return;
        }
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
            device.services = want.services.iter().filter(|service| **service != Service::Control).count();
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
            let shares = want.shares.clone().unwrap_or_else(nothing_shared);
            let told = device.pushed.as_ref().map_or(want.shares.is_none(), |pushed| *pushed == shares);
            if !told
                && !device.pushing
                && device.up() > 0
                && device.push_retry_at.is_none_or(|at| at <= now)
            {
                device.pushing = true;
                to_push.push((id.clone(), shares));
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
    if inner.stopped.load(Ordering::SeqCst) {
        return;
    }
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
fn serve(inner: &Arc<Inner>, device: &str, service: &Service, mut stream: Duplex) {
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
        Some("providerOff") => "providerOff",
        Some("providerInvalid") => "providerInvalid",
        Some("passThroughOff") => "passThroughOff",
        Some("streamsFull") => "streamsFull",
        _ => "streamFailed",
    }
}

/// A link that did not open. It is tried again later, each time a little later.
fn failed(inner: &Inner, device: &str, service: &Service, attempt: u64, code: &'static str) {
    // Counted per minute, so a link that cannot open says why instead of staying unseen.
    inner.services.record(device, "hubChannelFailed", code, service);
    crate::journal::event_paced("link", &[("is", "hubRefused".into()), ("code", code.into())], &[]);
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
    use crate::platform::LocalStream;
    use crate::providers::{DeviceStreams, StreamTarget};
    use crate::remote::hub_channels::{BridgedStreams, HubChannels, HubShares, HubStreams};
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
    struct SocketEnd(Duplex);

    impl StreamEnd for SocketEnd {
        fn close(&self) {
            self.0.end();
        }
    }

    pub struct Refusal {
        code: &'static str,
        attempts: Vec<Instant>,
    }

    /// Opens links straight into the `HubChannels` of a device in this process, as the helper and
    /// the app socket do, without SSH. It keeps the device's end of each, so a test can drop one.
    pub struct Loopback {
        pub channels: Arc<HubChannels>,
        pub opened: Arc<AtomicUsize>,
        pub refuse: Arc<Mutex<Option<Refusal>>>,
        pub ends: Arc<Mutex<Vec<LocalStream>>>,
    }

    impl LinkOpener for Loopback {
        fn open(&self, device: &str, service: &Service) -> Result<DeviceStream, &'static str> {
            if let Some(refusal) = self.refuse.lock().unwrap().as_mut() {
                refusal.attempts.push(Instant::now());
                return Err(refusal.code);
            }
            self.opened.fetch_add(1, Ordering::SeqCst);
            let (hub, app) = LocalStream::pair().map_err(|_| "streamFailed")?;
            self.ends.lock().unwrap().push(app.try_clone().map_err(|_| "streamFailed")?);
            let (channels, service, device) = (self.channels.clone(), service.clone(), device.to_owned());
            // The app socket answers `ok` and holds the link.
            thread::spawn(move || {
                let mut app = app;
                let _ = app.write_all(b"{\"ok\":\"stream\"}\n");
                channels.hold(&device, service, app);
            });
            Ok(DeviceStream {
                reader: Box::new(Duplex::new(hub.try_clone().map_err(|_| "streamFailed")?)),
                writer: Box::new(hub.try_clone().map_err(|_| "streamFailed")?),
                end: Arc::new(SocketEnd(Duplex::new(hub))),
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
            HashMap::from([(DEVICE.to_owned(), Wanted { services, shares: Some(shares) })])
        }

        fn ready(&self, _device: &str, _service: &Service) -> Result<Serve, &'static str> {
            if let Some(code) = self.refuse.lock().unwrap().take() {
                return Err(code);
            }
            Ok(Box::new(|mut stream: Duplex| {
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
        pub refuse_link: Arc<Mutex<Option<Refusal>>>,
        pub refuse_stream: Arc<Mutex<Option<&'static str>>>,
        pub ends: Arc<Mutex<Vec<LocalStream>>>,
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
        let deadline = Instant::now() + crate::test_support::WAIT_BOUND;
        while !check() {
            assert!(Instant::now() < deadline, "timed out: {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn open(rig: &Rig) -> DeviceStream {
        HubStreams(rig.channels.clone()).open(DEVICE, StreamTarget::PassThrough).unwrap()
    }

    /// A connection in use: what it says first has arrived, so what a test does next cannot come before it.
    fn busy(rig: &Rig) -> DeviceStream {
        let mut open = open(rig);
        let mut answer = *b"{\"ok\":\"stream\"}\necho:";
        let expected = answer;
        open.reader.read_exact(&mut answer).unwrap();
        assert_eq!(answer, expected);
        open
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
        let busy = busy(&rig);
        // The SSH session drops, as when the network goes.
        for end in rig.ends.lock().unwrap().drain(..) {
            mux::end(&end);
        }
        let mut reader = busy.reader;
        let mut rest = Vec::new();
        let _ = reader.read_to_end(&mut rest);
        assert_eq!(rest, b"", "the stream ended with its link");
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
        let busy = busy(&rig);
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
        let busy = busy(&rig);
        rig.hub.cut(DEVICE);
        let mut rest = Vec::new();
        let mut reader = busy.reader;
        let _ = reader.read_to_end(&mut rest);
        assert_eq!(rest, b"", "the stream ended with its link");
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
        // The worker starts in rig(). Make the device refuse before the worker can see a share.
        let rig = rig(vec![]);
        *rig.refuse_link.lock().unwrap() = Some(Refusal { code: "sshUnreachable", attempts: Vec::new() });
        rig.shared.lock().unwrap().push(Service::PassThrough);
        rig.hub.sync();
        until("four refused attempts", || rig.refuse_link.lock().unwrap().as_ref().unwrap().attempts.len() >= 4);
        assert!(!rig.channels.ready(DEVICE, &Service::PassThrough));
        assert!(rig.pushed.lock().unwrap().is_empty(), "a device that never answered is not told");
        let attempts = rig.refuse_link.lock().unwrap().take().unwrap().attempts;
        until("recovered", || rig.channels.ready(DEVICE, &Service::PassThrough));
        let failures = rig.log.lock().unwrap().iter().filter(|entry| **entry == ("hubChannelFailed".into(), "sshUnreachable".into())).count();
        assert_eq!(failures, attempts.len());
        // Check the actual retry intervals even if a loaded Mac took a long time to schedule us.
        let mut delay = fast().backoff;
        for pair in attempts.windows(2) {
            assert!(pair[1].duration_since(pair[0]) >= delay, "retried before {delay:?}");
            delay = (delay * 2).min(fast().backoff_max);
        }
        rig.hub.stop();
    }

    /// The device that serves a bridged service, as the hub reaches it over its own link: it checks
    /// Control on each stream, answers its status line, and then `served:` and an echo. Losing Control
    /// ends its link, as the app socket does.
    struct Serving {
        control: AtomicBool,
        refuse: Mutex<Option<&'static str>>,
        link: Mutex<Option<Arc<mux::Link>>>,
        /// Its own end of that link.
        served: Mutex<Option<Arc<mux::Link>>>,
        opened: AtomicUsize,
    }

    impl Serving {
        fn start() -> Arc<Self> {
            let serving = Arc::new(Self { control: AtomicBool::new(true), refuse: Mutex::default(), link: Mutex::default(), served: Mutex::default(), opened: AtomicUsize::new(0) });
            let (hub, device) = LocalStream::pair().unwrap();
            let weak = Arc::downgrade(&serving);
            let accept: mux::Accept = Arc::new(move |mut stream: Duplex| {
                let Some(serving) = weak.upgrade() else { return };
                if !serving.control.load(Ordering::SeqCst) {
                    let _ = stream.write_all(b"{\"error\":\"notPermitted\"}\n");
                    return;
                }
                if let Some(code) = *serving.refuse.lock().unwrap() {
                    let _ = stream.write_all(format!("{{\"error\":\"{code}\"}}\n").as_bytes());
                    return;
                }
                let _ = stream.write_all(b"{\"ok\":\"stream\"}\nserved:");
                let mut chunk = [0u8; 4096];
                while let Ok(read) = stream.read(&mut chunk) {
                    if read == 0 || stream.write_all(&chunk[..read]).is_err() {
                        break;
                    }
                }
            });
            *serving.served.lock().unwrap() = Some(mux::Link::start(device, Some(accept)).unwrap());
            *serving.link.lock().unwrap() = Some(mux::Link::start(hub, None).unwrap());
            serving
        }

        /// One stream on the link of the hub to this device, as `SshStreams::open_service` gives it. A
        /// device that refuses the link answers its word.
        fn open(&self) -> Result<DeviceStream, &'static str> {
            if !self.control.load(Ordering::SeqCst) {
                return Ok(DeviceStream {
                    reader: Box::new(std::io::Cursor::new(b"{\"error\":\"notPermitted\"}\n".to_vec())),
                    writer: Box::new(std::io::sink()),
                    end: Arc::new(SocketEnd(Duplex::new(LocalStream::pair().unwrap().0))),
                });
            }
            let link = self.link.lock().unwrap().clone().ok_or("streamFailed")?;
            let stream = link.open()?;
            self.opened.fetch_add(1, Ordering::SeqCst);
            Ok(DeviceStream {
                reader: Box::new(stream.try_clone().unwrap()),
                writer: Box::new(Half(stream.try_clone().unwrap())),
                end: Arc::new(SocketEnd(stream)),
            })
        }

        fn streams(&self) -> usize {
            self.link.lock().unwrap().as_ref().map_or(0, |link| link.streams())
        }

        /// Control goes there: the device ends the link of the hub, and every stream in it.
        fn lose_control(&self) {
            self.control.store(false, Ordering::SeqCst);
            if let Some(link) = self.served.lock().unwrap().take() {
                link.close();
            }
        }
    }

    /// The writing half of a stream, which ends its writing when dropped, as `SshStreams` gives it.
    struct Half(Duplex);

    impl Write for Half {
        fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
            self.0.write(buffer)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush()
        }
    }

    impl Drop for Half {
        fn drop(&mut self) {
            let _ = self.0.shutdown(std::net::Shutdown::Write);
        }
    }

    pub const SERVER: &str = "fedcba9876543210fedcba9876543210";

    /// A hub that bridges the provider server `p-kimi` of `SERVER` to `DEVICE`, with the checks of the
    /// app: `bridged_for` for what it shares, `bridge_covers` on each stream, and `bridge` to serve it.
    struct Bridging {
        devices: Vec<Controlled>,
        bridges: Arc<Mutex<HashMap<String, Bridge>>>,
        serving: Arc<Serving>,
        channels: Arc<HubChannels>,
        log: Arc<Mutex<Vec<(String, String)>>>,
    }

    impl HubServices for Bridging {
        fn wanted(&self) -> HashMap<String, Wanted> {
            let bridges = self.bridges.lock().unwrap().clone();
            let mut wanted = HashMap::new();
            for device in &self.devices {
                let (services, bridged) = bridged_for(device, &self.devices, &bridges);
                if !services.is_empty() {
                    let shares = serde_json::json!({ "passThrough": false, "providers": [], "bridged": bridged });
                    wanted.insert(device.id.clone(), Wanted { services, shares: Some(shares) });
                }
            }
            wanted
        }

        fn shares_now(&self, device: &str, service: &Service) -> bool {
            bridge_covers(device, service, &self.devices, &self.bridges.lock().unwrap())
        }

        fn ready(&self, _device: &str, service: &Service) -> Result<Serve, &'static str> {
            let Service::Bridged { .. } = service else { return Err("hubUnavailable") };
            bridge(self.serving.open()?, Duration::from_secs(2))
        }

        fn push(&self, device: &str, shares: &Value) -> Result<(), &'static str> {
            let parsed: HubShares = serde_json::from_value(shares.clone()).map_err(|_| "badRequest")?;
            self.channels.set_shares(device, parsed);
            Ok(())
        }

        fn record(&self, _device: &str, event: &str, outcome: &str, _service: &Service) {
            self.log.lock().unwrap().push((event.to_owned(), outcome.to_owned()));
        }
    }

    fn kimi(on: bool) -> SharedServer {
        SharedServer {
            id: "p-kimi".into(),
            name: "Kimi".into(),
            template: "kimi".into(),
            icon: "kimi".into(),
            on,
            has_key: true,
            anthropic: true,
            responses: false,
            models: Some(crate::providers::sample_server().models),
        }
    }

    fn studio(on: bool) -> Bridge {
        Bridge { name: "Studio".into(), pass_through: false, providers: vec![kimi(on)] }
    }

    struct BridgeRig {
        hub: Hub,
        channels: Arc<HubChannels>,
        bridges: Arc<Mutex<HashMap<String, Bridge>>>,
        serving: Arc<Serving>,
        log: Arc<Mutex<Vec<(String, String)>>>,
    }

    fn bridge_rig() -> BridgeRig {
        bridge_rig_with(fast())
    }

    /// The rig with its own limits: a test that changes what is on between streams looks at the links only when
    /// it says so, with a tick it never reaches.
    fn bridge_rig_with(limits: Limits) -> BridgeRig {
        use crate::remote::controlled::testing::device;
        let channels = Arc::new(HubChannels::with(None, Duration::from_secs(5)));
        let bridges = Arc::new(Mutex::new(HashMap::from([(SERVER.to_owned(), studio(true))])));
        let serving = Serving::start();
        let log: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
        let hub = Hub::start(
            Loopback { channels: channels.clone(), opened: Arc::default(), refuse: Arc::default(), ends: Arc::default() },
            Bridging {
                devices: vec![device(DEVICE, "Laptop"), device(SERVER, "Studio")],
                bridges: bridges.clone(),
                serving: serving.clone(),
                channels: channels.clone(),
                log: log.clone(),
            },
            limits,
        );
        let kimi = Service::bridged(SERVER, Service::Provider("p-kimi".into()));
        until("bridged link up", || channels.ready(DEVICE, &kimi));
        until("told the device", || channels.shares(DEVICE).is_some_and(|shares| shares.covers(&kimi)));
        BridgeRig { hub, channels, bridges, serving, log }
    }

    fn bridged(rig: &BridgeRig) -> Result<DeviceStream, &'static str> {
        BridgedStreams(rig.channels.clone(), SERVER.into()).open(DEVICE, StreamTarget::Provider("p-kimi"))
    }

    fn bridged_echo(rig: &BridgeRig, text: &str) -> String {
        let DeviceStream { mut reader, mut writer, end } = bridged(rig).unwrap();
        // A stream whose end never comes is closed after the shared bound, so the test fails with what came
        // instead of waiting forever.
        let (done, finished) = std::sync::mpsc::channel::<()>();
        let watched = end.clone();
        let watchdog = thread::spawn(move || {
            if finished.recv_timeout(crate::test_support::WAIT_BOUND) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                watched.close();
            }
        });
        writer.write_all(text.as_bytes()).unwrap();
        drop(writer);
        let mut answer = String::new();
        let _ = reader.read_to_string(&mut answer);
        let _ = done.send(());
        let _ = watchdog.join();
        end.close();
        answer
    }

    #[test]
    fn a_bridged_stream_is_spliced_to_the_device_that_serves_it() {
        let rig = bridge_rig();
        // The device that uses it hears what the hub bridges, with the name of the device that serves it.
        let shares = rig.channels.shares(DEVICE).unwrap();
        assert_eq!(shares.bridged.len(), 1);
        assert_eq!((shares.bridged[0].device.as_str(), shares.bridged[0].name.as_str()), (SERVER, "Studio"));
        // The hub's own Provider of the same id is not shared: only the bridged one.
        assert_eq!(HubStreams(rig.channels.clone()).open(DEVICE, StreamTarget::Provider("p-kimi")).err(), Some("hubNotShared"));
        let rig_ref = &rig;
        thread::scope(|scope| {
            for index in 0..50 {
                scope.spawn(move || {
                    let text = format!("bridged {index} ").repeat(50);
                    assert_eq!(bridged_echo(rig_ref, &text), format!("{{\"ok\":\"stream\"}}\nserved:{text}"), "{index}");
                });
            }
        });
        assert_eq!(rig.serving.opened.load(Ordering::SeqCst), 50, "one stream there for each one here");
        assert_eq!(rig.log.lock().unwrap().iter().filter(|(event, _)| event == "hubShareServed").count(), 50);
        until("streams ended on both links", || rig.serving.streams() == 0 && rig.hub.counts(DEVICE).streams == 0);
        rig.hub.stop();
    }

    #[test]
    fn each_bridged_stream_is_checked_again_at_the_hub_and_at_the_device_that_serves_it() {
        // The hub's own look at the links would close the link as soon as the service goes off, and race the
        // stream this test sends to see the check on the stream itself. So the links are looked at by hand.
        let rig = bridge_rig_with(Limits { tick: Duration::from_secs(3600), ..fast() });
        assert!(bridged_echo(&rig, "first").ends_with("served:first"));
        // Off there: the hub refuses the next stream before it opens anything there.
        rig.bridges.lock().unwrap().insert(SERVER.into(), studio(false));
        let opened = rig.serving.opened.load(Ordering::SeqCst);
        assert_eq!(bridged_echo(&rig, "no"), "{\"error\":\"hubNotShared\"}\n");
        assert_eq!(rig.serving.opened.load(Ordering::SeqCst), opened);
        assert!(rig.log.lock().unwrap().contains(&("hubShareRefused".into(), "hubNotShared".into())));
        // On here but refused there: its word goes on.
        rig.bridges.lock().unwrap().insert(SERVER.into(), studio(true));
        *rig.serving.refuse.lock().unwrap() = Some("providerOff");
        assert_eq!(bridged_echo(&rig, "no"), "{\"error\":\"providerOff\"}\n");
        *rig.serving.refuse.lock().unwrap() = None;
        assert!(bridged_echo(&rig, "again").ends_with("served:again"));
        // The next look at the links closes the bridged link, and the device hears it is gone.
        rig.bridges.lock().unwrap().remove(SERVER);
        rig.hub.sync_now();
        let kimi = Service::bridged(SERVER, Service::Provider("p-kimi".into()));
        until("cut", || !rig.channels.ready(DEVICE, &kimi));
        until("told", || rig.channels.shares(DEVICE).is_none());
        rig.hub.stop();
    }

    #[test]
    fn losing_control_at_the_device_that_serves_ends_the_bridge() {
        let rig = bridge_rig();
        let DeviceStream { mut reader, mut writer, end } = bridged(&rig).unwrap();
        writer.write_all(b"live").unwrap();
        let mut answer = vec![0u8; "{\"ok\":\"stream\"}\nserved:live".len()];
        reader.read_exact(&mut answer).unwrap();
        assert!(answer.ends_with(b"served:live"));
        rig.serving.lose_control();
        // The stream in use ends with the link there, and the hub's stream with it.
        let mut rest = Vec::new();
        let _ = reader.read_to_end(&mut rest);
        assert!(rest.is_empty(), "{rest:?}");
        end.close();
        until("hub stream ended", || rig.hub.counts(DEVICE).streams == 0);
        // A new stream is refused there, with its word.
        assert_eq!(bridged_echo(&rig, "no"), "{\"error\":\"notPermitted\"}\n");
        assert!(rig.log.lock().unwrap().contains(&("hubShareRefused".into(), "notPermitted".into())));
        rig.hub.stop();
    }

    #[test]
    fn the_hub_bridges_only_between_devices_it_controls_and_never_back() {
        use crate::remote::controlled::{testing::device, Share};
        const OTHER: &str = "00000000000000000000000000000001";
        let (laptop, studio_device) = (device(DEVICE, "Laptop"), device(SERVER, "Studio"));
        let devices = vec![laptop.clone(), studio_device.clone()];
        let mut bridges = HashMap::from([
            (SERVER.to_owned(), Bridge { pass_through: true, ..studio(true) }),
            (DEVICE.to_owned(), Bridge { name: "Laptop".into(), pass_through: true, providers: vec![kimi(true)] }),
            // A peer this Mac does not control: nothing of it goes anywhere.
            (OTHER.to_owned(), Bridge { name: "Other".into(), pass_through: true, providers: vec![kimi(true)] }),
        ]);
        let (services, shares) = bridged_for(&laptop, &devices, &bridges);
        assert_eq!(services, vec![
            Service::bridged(SERVER, Service::PassThrough),
            Service::bridged(SERVER, Service::Provider("p-kimi".into())),
        ]);
        assert_eq!(shares.iter().map(|shared| shared.device.as_str()).collect::<Vec<_>>(), vec![SERVER]);
        // Each device gets the other's, never its own.
        let (services, _) = bridged_for(&studio_device, &devices, &bridges);
        assert!(services.iter().all(|service| matches!(service, Service::Bridged { device, .. } if device == DEVICE)));
        assert!(!bridge_covers(DEVICE, &Service::bridged(DEVICE, Service::PassThrough), &devices, &bridges));
        assert!(!bridge_covers(DEVICE, &Service::bridged(OTHER, Service::PassThrough), &devices, &bridges));
        assert!(!bridge_covers(OTHER, &Service::bridged(SERVER, Service::PassThrough), &devices, &bridges));
        assert!(bridge_covers(DEVICE, &Service::bridged(SERVER, Service::PassThrough), &devices, &bridges));
        // What is kept back from a device stays back, and the rest still goes.
        let kept = Controlled {
            share: Share { no_bridged: vec![Service::bridged(SERVER, Service::PassThrough).argument()], ..Share::default() },
            ..laptop.clone()
        };
        let devices = vec![kept.clone(), studio_device];
        let (services, shares) = bridged_for(&kept, &devices, &bridges);
        assert_eq!(services, vec![Service::bridged(SERVER, Service::Provider("p-kimi".into()))]);
        assert!(!shares[0].pass_through);
        assert!(!bridge_covers(DEVICE, &Service::bridged(SERVER, Service::PassThrough), &devices, &bridges));
        // A server that is off there is not bridged.
        bridges.insert(SERVER.into(), studio(false));
        assert!(bridged_for(&kept, &devices, &bridges).0.is_empty());
        // The device that uses it drops a bridge of its hub's own id, or one sent twice.
        let sent = HubShares {
            bridged: vec![
                BridgedShares { device: DEVICE.into(), name: "x".into(), pass_through: true, providers: Vec::new() },
                BridgedShares { device: SERVER.into(), name: "Studio\u{7}".into(), pass_through: true, providers: vec![kimi(true), kimi(false)] },
                BridgedShares { device: SERVER.into(), name: "Again".into(), pass_through: true, providers: Vec::new() },
                BridgedShares { device: "../x".into(), name: "x".into(), pass_through: true, providers: Vec::new() },
            ],
            ..HubShares::default()
        }
        .sanitized_for(DEVICE);
        assert_eq!(sent.bridged.len(), 1);
        assert_eq!((sent.bridged[0].name.as_str(), sent.bridged[0].providers.len()), ("Studio", 1));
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
