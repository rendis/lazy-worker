//! The devices that this one controls, as pairing saved them, and the way to reach each one.
//!
//! The file is read once at start. Every change is written before the memory copy changes. A
//! file that is unsafe or malformed is refused and never replaced.
//!
//! An address can change, for example when the router hands out another IP. So a device keeps
//! up to three: `host`, its Bonjour name (`name.local`) when one is known, `last_address`, the last
//! address that worked, and `tailnet_address`, the Tailscale address that the device reported, for
//! when the two Macs are not on one network. A connection tries them in that order. When all fail,
//! the device is looked for again among the SSH servers that Bonjour announces: each one gets our
//! normal ssh call, which checks the pinned host key before our key is offered, so only the device
//! itself gets in. Trust never depends on the address.

use super::{
    check_private_file,
    destination::Destination,
    discovery,
    hub_channels::HubChannels,
    identity::DeviceId,
    peers::{clean_name, MAX_PEERS},
    read_small, ssh, write_atomic, Layout,
};
use crate::{devices::Kind, platform::ssh_tools};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    net::{Ipv4Addr, ToSocketAddrs},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};

const VERSION: u32 = 1;
/// How many applications a device can have pinned.
pub const MAX_PINNED: usize = 24;
/// A device is checked again for reachability at most this often.
const CHECK_EVERY: Duration = Duration::from_secs(30);
/// A device is looked for among the Bonjour servers at most this often.
const REFIND_EVERY: Duration = Duration::from_secs(5 * 60);
/// The most Bonjour servers that one search for a device tries.
const MAX_CANDIDATES: usize = 16;

/// A device that this one controls. `user`, `host`, and `port` are its address: `host` is its
/// Bonjour name once one is known. `last_address` is the last address that worked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Controlled {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub user: String,
    pub host: String,
    pub port: u16,
    /// The address of the last connection that worked: an IPv4 address, or the address that
    /// pairing used. Nothing before the first one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_address: Option<String>,
    /// The address of the device on its tailnet (`authorized_keys::TAILNET`), as the device itself
    /// reports it (`getTailnetAddress`). It is never promoted to `host`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tailnet_address: Option<String>,
    pub added: u64,
    /// The bundle identifiers of the applications that the Devices view shows first.
    #[serde(default)]
    pub pinned: Vec<String>,
    /// What this Mac keeps back from the device, as the hub. Only the person here sets it.
    #[serde(default, skip_serializing_if = "Share::is_default", deserialize_with = "stored_share")]
    pub share: Share,
    /// Nobody can dial this device: it keeps a link open to this one (`super::control_link`). Its address is only
    /// what the person sees. Such devices are in a file of their own, because an older version would dial them.
    #[serde(skip)]
    pub held: bool,
}

/// The account in the address of a held device, where nobody logs in.
const HELD_USER: &str = "device";

/// The most bridged services that one device keeps back: a provider server for each place of every
/// other device, and their Pass-throughs.
pub const MAX_BRIDGED: usize = 4 * crate::providers::MAX_SERVERS;

/// Stands in `Share::no_providers` for every provider server, those added later too. A version that does not
/// know it reads it as one more id.
pub const EVERY_PROVIDER: &str = "every-provider";

/// What this Mac, as the hub, keeps back from a device it controls. By default it keeps back
/// nothing: everything that is on here (its Pass-through and each provider server) is shared with every device it controls. Only what is kept back is stored. The device reaches the
/// rest only through channels that this Mac opens to it (`super::hub`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Share {
    /// The Pass-through of this Mac is not shared with the device.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_pass_through: bool,
    /// The provider servers not shared with the device, by id. A server added later is shared.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub no_providers: Vec<String>,
    /// The services of other devices this Mac controls, which it bridges, not shared with the device,
    /// each as its name (`via:<device id>:<service>`). A service bridged later is shared.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub no_bridged: Vec<String>,
}

impl Share {
    /// Shares everything that is on here.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Valid ids only, each once, at most `providers::MAX_SERVERS`.
    pub fn validate(&self) -> Result<(), &'static str> {
        let mut seen = HashSet::new();
        let valid = self.no_providers.len() <= crate::providers::MAX_SERVERS
            && self.no_providers.iter().all(|id| crate::providers::is_slug(id) && seen.insert(id.as_str()));
        let mut bridged = HashSet::new();
        let bridged_valid = self.no_bridged.len() <= MAX_BRIDGED
            && self.no_bridged.iter().all(|name| {
                matches!(super::stream::Service::parse_shared(name), Some(super::stream::Service::Bridged { .. })) && bridged.insert(name.as_str())
            });
        if valid && bridged_valid { Ok(()) } else { Err("badRequest") }
    }

    /// Whether the device may use provider servers through this one at all.
    pub fn lends_providers(&self) -> bool {
        !self.no_providers.iter().any(|kept| kept == EVERY_PROVIDER)
    }

    /// Whether the provider server `id` is shared, when it is on here.
    pub fn covers_provider(&self, id: &str) -> bool {
        self.lends_providers() && !self.no_providers.iter().any(|kept| kept == id)
    }

    /// This share with the internet and the providers on or off as a whole. The providers kept back one by one stay so.
    pub fn lending(&self, pass_through: bool, providers: bool) -> Self {
        let mut share = Self { no_pass_through: !pass_through, ..self.clone() };
        // What stands after the mark is not a choice of the person (`naming`).
        if let Some(mark) = share.no_providers.iter().position(|kept| kept == EVERY_PROVIDER) {
            share.no_providers.truncate(mark);
        }
        if !providers {
            share.no_providers.truncate(crate::providers::MAX_SERVERS - 1);
            share.no_providers.push(EVERY_PROVIDER.to_owned());
        }
        share
    }

    /// This share as it is saved: with every provider kept back, `servers` follow the mark by name, because an older
    /// version does not know the mark and would lend them again.
    pub fn naming(mut self, servers: &[String]) -> Self {
        if !self.lends_providers() {
            for server in servers {
                if self.no_providers.len() < crate::providers::MAX_SERVERS && !self.no_providers.contains(server) {
                    self.no_providers.push(server.clone());
                }
            }
        }
        self
    }

    /// Whether `service` is shared, when it is on here.
    pub fn covers(&self, service: &super::stream::Service) -> bool {
        match service {
            super::stream::Service::PassThrough => !self.no_pass_through,
            super::stream::Service::Provider(id) => self.covers_provider(id),
            // A hub shares no screen and no application.
            super::stream::Service::Screen | super::stream::Service::UseApplication | super::stream::Service::Control => false,
            // The internet and the providers of another device go through this one, so its two switches cover them too.
            super::stream::Service::Bridged { service: inner, .. } => {
                (match &**inner {
                    super::stream::Service::PassThrough => !self.no_pass_through,
                    _ => self.lends_providers(),
                }) && !self.no_bridged.iter().any(|kept| *kept == service.argument())
            }
        }
    }

    /// The services that go to the device now: what is on here, less what is kept back.
    pub fn services(&self, pass_through_on: bool, providers_on: &[String]) -> Vec<super::stream::Service> {
        use super::stream::Service;
        let mut services = Vec::new();
        if pass_through_on && !self.no_pass_through {
            services.push(Service::PassThrough);
        }
        services.extend(providers_on.iter().filter(|id| self.covers_provider(id)).map(|id| Service::Provider(id.clone())));
        services
    }
}

/// Reads the saved share of a device. A share saved before sharing was on by default listed what
/// was shared, not what was kept back. It cannot tell a service that was turned off from one that
/// was never turned on, so it becomes the default: everything that is on here.
fn stored_share<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Share, D::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    #[allow(dead_code)]
    struct Before {
        #[serde(default)]
        pass_through: bool,
        #[serde(default)]
        all_providers: bool,
        #[serde(default)]
        providers: Vec<String>,
        #[serde(default)]
        claude_plan: bool,
    }
    /// A share saved by a test build whose hub also shared a Claude sign-in. That choice is gone, and
    /// the rest is kept.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    #[allow(dead_code)]
    struct WithSignIn {
        #[serde(default)]
        no_pass_through: bool,
        #[serde(default)]
        no_providers: Vec<String>,
        #[serde(default)]
        no_claude_plan: bool,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    #[allow(dead_code)]
    enum Stored {
        Now(Share),
        WithSignIn(WithSignIn),
        Before(Before),
    }
    Ok(match Stored::deserialize(deserializer)? {
        Stored::Now(share) => share,
        Stored::WithSignIn(old) => Share { no_pass_through: old.no_pass_through, no_providers: old.no_providers, ..Share::default() },
        Stored::Before(_) => Share::default(),
    })
}

/// At most `MAX_PINNED` different, valid bundle identifiers.
fn valid_pins(pinned: &[String]) -> Result<(), &'static str> {
    let mut seen = HashSet::new();
    if pinned.len() > MAX_PINNED
        || !pinned
            .iter()
            .all(|id| crate::platform::valid_bundle_id(id) && seen.insert(id.as_str()))
    {
        return Err("badRequest");
    }
    Ok(())
}

/// The tailnet address that a device reported, when it is one: an IPv4 address in
/// `authorized_keys::TAILNET`, written as `Ipv4Addr` writes it. Anything else is nothing.
pub fn tailnet_address(reported: &str) -> Option<String> {
    let address = reported.parse::<Ipv4Addr>().ok()?;
    (super::authorized_keys::in_tailnet(address) && address.to_string() == reported).then(|| reported.to_owned())
}

/// True for an IP literal, which is an address that can change. A name is not one.
pub fn is_ip(host: &str) -> bool {
    host.parse::<Ipv4Addr>().is_ok() || host.contains(':')
}

impl Controlled {
    pub fn new(
        id: &DeviceId,
        name: &str,
        kind: Kind,
        destination: &Destination,
        added: u64,
    ) -> Result<Self, &'static str> {
        let host = destination.host().to_owned();
        let device = Self {
            id: id.as_str().to_owned(),
            name: clean_name(name),
            kind,
            user: destination.user().to_owned(),
            // An IP from pairing is also the last address that worked, so it is kept when the
            // Bonjour name replaces it.
            last_address: is_ip(&host).then(|| host.clone()),
            tailnet_address: None,
            host,
            port: destination.port(),
            added,
            pinned: Vec::new(),
            share: Share::default(),
            held: false,
        };
        device.validate()?;
        Ok(device)
    }

    /// A device that keeps a link open to this one. `host` is the name that it announced.
    pub fn held(id: &DeviceId, name: &str, kind: Kind, host: &str, added: u64) -> Result<Self, &'static str> {
        let device = Self::new(id, name, kind, &Destination::new(HELD_USER, host, None)?, added)?;
        Ok(Self { held: true, last_address: None, ..device })
    }

    /// What a stored device must satisfy, so a file edited by hand cannot reach another place.
    fn validate(&self) -> Result<(), &'static str> {
        DeviceId::parse(&self.id).map_err(|_| "devicesFileInvalid")?;
        if self.name.is_empty() || self.name != clean_name(&self.name) {
            return Err("devicesFileInvalid");
        }
        // Each address must be one that `Destination` would give back unchanged.
        if self.tailnet_address.as_deref().is_some_and(|address| tailnet_address(address).is_none()) {
            return Err("devicesFileInvalid");
        }
        for host in std::iter::once(&self.host).chain(&self.last_address).chain(&self.tailnet_address) {
            let destination = Destination::new(&self.user, host, Some(self.port))
                .map_err(|_| "devicesFileInvalid")?;
            if destination.host() != host || destination.user() != self.user {
                return Err("devicesFileInvalid");
            }
        }
        valid_pins(&self.pinned).map_err(|_| "devicesFileInvalid")?;
        self.share.validate().map_err(|_| "devicesFileInvalid")
    }

    /// The first address: the Bonjour name when one is known. A held device has none to dial.
    pub fn destination(&self) -> Result<Destination, &'static str> {
        if self.held {
            return Err("sshUnreachable");
        }
        Destination::new(&self.user, &self.host, Some(self.port))
    }

    /// The addresses in the order they are tried: `host`, then `last_address`, then
    /// `tailnet_address`, each once.
    pub fn destinations(&self) -> Result<Vec<Destination>, &'static str> {
        if self.held {
            return Err("sshUnreachable");
        }
        let mut list = vec![self.destination()?];
        for address in self.last_address.iter().chain(&self.tailnet_address) {
            if list.iter().all(|known| known.host() != address) {
                list.push(Destination::new(&self.user, address, Some(self.port))?);
            }
        }
        Ok(list)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    version: u32,
    #[serde(default)]
    devices: Vec<Controlled>,
}

impl Data {
    /// Reads one file of devices. A missing file is an empty list.
    fn read(path: &std::path::Path) -> Result<Self, &'static str> {
        match read_small(path)? {
            None => Ok(Self { version: VERSION, ..Self::default() }),
            Some(text) => {
                check_private_file(path)?;
                Self::parse(&text)
            }
        }
    }

    /// The devices of one of the two files.
    fn part(&self, held: bool) -> Self {
        Self { version: self.version, devices: self.devices.iter().filter(|device| device.held == held).cloned().collect() }
    }

    fn parse(text: &str) -> Result<Self, &'static str> {
        let data: Self = serde_json::from_str(text).map_err(|_| "devicesFileInvalid")?;
        if data.version != VERSION || data.devices.len() > MAX_PEERS {
            return Err("devicesFileInvalid");
        }
        let mut seen = HashSet::new();
        for device in &data.devices {
            device.validate()?;
            if !seen.insert(device.id.as_str()) {
                return Err("devicesFileInvalid");
            }
        }
        Ok(data)
    }

    /// A device saved before `last_address` with an IP as its `host` keeps that IP as its last
    /// address, so the IP is not lost when its Bonjour name replaces it. True when one changed.
    fn migrate(&mut self) -> bool {
        let mut changed = false;
        for device in &mut self.devices {
            if device.last_address.is_none() && is_ip(&device.host) {
                device.last_address = Some(device.host.clone());
                changed = true;
            }
        }
        changed
    }
}

/// How the store reaches devices. The app uses ssh. Tests use a fake.
pub trait Probe: Send + Sync + 'static {
    /// Tries one address. `Ok` when the pinned host key matched and our key got in.
    fn try_address(&self, destination: &Destination, peer: &DeviceId) -> Result<(), &'static str>;
    /// The SSH servers that Bonjour announces now, as host and port, without this device.
    fn browse(&self) -> Vec<(String, u16)>;
    /// The first IPv4 address of a name, as ssh would connect to it.
    fn resolve(&self, host: &str, port: u16) -> Option<String>;
    /// Whether a name takes long to resolve, so the last address goes before it.
    fn names_are_slow(&self) -> bool;
    /// Whether the held device `id` has its link open here now.
    fn holds(&self, _id: &str) -> bool {
        false
    }
}

/// The probe of the app: our ssh config and the system resolver.
pub struct SshProbe {
    layout: Layout,
    configured: AtomicBool,
    channels: Arc<HubChannels>,
}

impl SshProbe {
    pub fn new(layout: Layout, channels: Arc<HubChannels>) -> Self {
        Self {
            layout,
            configured: AtomicBool::new(false),
            channels,
        }
    }
}

impl Probe for SshProbe {
    fn try_address(&self, destination: &Destination, peer: &DeviceId) -> Result<(), &'static str> {
        if !self.configured.load(Ordering::Acquire) {
            ssh::write_config(&self.layout)?;
            self.configured.store(true, Ordering::Release);
        }
        ssh::try_address(&self.layout, destination, peer)
    }

    fn browse(&self) -> Vec<(String, u16)> {
        discovery::ssh_servers().unwrap_or_default()
    }

    fn resolve(&self, host: &str, port: u16) -> Option<String> {
        discovery::address_of(host).or_else(|| {
            (host, port)
                .to_socket_addrs()
                .ok()?
                .find(|address| address.is_ipv4())
                .map(|address| address.ip().to_string())
        })
    }

    fn names_are_slow(&self) -> bool {
        ssh_tools::NAMES_ARE_SLOW
    }

    fn holds(&self, id: &str) -> bool {
        self.channels.ready(id, &super::stream::Service::Control)
    }
}

/// True for an error that comes after the host key matched: this is the device, and another
/// address would not change the answer.
fn verified(code: &str) -> bool {
    code == "sshDenied"
}

#[derive(Clone)]
pub struct Store {
    path: PathBuf,
    data: Arc<Mutex<Data>>,
    reach: Arc<Mutex<HashMap<String, Reach>>>,
    /// When each device was last looked for among the Bonjour servers.
    searched: Arc<Mutex<HashMap<String, Instant>>>,
    /// One lock per device, so two routes of one device never race on its master connection.
    routes: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
    /// The Lazy Worker version each device last reported, kept in a file of its own next to the list:
    /// a release that reads `devices.json` rejects a field it does not know, so the version never goes in it.
    seen: Arc<Mutex<HashMap<String, String>>>,
    probe: Arc<dyn Probe>,
}

/// A file beside a list of devices, with the name of the list and `what`.
fn beside(list: &std::path::Path, what: &str) -> PathBuf {
    let name = list.file_stem().unwrap_or_default().to_string_lossy();
    list.with_file_name(format!("{name}-{what}.json"))
}

/// The file of the devices that dial this one, beside the list of the others.
fn held_file(devices: &std::path::Path) -> PathBuf {
    beside(devices, "held")
}

/// The file of last seen versions, beside the list of devices.
fn seen_file(devices: &std::path::Path) -> PathBuf {
    beside(devices, "seen")
}

/// True for a version as a release writes it (`1.0.0-beta.47`): short, and plain characters only.
pub fn is_version(text: &str) -> bool {
    !text.is_empty() && text.len() <= 64 && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'))
}

/// What the last check of a device found, and whether another check is running.
#[derive(Clone, Copy)]
struct Reach {
    checked: Instant,
    online: Option<bool>,
    /// Why a device that is there does not let this Mac in: `sshDenied` (it removed our key) or
    /// `sshRefused` (its remote access is off). Nothing otherwise.
    refusal: Option<&'static str>,
    running: bool,
}

/// True when a device has no answer yet, or its answer is older than `CHECK_EVERY`.
fn due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|checked| now.saturating_duration_since(checked) >= CHECK_EVERY)
}

/// True when a device was not looked for within `REFIND_EVERY`.
fn may_search(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|searched| now.saturating_duration_since(searched) >= REFIND_EVERY)
}

impl Store {
    /// Reads the file. A missing file is an empty list.
    pub fn open(path: PathBuf, probe: Arc<dyn Probe>) -> Result<Self, &'static str> {
        let mut data = Data::read(&path)?;
        if data.migrate() {
            let bytes = serde_json::to_vec_pretty(&data).map_err(crate::journal::because("remoteIo"))?;
            write_atomic(&path, &bytes)?;
        }
        for device in Data::read(&held_file(&path))?.devices {
            if !data.devices.iter().any(|known| known.id == device.id) {
                data.devices.push(Controlled { held: true, ..device });
            }
        }
        Ok(Self {
            data: Arc::new(Mutex::new(data)),
            reach: Arc::default(),
            searched: Arc::default(),
            routes: Arc::default(),
            // A cache: a file that is missing or unreadable only means no version is known yet.
            seen: Arc::new(Mutex::new(
                read_small(&seen_file(&path)).ok().flatten()
                    .and_then(|text| serde_json::from_str::<HashMap<String, String>>(&text).ok())
                    .map(|map| map.into_iter().filter(|(_, version)| is_version(version)).collect())
                    .unwrap_or_default(),
            )),
            path,
            probe,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn change<T>(
        &self,
        edit: impl FnOnce(&mut Data) -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        let mut data = self.lock();
        let mut next = data.clone();
        let result = edit(&mut next)?;
        for (held, path) in [(true, held_file(&self.path)), (false, self.path.clone())] {
            let part = next.part(held);
            // The list that did not change stays as it is, but a change of nothing still writes the form of today.
            if part != data.part(held) || (!held && next == *data) {
                let bytes = serde_json::to_vec_pretty(&part).map_err(crate::journal::because("remoteIo"))?;
                write_atomic(&path, &bytes)?;
            }
        }
        *data = next;
        Ok(result)
    }

    pub fn get(&self, id: &str) -> Option<Controlled> {
        self.lock().devices.iter().find(|device| device.id == id).cloned()
    }

    pub fn list(&self) -> Vec<Controlled> {
        self.lock().devices.clone()
    }

    /// Adds a device, or replaces the one with the same id.
    pub fn insert(&self, device: Controlled) -> Result<(), &'static str> {
        device.validate()?;
        self.change(|data| {
            if let Some(known) = data.devices.iter_mut().find(|known| known.id == device.id) {
                // Pairing again keeps what the user pinned and kept back.
                let pinned = std::mem::take(&mut known.pinned);
                let share = std::mem::take(&mut known.share);
                *known = device;
                known.pinned = pinned;
                known.share = share;
            } else if data.devices.len() >= MAX_PEERS {
                return Err("devicesFull");
            } else {
                data.devices.push(device);
            }
            Ok(())
        })
    }

    /// Saves the applications to show first for a device.
    pub fn set_pinned(&self, id: &str, pinned: &[String]) -> Result<(), &'static str> {
        valid_pins(pinned)?;
        self.change(|data| {
            let device = data
                .devices
                .iter_mut()
                .find(|device| device.id == id)
                .ok_or("notPaired")?;
            device.pinned = pinned.to_vec();
            Ok(())
        })
    }

    /// Saves what this Mac keeps back from a device.
    pub fn set_share(&self, id: &str, share: &Share) -> Result<(), &'static str> {
        share.validate()?;
        self.change(|data| {
            let device = data.devices.iter_mut().find(|device| device.id == id).ok_or("notPaired")?;
            device.share = share.clone();
            Ok(())
        })
    }

    /// Saves what the device reported as its tailnet address. Nothing is the device saying that it
    /// is on no tailnet now. A value that is not a tailnet address is refused. Nothing is written
    /// when nothing changed.
    pub fn set_tailnet(&self, id: &str, reported: Option<&str>) -> Result<(), &'static str> {
        let address = match reported {
            Some(text) => Some(tailnet_address(text).ok_or("badRequest")?),
            None => None,
        };
        if self.get(id).ok_or("notPaired")?.tailnet_address == address {
            return Ok(());
        }
        self.change(|data| {
            let device = data.devices.iter_mut().find(|device| device.id == id).ok_or("notPaired")?;
            let mut next = device.clone();
            next.tailnet_address = address;
            next.validate()?;
            *device = next;
            Ok(())
        })
    }

    /// The version of Lazy Worker that the device last reported, if it ever did.
    pub fn seen_version(&self, id: &str) -> Option<String> {
        self.seen.lock().unwrap_or_else(|error| error.into_inner()).get(id).cloned()
    }

    /// Keeps the version that a paired device reported. Nothing is written when it did not change.
    pub fn note_version(&self, id: &str, version: &str) -> Result<(), &'static str> {
        if !is_version(version) {
            return Err("badRequest");
        }
        self.get(id).ok_or("notPaired")?;
        let mut seen = self.seen.lock().unwrap_or_else(|error| error.into_inner());
        if seen.get(id).is_some_and(|known| known == version) {
            return Ok(());
        }
        let mut next = seen.clone();
        next.insert(id.to_owned(), version.to_owned());
        let bytes = serde_json::to_vec_pretty(&next).map_err(crate::journal::because("remoteIo"))?;
        write_atomic(&seen_file(&self.path), &bytes)?;
        *seen = next;
        Ok(())
    }

    /// True when the last check of the device found that it answers. It starts no check.
    pub fn known_online(&self, id: &str) -> bool {
        if self.get(id).is_some_and(|device| device.held) {
            return self.probe.holds(id);
        }
        self.reach
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(id)
            .is_some_and(|reach| reach.online == Some(true))
    }

    pub fn remove(&self, id: &str) -> Result<Option<Controlled>, &'static str> {
        let removed = self.change(|data| {
            let index = data.devices.iter().position(|device| device.id == id);
            Ok(index.map(|index| data.devices.remove(index)))
        })?;
        self.reach
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(id);
        let mut seen = self.seen.lock().unwrap_or_else(|error| error.into_inner());
        if seen.remove(id).is_some() {
            let bytes = serde_json::to_vec_pretty(&*seen).map_err(crate::journal::because("remoteIo"))?;
            write_atomic(&seen_file(&self.path), &bytes)?;
        }
        Ok(removed)
    }

    fn route_lock(&self, id: &str) -> Arc<Mutex<()>> {
        self.routes
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entry(id.to_owned())
            .or_default()
            .clone()
    }

    /// The address that a new link of the device goes to (see `route`). A link runs on an SSH
    /// connection of its own, never on the master, so a live master says nothing about which
    /// address a new connection reaches: a master opened at the last address stays up while the
    /// Bonjour name stops resolving.
    pub fn address(&self, device: &Controlled) -> Result<Destination, &'static str> {
        let lock = self.route_lock(&device.id);
        let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
        self.route(device)
    }

    /// Finds an address that reaches the device, in order: its Bonjour name, the last address
    /// that worked, then the SSH servers that Bonjour announces. Where names are slow, the last
    /// address goes first: the pinned host key says who answers, whichever address it was. Saves
    /// what worked. The caller holds the route lock of the device.
    fn route(&self, device: &Controlled) -> Result<Destination, &'static str> {
        let peer = DeviceId::parse(&device.id)?;
        let mut failed = "sshUnreachable";
        let mut tried = Vec::new();
        let mut destinations = device.destinations()?;
        if self.probe.names_are_slow() {
            destinations.sort_by_key(|destination| device.last_address.as_deref() != Some(destination.host()));
        }
        for destination in destinations {
            match self.probe.try_address(&destination, &peer) {
                Ok(()) => {
                    self.worked(device, &destination, false);
                    return Ok(destination);
                }
                Err(code) if verified(code) => return Err(code),
                Err(code) => {
                    // An address where the device answers with its port closed says more than one that does not answer.
                    if failed != "sshRefused" {
                        failed = code;
                    }
                    tried.push((destination.host().to_owned(), destination.port()));
                }
            }
        }
        self.search(device, &peer, &tried).ok_or(failed)
    }

    /// Looks for the device among the SSH servers that Bonjour announces, at most once in
    /// `REFIND_EVERY`. Only Bonjour names are tried, and each one with our normal ssh call, so
    /// a server with another host key fails before our key is offered. The first one that gets
    /// in is the device, and it becomes its `host`.
    fn search(
        &self,
        device: &Controlled,
        peer: &DeviceId,
        tried: &[(String, u16)],
    ) -> Option<Destination> {
        {
            let mut searched = self
                .searched
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let now = Instant::now();
            if !may_search(searched.get(&device.id).copied(), now) {
                return None;
            }
            searched.insert(device.id.clone(), now);
        }
        let candidates = self
            .probe
            .browse()
            .into_iter()
            .filter(|(host, port)| ssh::is_local_name(host) && !tried.contains(&(host.clone(), *port)))
            .take(MAX_CANDIDATES);
        for (host, port) in candidates {
            let Ok(destination) = Destination::new(&device.user, &host, Some(port)) else {
                continue;
            };
            if self.probe.try_address(&destination, peer).is_ok() {
                self.worked(device, &destination, true);
                return Some(destination);
            }
        }
        None
    }

    /// Saves the address that just worked. A name that a search found becomes the `host`. The
    /// IPv4 address of a name, or an IP that worked, becomes the `last_address`. A tailnet address
    /// that worked stays only the tailnet address, so the address on the local network is kept.
    /// Nothing is written when nothing changed, or when the device went or was paired again
    /// meanwhile.
    fn worked(&self, device: &Controlled, destination: &Destination, found: bool) {
        let host = destination.host();
        if !found && device.tailnet_address.as_deref() == Some(host) {
            return;
        }
        let address = if is_ip(host) {
            Some(host.to_owned())
        } else {
            self.probe.resolve(host, destination.port())
        };
        let Some(current) = self.get(&device.id) else {
            return;
        };
        if current.user != device.user || current.host != device.host || current.port != device.port {
            return;
        }
        let mut next = current.clone();
        if found {
            next.host = host.to_owned();
            next.port = destination.port();
        }
        if address.is_some() {
            next.last_address = address;
        }
        if next == current || next.validate().is_err() {
            return;
        }
        let _ = self.change(|data| {
            if let Some(known) = data.devices.iter_mut().find(|known| known.id == next.id) {
                *known = next;
            }
            Ok(())
        });
    }

    /// Whether the device answers over SSH, through a live master or a try of its addresses.
    /// A device whose `host` is still an IP is looked for by its Bonjour name as well.
    /// Whether the device answers, and why one that is there does not let this Mac in.
    fn answer(&self, device: &Controlled) -> (bool, Option<&'static str>) {
        let lock = self.route_lock(&device.id);
        let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
        // Every check logs in again. A master that logged in earlier stays up after the device removes our key,
        // so it would say nothing about whether the device still lets this Mac in.
        let (online, refusal) = match self.route(device) {
            Ok(_) => (true, None),
            // The host key matched, so the device is there even if it refuses our key.
            Err(code) if verified(code) => (true, Some(code)),
            // The host answers on the network but nothing listens: its remote access is off.
            Err("sshRefused") => (false, Some("sshRefused")),
            Err(_) => (false, None),
        };
        if online {
            if let (Some(current), Ok(peer)) = (self.get(&device.id), DeviceId::parse(&device.id)) {
                if is_ip(&current.host) {
                    self.search(&current, &peer, &[]);
                }
            }
        }
        (online, refusal)
    }

    /// Why the device does not let this Mac in, as the last check found: `sshDenied`, `sshRefused`, or nothing.
    pub fn refusal(&self, id: &str) -> Option<&'static str> {
        self.reach.lock().unwrap_or_else(|error| error.into_inner()).get(id).and_then(|reach| reach.refusal)
    }

    /// The last known answer of each device: `Some(true)` or `Some(false)`, or nothing before
    /// the first check ends. It never waits. A device whose answer is old is checked again in
    /// the background, so the next call has a fresh one.
    pub fn online(&self, devices: &[Controlled]) -> Vec<Option<bool>> {
        let now = Instant::now();
        let mut table = self.reach.lock().unwrap_or_else(|error| error.into_inner());
        devices
            .iter()
            .map(|device| {
                // The link itself says it, with nothing to check.
                if device.held {
                    return Some(self.probe.holds(&device.id));
                }
                let known = table.get(&device.id).copied();
                if known.is_none_or(|reach| !reach.running && due(Some(reach.checked), now)) {
                    table.insert(
                        device.id.clone(),
                        Reach {
                            checked: now,
                            online: known.and_then(|reach| reach.online),
                            refusal: known.and_then(|reach| reach.refusal),
                            running: true,
                        },
                    );
                    self.check(&mut table, device);
                }
                table.get(&device.id).and_then(|reach| reach.online)
            })
            .collect()
    }

    /// Checks the device now and keeps the answer, so the next list shows it. It can wait for
    /// several tries of ssh, so call it off the main thread.
    pub fn check_now(&self, device: &Controlled) -> bool {
        if device.held {
            return self.probe.holds(&device.id);
        }
        let (online, refusal) = self.answer(device);
        // A device that was removed meanwhile stays out of the table.
        if self.get(&device.id).is_some() {
            self.reach
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .insert(
                    device.id.clone(),
                    Reach {
                        checked: Instant::now(),
                        online: Some(online),
                        refusal,
                        running: false,
                    },
                );
        }
        online
    }

    /// Starts a check in the background. `table` is the locked table of the caller.
    fn check(&self, table: &mut HashMap<String, Reach>, device: &Controlled) {
        let (store, device_copy) = (self.clone(), device.clone());
        let spawned = thread::Builder::new()
            .name("remote-reach".into())
            .spawn(move || {
                let (online, refusal) = store.answer(&device_copy);
                let mut table = store.reach.lock().unwrap_or_else(|error| error.into_inner());
                // A device that was removed meanwhile stays out of the table.
                if let Some(reach) = table.get_mut(&device_copy.id) {
                    *reach = Reach {
                        checked: Instant::now(),
                        online: Some(online),
                        refusal,
                        running: false,
                    };
                }
            });
        if spawned.is_err() {
            if let Some(reach) = table.get_mut(&device.id) {
                reach.running = false;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub fn device(id: &str, name: &str) -> Controlled {
        Controlled::new(
            &DeviceId::parse(id).unwrap(),
            name,
            Kind::Desktop,
            &Destination::new("me", "studio.local", Some(22)).unwrap(),
            1_700_000_000,
        )
        .unwrap()
    }

    /// A network of hosts for the store. `reach` maps a host to the answer of a try there.
    #[derive(Default)]
    pub struct Fake {
        pub reach: Mutex<HashMap<String, Result<(), &'static str>>>,
        pub bonjour: Mutex<Vec<(String, u16)>>,
        pub addresses: Mutex<HashMap<String, String>>,
        pub tried: Mutex<Vec<String>>,
        pub browsed: std::sync::atomic::AtomicUsize,
        pub slow_names: AtomicBool,
    }

    impl Fake {
        pub fn answers(&self, host: &str, answer: Result<(), &'static str>) {
            self.reach.lock().unwrap().insert(host.to_owned(), answer);
        }

        pub fn take_tried(&self) -> Vec<String> {
            std::mem::take(&mut *self.tried.lock().unwrap())
        }
    }

    impl Probe for Fake {
        fn try_address(&self, destination: &Destination, _: &DeviceId) -> Result<(), &'static str> {
            self.tried.lock().unwrap().push(destination.host().to_owned());
            self.reach
                .lock()
                .unwrap()
                .get(destination.host())
                .copied()
                .unwrap_or(Err("sshUnreachable"))
        }

        fn browse(&self) -> Vec<(String, u16)> {
            self.browsed.fetch_add(1, Ordering::AcqRel);
            self.bonjour.lock().unwrap().clone()
        }

        fn resolve(&self, host: &str, _: u16) -> Option<String> {
            self.addresses.lock().unwrap().get(host).cloned()
        }

        fn names_are_slow(&self) -> bool {
            self.slow_names.load(Ordering::Acquire)
        }
    }

    /// A probe for which no device ever answers.
    pub fn offline() -> Arc<dyn Probe> {
        Arc::new(Fake::default())
    }
}

#[cfg(test)]
mod tests {
    use super::{testing::{device, offline, Fake}, *};
    use crate::remote::{
        peers::testing::{ID_A, ID_B},
        testing::scratch,
    };
    use std::fs;

    fn file(label: &str) -> (PathBuf, PathBuf) {
        let base = scratch(label);
        (base.clone(), base.join("devices.json"))
    }

    #[test]
    fn devices_are_stored_privately_and_come_back_after_a_restart() {
        let (base, path) = file("ctl-store");
        let store = Store::open(path.clone(), offline()).unwrap();
        assert!(store.list().is_empty());
        store.insert(device(ID_A, "Studio")).unwrap();
        store.insert(device(ID_B, "Office")).unwrap();
        store.insert(device(ID_A, "Studio 2")).unwrap();
        assert_eq!(crate::platform::file_mode(&path).unwrap(), 0o600);
        let again = Store::open(path, offline()).unwrap();
        assert_eq!(again.list().len(), 2);
        assert_eq!(again.get(ID_A).unwrap().name, "Studio 2");
        assert_eq!(again.remove(ID_A).unwrap().unwrap().id, ID_A);
        assert_eq!(again.remove(ID_A).unwrap(), None);
        assert_eq!(again.list().len(), 1);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_device_that_dials_has_a_file_of_its_own_so_an_older_version_still_reads_the_other() {
        let (base, path) = file("ctl-held");
        let store = Store::open(path.clone(), offline()).unwrap();
        store.insert(device(ID_A, "Studio")).unwrap();
        let known = fs::read(&path).unwrap();
        let id = DeviceId::parse(ID_B).unwrap();
        store.insert(Controlled::held(&id, "Windows", Kind::Desktop, "pc.local", 1).unwrap()).unwrap();
        assert_eq!(fs::read(&path).unwrap(), known, "the list that older versions read did not change");
        assert_eq!(crate::platform::file_mode(&held_file(&path)).unwrap(), 0o600);
        let again = Store::open(path.clone(), offline()).unwrap();
        assert!(again.get(ID_B).unwrap().held && !again.get(ID_A).unwrap().held);
        again.remove(ID_B).unwrap();
        assert_eq!(Store::open(path, offline()).unwrap().list().len(), 1);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_malformed_file_is_refused_and_left_alone() {
        let valid = |extra: &str| {
            format!(
                "{{\"version\":1,\"devices\":[{{\"id\":\"{ID_A}\",\"name\":\"Studio\",\"kind\":\"desktop\",\"user\":\"me\",\"host\":\"studio.local\",\"port\":22,\"added\":1{extra}}}]}}"
            )
        };
        for (label, text) in [
            ("garbage", "garbage".to_owned()),
            ("version", valid("").replace("\"version\":1", "\"version\":2")),
            ("unknown", valid(",\"extra\":1")),
            ("id", valid("").replace(ID_A, "short")),
            ("name", valid("").replace("Studio", " ")),
            ("host", valid("").replace("studio.local", "-oProxyCommand=x")),
            ("host case", valid("").replace("studio.local", "Studio.Local")),
            ("user", valid("").replace("\"me\"", "\"-me\"")),
            ("port", valid("").replace("\"port\":22", "\"port\":0")),
            ("kind", valid("").replace("desktop", "tablet")),
            (
                "duplicate",
                valid("").replace("}]}", &format!("}},{{\"id\":\"{ID_A}\",\"name\":\"x\",\"kind\":\"desktop\",\"user\":\"me\",\"host\":\"h.local\",\"port\":22,\"added\":1}}]}}")),
            ),
        ] {
            let (base, path) = file(&format!("ctl-bad-{}", label.replace(' ', "-")));
            fs::write(&path, &text).unwrap();
            crate::platform::make_private(&path).unwrap();
            assert!(Store::open(path.clone(), offline()).is_err(), "{label}");
            assert_eq!(fs::read_to_string(&path).unwrap(), text, "{label}");
            fs::remove_dir_all(base).unwrap();
        }
        let (base, path) = file("ctl-open-mode");
        fs::write(&path, valid("")).unwrap();
        crate::platform::open_to_everyone(&path).unwrap();
        assert_eq!(Store::open(path, offline()).err(), Some("remoteFileUnsafe"));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_share_saved_before_the_default_becomes_everything_that_is_on() {
        let valid = |share: &str| {
            format!(
                "{{\"version\":1,\"devices\":[{{\"id\":\"{ID_A}\",\"name\":\"Studio\",\"kind\":\"desktop\",\"user\":\"me\",\"host\":\"studio.local\",\"port\":22,\"added\":1,\"share\":{share}}}]}}"
            )
        };
        // The old list said what was shared. It cannot tell what was turned off, so nothing is kept back.
        for (label, old) in [
            ("none", "{}"),
            ("pass", "{\"passThrough\":true}"),
            ("all", "{\"allProviders\":true,\"claudePlan\":true}"),
            ("chosen", "{\"passThrough\":false,\"providers\":[\"p-kimi\"]}"),
        ] {
            let (base, path) = file(&format!("ctl-old-share-{label}"));
            fs::write(&path, valid(old)).unwrap();
            crate::platform::make_private(&path).unwrap();
            let store = Store::open(path.clone(), offline()).unwrap();
            assert!(store.get(ID_A).unwrap().share.is_default(), "{label}");
            // The next write stores the new form, which has nothing to say for the default.
            store.set_pinned(ID_A, &[]).unwrap();
            assert!(!fs::read_to_string(&path).unwrap().contains("\"share\""), "{label}");
            fs::remove_dir_all(base).unwrap();
        }
        // What is kept back now is kept, and comes back after a restart.
        let (base, path) = file("ctl-new-share");
        fs::write(&path, valid("{\"noPassThrough\":true,\"noProviders\":[\"p-kimi\"]}")).unwrap();
        crate::platform::make_private(&path).unwrap();
        let share = Store::open(path, offline()).unwrap().get(ID_A).unwrap().share;
        assert_eq!(share, Share { no_pass_through: true, no_providers: vec!["p-kimi".into()], ..Default::default() });
        fs::remove_dir_all(base).unwrap();
        // A share that also kept back the Claude sign-in of a test build keeps the rest.
        let (base, path) = file("ctl-sign-in-share");
        fs::write(&path, valid("{\"noPassThrough\":true,\"noClaudePlan\":true}")).unwrap();
        crate::platform::make_private(&path).unwrap();
        let share = Store::open(path, offline()).unwrap().get(ID_A).unwrap().share;
        assert_eq!(share, Share { no_pass_through: true, ..Default::default() });
        fs::remove_dir_all(base).unwrap();
        // A share that is neither form is refused, and so is a bad id.
        for (label, bad) in [("mixed", "{\"noPassThrough\":true,\"passThrough\":true}"), ("id", "{\"noProviders\":[\"../key\"]}")] {
            let (base, path) = file(&format!("ctl-bad-share-{label}"));
            fs::write(&path, valid(bad)).unwrap();
            crate::platform::make_private(&path).unwrap();
            assert!(Store::open(path, offline()).is_err(), "{label}");
            fs::remove_dir_all(base).unwrap();
        }
    }

    #[test]
    fn a_device_gets_what_is_on_here_less_what_is_kept_back() {
        use crate::remote::stream::Service;
        let on = vec!["p-kimi".to_owned(), "p-glm".to_owned()];
        // By default everything that is on goes.
        let all = Share::default();
        assert_eq!(all.services(true, &on), vec![
            Service::PassThrough, Service::Provider("p-kimi".into()), Service::Provider("p-glm".into()),
        ]);
        // What is off here goes to nobody.
        assert!(all.services(false, &[]).is_empty());
        // Each choice kept back stays here, and a server added later still goes.
        let kept = Share { no_pass_through: true, no_providers: vec!["p-kimi".into()], ..Default::default() };
        assert_eq!(kept.services(true, &on), vec![Service::Provider("p-glm".into())]);
        assert!(!kept.covers(&Service::PassThrough));
        assert!(!kept.covers(&Service::Provider("p-kimi".into())) && kept.covers(&Service::Provider("p-new".into())));
        assert!(Share { no_providers: vec!["p-kimi".into(), "p-kimi".into()], ..Default::default() }.validate().is_err());
        // Every provider off is saved with their names too, for an older version, and those names are no choice of the person.
        let off = Share { no_providers: vec!["p-kimi".into()], ..Default::default() }.lending(true, false).naming(&["p-glm".to_owned(), "p-kimi".to_owned()]);
        assert_eq!(off.no_providers, ["p-kimi", EVERY_PROVIDER, "p-glm"]);
        assert!(off.validate().is_ok() && off.lending(true, false).naming(&["p-glm".to_owned()]) == off);
        assert_eq!(off.lending(true, true).no_providers, ["p-kimi"]);
        // A bridged service is kept back by its name, and only that one.
        let other = "fedcba9876543210fedcba9876543210";
        let kimi = Service::bridged(other, Service::Provider("p-kimi".into()));
        let kept = Share { no_bridged: vec![kimi.argument()], ..Default::default() };
        assert!(kept.validate().is_ok());
        assert!(!kept.covers(&kimi) && kept.covers(&Service::Provider("p-kimi".into())));
        assert!(kept.covers(&Service::bridged(other, Service::PassThrough)));
        for bad in [vec!["passthrough".to_owned()], vec![format!("via:{other}:screen")], vec![kimi.argument(), kimi.argument()]] {
            assert!(Share { no_bridged: bad.clone(), ..Default::default() }.validate().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_device_is_checked_again_only_when_its_answer_is_old() {
        let now = Instant::now();
        assert!(due(None, now));
        assert!(!due(Some(now), now));
        assert!(!due(Some(now), now + Duration::from_secs(29)));
        assert!(due(Some(now), now + Duration::from_secs(30)));
    }

    fn with_fake(label: &str) -> (PathBuf, PathBuf, Arc<Fake>, Store) {
        let (base, path) = file(label);
        let fake = Arc::new(Fake::default());
        let store = Store::open(path.clone(), fake.clone()).unwrap();
        (base, path, fake, store)
    }

    #[test]
    fn the_online_answer_never_waits_and_a_working_try_makes_it_true() {
        let (base, _, fake, store) = with_fake("ctl-online");
        let here = device(ID_A, "Here");
        store.insert(here.clone()).unwrap();
        fake.answers("studio.local", Ok(()));
        let start = Instant::now();
        assert_eq!(store.online(std::slice::from_ref(&here)), [None]);
        assert!(start.elapsed() < Duration::from_millis(500));
        let mut answer = None;
        for _ in 0..200 {
            thread::sleep(Duration::from_millis(25));
            answer = store.online(std::slice::from_ref(&here))[0];
            if answer.is_some() {
                break;
            }
        }
        assert_eq!(answer, Some(true));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_check_now_waits_for_the_answer_and_keeps_it() {
        let (base, _, fake, store) = with_fake("ctl-check-now");
        let here = device(ID_A, "Here");
        store.insert(here.clone()).unwrap();
        fake.answers("studio.local", Ok(()));
        assert!(store.check_now(&here));
        assert_eq!(store.online(std::slice::from_ref(&here)), [Some(true)]);
        fake.answers("studio.local", Err("sshUnreachable"));
        assert!(!store.check_now(&here));
        assert_eq!(store.online(std::slice::from_ref(&here)), [Some(false)]);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_check_says_why_a_device_that_is_there_does_not_let_this_mac_in() {
        let (base, _, fake, store) = with_fake("ctl-refusal");
        let here = device(ID_A, "Here");
        store.insert(here.clone()).unwrap();
        // It removed our key: it is there, and it refuses this Mac.
        fake.answers("studio.local", Err("sshDenied"));
        assert!(store.check_now(&here));
        assert_eq!(store.refusal(ID_A), Some("sshDenied"));
        // Its remote access is off: it answers on the network with its port closed.
        fake.answers("studio.local", Err("sshRefused"));
        assert!(!store.check_now(&here));
        assert_eq!(store.refusal(ID_A), Some("sshRefused"));
        // It lets this Mac in again.
        fake.answers("studio.local", Ok(()));
        assert!(store.check_now(&here));
        assert_eq!(store.refusal(ID_A), None);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_last_seen_version_lives_beside_the_list_and_never_in_it() {
        let (base, path, fake, store) = with_fake("ctl-seen");
        store.insert(device(ID_A, "Here")).unwrap();
        let before = fs::read(&path).unwrap();
        assert_eq!(store.seen_version(ID_A), None);
        store.note_version(ID_A, "1.0.0-beta.46").unwrap();
        assert_eq!(store.seen_version(ID_A), Some("1.0.0-beta.46".into()));
        // The file that older releases read is untouched.
        assert_eq!(fs::read(&path).unwrap(), before);
        // Bad text and unknown devices are refused.
        assert_eq!(store.note_version(ID_A, "1.0 0"), Err("badRequest"));
        assert_eq!(store.note_version(ID_B, "1.0.0"), Err("notPaired"));
        // It survives a restart and goes when the device is removed.
        let again = Store::open(path.clone(), fake.clone()).unwrap();
        assert_eq!(again.seen_version(ID_A), Some("1.0.0-beta.46".into()));
        again.remove(ID_A).unwrap();
        assert_eq!(Store::open(path, fake).unwrap().seen_version(ID_A), None);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_device_that_refuses_our_key_is_there_and_no_other_address_is_tried() {
        let (base, _, fake, store) = with_fake("ctl-denied");
        let mut here = device(ID_A, "Here");
        here.last_address = Some("10.0.0.9".into());
        store.insert(here.clone()).unwrap();
        fake.answers("studio.local", Err("sshDenied"));
        fake.bonjour.lock().unwrap().push(("other.local".into(), 22));
        assert_eq!(store.address(&here), Err("sshDenied"));
        assert_eq!(fake.take_tried(), ["studio.local"]);
        assert!(store.check_now(&here));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_name_goes_first_and_its_ipv4_address_is_kept_as_the_last_that_worked() {
        let (base, path, fake, store) = with_fake("ctl-order");
        let here = device(ID_A, "Here");
        assert_eq!(here.last_address, None);
        store.insert(here.clone()).unwrap();
        fake.answers("studio.local", Ok(()));
        fake.addresses.lock().unwrap().insert("studio.local".into(), "192.168.1.20".into());
        assert_eq!(store.address(&here).unwrap().host(), "studio.local");
        assert_eq!(fake.take_tried(), ["studio.local"]);
        let saved = Store::open(path, offline()).unwrap().get(ID_A).unwrap();
        assert_eq!((saved.host.as_str(), saved.last_address.as_deref()), ("studio.local", Some("192.168.1.20")));
        // The name stops answering: the last address is next, and it changes nothing.
        let here = store.get(ID_A).unwrap();
        fake.answers("studio.local", Err("sshUnreachable"));
        fake.answers("192.168.1.20", Ok(()));
        assert_eq!(store.address(&here).unwrap().host(), "192.168.1.20");
        assert_eq!(fake.take_tried(), ["studio.local", "192.168.1.20"]);
        assert_eq!(fake.browsed.load(Ordering::Acquire), 0, "no search while an address works");
        assert_eq!(store.get(ID_A).unwrap(), here);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn where_names_are_slow_the_last_address_goes_first() {
        let (base, _, fake, store) = with_fake("ctl-slow");
        let mut here = device(ID_A, "Here");
        here.last_address = Some("192.168.1.20".into());
        store.insert(here.clone()).unwrap();
        fake.slow_names.store(true, Ordering::Release);
        fake.answers("192.168.1.20", Ok(()));
        assert_eq!(store.address(&here).unwrap().host(), "192.168.1.20");
        assert_eq!(fake.take_tried(), ["192.168.1.20"]);
        assert_eq!(store.get(ID_A).unwrap(), here, "the name stays");
        // Another device has that address now, so the name finds this one and its new address.
        fake.answers("192.168.1.20", Err("sshHostKeyChanged"));
        fake.answers("studio.local", Ok(()));
        fake.addresses.lock().unwrap().insert("studio.local".into(), "192.168.1.21".into());
        assert_eq!(store.address(&here).unwrap().host(), "studio.local");
        assert_eq!(fake.take_tried(), ["192.168.1.20", "studio.local"]);
        assert_eq!(store.get(ID_A).unwrap().last_address.as_deref(), Some("192.168.1.21"));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn when_both_fail_the_bonjour_server_with_the_pinned_key_becomes_the_device() {
        let (base, path, fake, store) = with_fake("ctl-refind");
        let mut here = device(ID_A, "Here");
        here.last_address = Some("192.168.1.20".into());
        store.insert(here.clone()).unwrap();
        // The old name now belongs to another Mac, whose host key does not match.
        fake.answers("studio.local", Err("sshHostKeyChanged"));
        fake.answers("neighbour.local", Err("sshHostKeyChanged"));
        fake.answers("studio-2.local", Ok(()));
        fake.addresses.lock().unwrap().insert("studio-2.local".into(), "192.168.1.31".into());
        *fake.bonjour.lock().unwrap() = vec![
            ("studio.local".into(), 22),
            ("10.0.0.5".into(), 22),
            ("neighbour.local".into(), 22),
            ("studio-2.local".into(), 2222),
            ("later.local".into(), 22),
        ];
        let found = store.address(&here).unwrap();
        assert_eq!((found.host(), found.port()), ("studio-2.local", 2222));
        // The name already tried and a host that is not a Bonjour name are skipped, and the
        // search stops at the first match.
        assert_eq!(fake.take_tried(), ["studio.local", "192.168.1.20", "neighbour.local", "studio-2.local"]);
        let saved = Store::open(path, offline()).unwrap().get(ID_A).unwrap();
        assert_eq!(
            (saved.host.as_str(), saved.port, saved.last_address.as_deref()),
            ("studio-2.local", 2222, Some("192.168.1.31"))
        );
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_search_is_rate_limited_and_finds_nothing_without_a_match() {
        let (base, _, fake, store) = with_fake("ctl-limit");
        let here = device(ID_A, "Here");
        store.insert(here.clone()).unwrap();
        *fake.bonjour.lock().unwrap() = vec![("other.local".into(), 22)];
        fake.answers("other.local", Err("sshHostKeyChanged"));
        assert_eq!(store.address(&here), Err("sshUnreachable"));
        assert_eq!(store.address(&here), Err("sshUnreachable"));
        assert!(!store.check_now(&here));
        assert_eq!(fake.browsed.load(Ordering::Acquire), 1);
        assert_eq!(store.get(ID_A).unwrap(), here, "nothing that did not match is saved");
        let now = Instant::now();
        assert!(may_search(None, now));
        assert!(!may_search(Some(now), now + Duration::from_secs(299)));
        assert!(may_search(Some(now), now + Duration::from_secs(300)));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn an_ip_from_an_older_file_becomes_the_last_address_and_the_name_is_learned() {
        let (base, path) = file("ctl-migrate");
        let text = format!(
            "{{\"version\":1,\"devices\":[{{\"id\":\"{ID_A}\",\"name\":\"Studio\",\"kind\":\"desktop\",\"user\":\"me\",\"host\":\"192.168.1.20\",\"port\":22,\"added\":1}}]}}"
        );
        fs::write(&path, &text).unwrap();
        crate::platform::make_private(&path).unwrap();
        let fake = Arc::new(Fake::default());
        let store = Store::open(path.clone(), fake.clone()).unwrap();
        let migrated = store.get(ID_A).unwrap();
        assert_eq!(migrated.last_address.as_deref(), Some("192.168.1.20"));
        assert!(fs::read_to_string(&path).unwrap().contains("\"lastAddress\": \"192.168.1.20\""));
        // The IP still works, and the check looks for the Bonjour name of the same device.
        fake.answers("192.168.1.20", Ok(()));
        fake.answers("studio.local", Ok(()));
        fake.addresses.lock().unwrap().insert("studio.local".into(), "192.168.1.20".into());
        *fake.bonjour.lock().unwrap() = vec![("studio.local".into(), 22)];
        assert!(store.check_now(&migrated));
        let learned = Store::open(path, offline()).unwrap().get(ID_A).unwrap();
        assert_eq!((learned.host.as_str(), learned.last_address.as_deref()), ("studio.local", Some("192.168.1.20")));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn pairing_by_ip_keeps_it_as_the_last_address_and_a_bad_one_is_refused() {
        let id = DeviceId::parse(ID_A).unwrap();
        let by_ip = Controlled::new(&id, "S", Kind::Desktop, &Destination::new("me", "10.0.0.9", None).unwrap(), 1).unwrap();
        assert_eq!(by_ip.last_address.as_deref(), Some("10.0.0.9"));
        assert_eq!(by_ip.destinations().unwrap().len(), 1, "the same address is tried once");
        let mut bad = device(ID_A, "S");
        bad.last_address = Some("-oProxyCommand=x".into());
        assert_eq!(bad.validate(), Err("devicesFileInvalid"));
        bad.last_address = Some("Studio.Local".into());
        assert_eq!(bad.validate(), Err("devicesFileInvalid"));
        assert!(is_ip("10.0.0.9") && is_ip("fe80::1%en0") && !is_ip("studio.local"));
    }

    #[test]
    fn pinned_applications_are_validated_saved_and_kept_when_pairing_again() {
        let (base, path) = file("ctl-pins");
        let store = Store::open(path.clone(), offline()).unwrap();
        store.insert(device(ID_A, "Studio")).unwrap();
        let pins = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        store.set_pinned(ID_A, &pins(&["com.apple.Safari", "com.apple.Notes"])).unwrap();
        assert_eq!(store.get(ID_A).unwrap().pinned, pins(&["com.apple.Safari", "com.apple.Notes"]));
        for bad in [
            (0..=MAX_PINNED).map(|index| format!("a.b{index}")).collect(),
            pins(&["a.b", "a.b"]),
            pins(&["bad id"]),
            pins(&["-b"]),
            pins(&[""]),
            pins(&["x/y"]),
        ] {
            assert_eq!(store.set_pinned(ID_A, &bad), Err("badRequest"), "{bad:?}");
        }
        assert_eq!(store.set_pinned(ID_B, &pins(&["a.b"])), Err("notPaired"));
        // A refused change leaves the saved pins as they were.
        assert_eq!(store.get(ID_A).unwrap().pinned, pins(&["com.apple.Safari", "com.apple.Notes"]));
        // Pairing again keeps them, and a restart reads them back.
        store.insert(device(ID_A, "Studio renamed")).unwrap();
        let reopened = Store::open(path.clone(), offline()).unwrap();
        assert_eq!(reopened.get(ID_A).unwrap().pinned, pins(&["com.apple.Safari", "com.apple.Notes"]));
        assert_eq!(reopened.get(ID_A).unwrap().name, "Studio renamed");
        // A file that was edited by hand to hold a bad pin is refused.
        let text = fs::read_to_string(&path).unwrap().replace("com.apple.Notes", "bad id");
        fs::write(&path, text).unwrap();
        crate::platform::make_private(&path).unwrap();
        assert!(matches!(Store::open(path, offline()), Err("devicesFileInvalid")));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_file_from_before_pins_has_none() {
        let (base, path) = file("ctl-old");
        let store = Store::open(path.clone(), offline()).unwrap();
        store.insert(device(ID_A, "Studio")).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let without: String = text.lines().filter(|line| !line.contains("pinned")).collect::<Vec<_>>().join("\n");
        let cleaned = without.replace("\"added\": 1700000000,", "\"added\": 1700000000");
        fs::write(&path, cleaned).unwrap();
        crate::platform::make_private(&path).unwrap();
        assert!(Store::open(path, offline()).unwrap().get(ID_A).unwrap().pinned.is_empty());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn only_a_tailnet_address_written_plainly_is_kept() {
        for good in ["100.64.0.1", "100.101.102.103", "100.127.255.254"] {
            assert_eq!(tailnet_address(good).as_deref(), Some(good), "{good}");
        }
        for bad in [
            "100.63.255.255", "100.128.0.1", "192.168.1.20", "10.0.0.9", "fd7a:115c:a1e0::1",
            "100.064.0.1", " 100.64.0.1", "100.64.0.1\n", "100.64.0.1 -oProxyCommand=x",
            "-oProxyCommand=x", "studio.ts.net", "", "100.64.0.1:22", "me@100.64.0.1",
        ] {
            assert_eq!(tailnet_address(bad), None, "{bad:?}");
            let mut device = device(ID_A, "S");
            device.tailnet_address = Some(bad.into());
            assert_eq!(device.validate(), Err("devicesFileInvalid"), "{bad:?}");
        }
    }

    #[test]
    fn the_tailnet_address_goes_third_once_and_never_becomes_the_host() {
        let (base, path, fake, store) = with_fake("ctl-tailnet");
        store.insert(device(ID_A, "Here")).unwrap();
        store.set_tailnet(ID_A, Some("100.88.1.2")).unwrap();
        assert_eq!(store.set_tailnet(ID_A, Some("192.168.1.20")), Err("badRequest"));
        assert_eq!(store.set_tailnet(ID_B, Some("100.88.1.2")), Err("notPaired"));
        let mut here = store.get(ID_A).unwrap();
        here.last_address = Some("192.168.1.20".into());
        store.insert(here.clone()).unwrap();
        let order: Vec<String> = here.destinations().unwrap().iter().map(|d| d.host().to_owned()).collect();
        assert_eq!(order, ["studio.local", "192.168.1.20", "100.88.1.2"]);
        // An address that is also the last one is tried once.
        let mut same = here.clone();
        same.last_address = Some("100.88.1.2".into());
        assert_eq!(same.destinations().unwrap().len(), 2);
        // Away from home only the tailnet answers. It is tried before any Bonjour search, and what
        // is saved stays as it was.
        fake.answers("100.88.1.2", Ok(()));
        *fake.bonjour.lock().unwrap() = vec![("other.local".into(), 22)];
        assert_eq!(store.address(&here).unwrap().host(), "100.88.1.2");
        assert_eq!(fake.take_tried(), ["studio.local", "192.168.1.20", "100.88.1.2"]);
        assert_eq!(fake.browsed.load(Ordering::Acquire), 0);
        let saved = Store::open(path.clone(), offline()).unwrap().get(ID_A).unwrap();
        assert_eq!(
            (saved.host.as_str(), saved.last_address.as_deref(), saved.tailnet_address.as_deref()),
            ("studio.local", Some("192.168.1.20"), Some("100.88.1.2"))
        );
        // A wrong 100.x host fails its host key, and the search runs as before.
        fake.answers("100.88.1.2", Err("sshHostKeyChanged"));
        assert_eq!(store.address(&here), Err("sshHostKeyChanged"));
        assert_eq!(fake.browsed.load(Ordering::Acquire), 1);
        // The device says that it left its tailnet.
        store.set_tailnet(ID_A, None).unwrap();
        assert_eq!(Store::open(path, offline()).unwrap().get(ID_A).unwrap().tailnet_address, None);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_file_from_before_the_tailnet_address_reads_without_it_and_is_not_rewritten() {
        let (base, path) = file("ctl-tailnet-old");
        let text = format!(
            "{{\"version\":1,\"devices\":[{{\"id\":\"{ID_A}\",\"name\":\"Studio\",\"kind\":\"desktop\",\"user\":\"me\",\"host\":\"studio.local\",\"port\":22,\"lastAddress\":\"192.168.1.20\",\"added\":1}}]}}"
        );
        fs::write(&path, &text).unwrap();
        crate::platform::make_private(&path).unwrap();
        let store = Store::open(path.clone(), offline()).unwrap();
        assert_eq!(store.get(ID_A).unwrap().tailnet_address, None);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        store.set_tailnet(ID_A, Some("100.88.1.2")).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("\"tailnetAddress\": \"100.88.1.2\""));
        fs::remove_dir_all(base).unwrap();
    }
}
