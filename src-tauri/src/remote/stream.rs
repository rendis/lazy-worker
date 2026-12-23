//! Links: one SSH session from a paired Lazy Worker to one service of this one, which carries every
//! connection to that service as a stream of its own (`super::mux`), for a device with Control here.
//! The services are a provider server (`provider:<id>`), the Pass-through (`passthrough`), and the
//! screen (`screen`), which relays each stream to macOS Screen Sharing on the loopback of the device
//! (`super::screen`), so the screen of another Mac goes over SSH too and never over the network alone.
//!
//! # The path of one link
//!
//! 1. The controller runs `ssh -- lw-<peer id> lw` (`ssh::stream_command`) on an SSH connection of
//!    its own, the first time one of its apps reaches that service (`SshStreams`), and sends
//!    `{"op":"stream","name":"mux:<service>"}` as its first line (`wire::Opening`), so the process
//!    list shows no device, account, or service. It keeps that one link for the device and service,
//!    and closes it when it carried nothing for `LINK_IDLE`. sshd sees one session, so its limits
//!    (`MaxSessions`, `MaxStartups`) never matter.
//! 2. sshd runs the forced command of the peer's `authorized_keys` line, `<app> remote --peer <id>`,
//!    which stays as it is: `restrict` keeps every kind of forwarding off. The helper accepts only
//!    `lw` in `SSH_ORIGINAL_COMMAND`, reads the first line with a bound, and accepts exactly that
//!    line, with a slug id for a provider (`Opening::parse`, `StreamName::parse`). Anything else is
//!    refused before the app hears of it.
//! 3. The helper opens the app socket after the usual checks that it is ours, and says
//!    `{"hello":{"peer":"<id>","stream":"mux:provider:<server>"}}`. The app checks that the caller is
//!    this app's own program and that the peer is paired and has Control. It lists the connection, so
//!    a revoke, an expiry, a removal, or Cut all ends it and every stream in it. A refusal is a
//!    security event.
//! 4. The app answers `{"ok":"stream"}`, and the link starts. The controller opens one stream in it
//!    for each request or tunnel. For each, the app checks Control again and that the service is on
//!    here (`providerOff`, `passThroughOff`), answers one status line, and serves it: a provider as a
//!    gateway does (`providers::Providers::serve_stream`), with listed paths only, the caller's
//!    credentials dropped, and the key of this Mac put in; the Pass-through as it serves its own
//!    clients (`proxy::Streams::serve`), to the public internet only, on ports 443 and 80.
//!
//! No TCP port is opened for a link, and no port number ever comes from the peer. The device is
//! known by its SSH key, which `authorized_keys` binds to its id, and by the grant that only the
//! person here sets. The key never leaves this Mac, and the token of a launch on the controller
//! never leaves that Mac: its gateway drops it before the request goes out (`providers::relay`).
//!
//! The hub that controls a device uses the same path the other way for what it shares
//! (`mux:hub:<service>`, `super::hub`): the hub opens the link, and the device opens the streams.

use super::{client, destination::Destination, identity::DeviceId, mux, ssh, Layout};
use crate::platform::Duplex;
use crate::providers::{DeviceStream, DeviceStreams, StreamEnd, StreamTarget};
use std::{
    collections::HashMap,
    io::{Cursor, Read, Write},
    net::Shutdown,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::Duration,
};

const PROVIDER: &str = "provider:";
const PASS_THROUGH: &str = "passthrough";
const SCREEN: &str = "screen";
const APP: &str = "app";
const CONTROL: &str = "control";
/// A multiplexed link to a service of the device that runs the command.
const LINK: &str = "mux:";
/// A multiplexed link of the hub that controls this device, which serves its own service to apps here.
const HUB: &str = "hub:";
/// A service of another device that the hub controls, which the hub bridges to this one.
const VIA: &str = "via:";

/// How long a link to a service of a device stays while it carries nothing.
pub const LINK_IDLE: Duration = Duration::from_secs(60);
/// How long the device has to answer a new link.
const LINK_ANSWER: Duration = Duration::from_secs(20);
/// The longest status line of a new link.
const MAX_LINE: usize = 256;

/// A service that one device offers another: a provider server, by its id, the Pass-through, the
/// screen, or one application (`UseApplication`, a stream for each application, see `super::mirror`).
/// A hub shares no screen and no application, so `mux:hub:screen` and `mux:hub:app` are no names.
///
/// `Bridged` is the Pass-through or a provider server of another device that the hub controls,
/// which the hub bridges to a device it controls (`via:<device id>:<service>`). It is a name of a
/// hub link only (`mux:hub:via:…`): the hub opens the link to the device that uses it, and its own
/// link to the device that serves it (`super::hub`).
///
/// `Control` is a name of a hub link only too (`mux:hub:control`), and it shares nothing: a device that no
/// other one can dial opens it to a device that controls it, which sends its requests in it
/// (`super::control_link`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    Control,
    PassThrough,
    Provider(String),
    Screen,
    UseApplication,
    Bridged { device: String, service: Box<Service> },
}

impl Service {
    /// The Pass-through or a provider server of the device `device`, through the hub.
    pub fn bridged(device: &str, service: Service) -> Self {
        Self::Bridged { device: device.to_owned(), service: Box::new(service) }
    }

    /// Reads what a hub may share: `passthrough`, `provider:<slug id>`, or either after
    /// `via:<device id>:`. Never the screen or an application.
    pub fn parse_shared(text: &str) -> Option<Self> {
        let own = |text: &str| Self::parse(text).filter(|service| !matches!(service, Self::Screen | Self::UseApplication));
        let Some(rest) = text.strip_prefix(VIA) else { return own(text) };
        let (device, service) = rest.split_once(':')?;
        super::identity::DeviceId::parse(device).ok()?;
        Some(Self::bridged(device, own(service)?))
    }

    /// Reads `passthrough`, `screen`, `app`, or `provider:<slug id>`, and nothing else.
    pub fn parse(text: &str) -> Option<Self> {
        if text == PASS_THROUGH {
            return Some(Self::PassThrough);
        }
        if text == SCREEN {
            return Some(Self::Screen);
        }
        if text == APP {
            return Some(Self::UseApplication);
        }
        let server = text.strip_prefix(PROVIDER)?;
        crate::providers::is_slug(server).then(|| Self::Provider(server.to_owned()))
    }

    pub fn argument(&self) -> String {
        match self {
            Self::Provider(server) => format!("{PROVIDER}{server}"),
            Self::PassThrough => PASS_THROUGH.to_owned(),
            Self::Screen => SCREEN.to_owned(),
            Self::UseApplication => APP.to_owned(),
            Self::Control => CONTROL.to_owned(),
            Self::Bridged { device, service } => format!("{VIA}{device}:{}", service.argument()),
        }
    }

    fn of(target: StreamTarget) -> Result<Self, &'static str> {
        match target {
            StreamTarget::Provider(server) if crate::providers::is_slug(server) => Ok(Self::Provider(server.to_owned())),
            StreamTarget::Provider(_) => Err("streamInvalid"),
            StreamTarget::PassThrough => Ok(Self::PassThrough),
        }
    }
}

/// The link that the first line of a session opens (`wire::Opening`). Every name is checked here,
/// on both sides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamName {
    /// A link to a service of the device that runs the command (`mux:<service>`). The other device
    /// opens the streams in it, and this one serves them.
    Link(Service),
    /// The link of the device that controls this one, which serves `Service` of its own to apps
    /// here (`mux:hub:<service>`). The controller opens it, and this device opens the streams in it.
    /// See `super::hub`.
    HubLink(Service),
}

impl StreamName {
    /// Reads a name alone: `mux:` or `mux:hub:` before `provider:<id>` or `passthrough`, or `mux:screen`.
    /// A bridged service (`via:<device id>:…`) follows `mux:hub:` only.
    pub fn parse(text: &str) -> Option<Self> {
        let rest = text.strip_prefix(LINK)?;
        match rest.strip_prefix(HUB) {
            Some(CONTROL) => Some(Self::HubLink(Service::Control)),
            Some(service) => Service::parse_shared(service).map(Self::HubLink),
            None => Service::parse(rest).map(Self::Link),
        }
    }

    /// The name as the first line and the hello carry it.
    pub fn argument(&self) -> String {
        match self {
            Self::Link(service) => format!("{LINK}{}", service.argument()),
            Self::HubLink(service) => format!("{LINK}{HUB}{}", service.argument()),
        }
    }
}

/// Finds where a controlled device answers now.
pub type Addresses = dyn Fn(&str) -> Result<Destination, &'static str> + Send + Sync;

type Key = (String, Service);

/// One link to a service of a device, and the ssh under it.
struct Opened {
    link: Arc<mux::Link>,
    end: Arc<dyn client::End>,
}

impl Opened {
    fn close(&self) {
        self.link.close();
        self.end.close();
    }
}

/// The links of this Mac to the services of the devices it controls, over the system ssh.
pub struct SshStreams {
    layout: Layout,
    addresses: Box<Addresses>,
    configured: AtomicBool,
    idle: Duration,
    links: Arc<Mutex<HashMap<Key, Arc<Opened>>>>,
    /// One link of a device and service opens at a time.
    opening: Mutex<HashMap<Key, Arc<Mutex<()>>>>,
}

impl SshStreams {
    pub fn new(layout: Layout, addresses: Box<Addresses>) -> Self {
        Self::with_idle(layout, addresses, LINK_IDLE)
    }

    /// The same, with links that close after carrying nothing for `idle`.
    pub fn with_idle(layout: Layout, addresses: Box<Addresses>, idle: Duration) -> Self {
        Self { layout, addresses, configured: AtomicBool::new(false), idle, links: Arc::default(), opening: Mutex::default() }
    }

    /// Starts `ssh -- lw-<device id> lw` with the name in its first line, on an SSH connection of its
    /// own: one session for the whole link, so it never shares a master with anything else.
    fn ssh(&self, device: &str, name: &StreamName) -> Result<client::Pipes, &'static str> {
        let peer = DeviceId::parse(device)?;
        if !self.configured.load(Ordering::Acquire) {
            ssh::write_config(&self.layout)?;
            self.configured.store(true, Ordering::Release);
        }
        let destination = (self.addresses)(device)?;
        client::spawn(ssh::stream_command(&self.layout, &destination, &peer, name)?)
    }

    /// Opens the link of the hub to one service of its own (`mux:hub:<service>`). The hub keeps it.
    pub fn open_link(&self, device: &str, service: &Service) -> Result<DeviceStream, &'static str> {
        let pipes = self.ssh(device, &StreamName::HubLink(service.clone()))?;
        Ok(DeviceStream { reader: pipes.reader, writer: pipes.writer, end: Arc::new(SshEnd(pipes.end)) })
    }

    /// The link to a service of a device: the one that is up, or a new one. A device that refuses the
    /// link answers its status line, which goes to the caller as the answer of its stream.
    fn link(&self, device: &str, service: &Service) -> Result<Result<Arc<mux::Link>, Vec<u8>>, &'static str> {
        let key = (device.to_owned(), service.clone());
        let up = || self.links.lock().ok().and_then(|links| links.get(&key).filter(|open| open.link.is_up()).map(|open| open.link.clone()));
        if let Some(link) = up() {
            return Ok(Ok(link));
        }
        let gate = self.opening.lock().map_err(|_| "streamUnavailable")?.entry(key.clone()).or_default().clone();
        let _opening = gate.lock().map_err(|_| "streamUnavailable")?;
        if let Some(link) = up() {
            return Ok(Ok(link));
        }
        let client::Pipes { mut reader, writer, end } = self.ssh(device, &StreamName::Link(service.clone()))?;
        // A device that never answers is cut, so a caller is not held.
        let (answered, waiting) = mpsc::channel::<()>();
        let watched = end.clone();
        thread::spawn(move || {
            if waiting.recv_timeout(LINK_ANSWER) == Err(mpsc::RecvTimeoutError::Timeout) {
                watched.close();
            }
        });
        let line = read_line(&mut reader);
        let _ = answered.send(());
        let Some(line) = line else {
            let reason = end.reason();
            end.close();
            return Err(reason);
        };
        if !is_ok(&line) {
            end.close();
            return Ok(Err(refusal(&line)));
        }
        let link = match mux::join_pipes(reader, writer).map_err(|_| "streamFailed").and_then(|transport| mux::Link::start(transport, None)) {
            Ok(link) => link,
            Err(code) => {
                end.close();
                return Err(code);
            }
        };
        let opened = Arc::new(Opened { link: link.clone(), end });
        if let Ok(mut links) = self.links.lock() {
            if let Some(old) = links.insert(key.clone(), opened.clone()) {
                old.close();
            }
        }
        let (links, idle) = (self.links.clone(), self.idle);
        let _ = thread::Builder::new().name("device-link".into()).spawn(move || {
            // It ends when it drops, or when it carried nothing for its idle time.
            while !opened.link.wait_timeout(idle.min(Duration::from_secs(5))) && opened.link.quiet_for() < idle {}
            if let Ok(mut links) = links.lock() {
                if links.get(&key).is_some_and(|listed| Arc::ptr_eq(listed, &opened)) {
                    links.remove(&key);
                }
            }
            opened.close();
        });
        Ok(Ok(link))
    }

    /// Closes the links to a device, and every stream in them, for example when it is removed.
    pub fn cut(&self, device: &str) {
        let gone: Vec<Arc<Opened>> = match self.links.lock() {
            Ok(mut links) => {
                let keys: Vec<Key> = links.keys().filter(|(owner, _)| owner == device).cloned().collect();
                keys.iter().filter_map(|key| links.remove(key)).collect()
            }
            Err(_) => Vec::new(),
        };
        for opened in gone {
            opened.close();
        }
    }

    /// Closes every link, when the app quits.
    pub fn stop(&self) {
        let gone: Vec<Arc<Opened>> = self.links.lock().map(|mut links| links.drain().map(|(_, opened)| opened).collect()).unwrap_or_default();
        for opened in gone {
            opened.close();
        }
    }

    /// Closes the link to one service of a device, and every stream in it.
    pub fn close(&self, device: &str, service: &Service) {
        let gone = self.links.lock().ok().and_then(|mut links| links.remove(&(device.to_owned(), service.clone())));
        if let Some(opened) = gone {
            opened.close();
        }
    }

    /// One stream on the link to a service of the device. A link that ended meanwhile is opened
    /// again once.
    pub fn open_service(&self, device: &str, service: &Service) -> Result<DeviceStream, &'static str> {
        for _ in 0..2 {
            let link = match self.link(device, service)? {
                Ok(link) => link,
                Err(answer) => {
                    return Ok(DeviceStream {
                        reader: Box::new(Cursor::new(answer)),
                        writer: Box::new(std::io::sink()),
                        end: Arc::new(Refused),
                    })
                }
            };
            match link.open() {
                Ok(stream) => {
                    let (reader, writer) = (stream.try_clone().map_err(|_| "streamFailed")?, stream.try_clone().map_err(|_| "streamFailed")?);
                    return Ok(DeviceStream { reader: Box::new(reader), writer: Box::new(HalfClose(writer)), end: Arc::new(StreamClose(stream)) });
                }
                Err("streamsFull") => return Err("streamsFull"),
                Err(_) => continue,
            }
        }
        Err("streamFailed")
    }

    /// Links up to a device now.
    #[cfg(test)]
    pub fn links(&self, device: &str) -> usize {
        self.links.lock().map(|links| links.iter().filter(|((owner, _), open)| owner == device && open.link.is_up()).count()).unwrap_or(0)
    }
}

impl DeviceStreams for SshStreams {
    /// One stream on the link to that service of the device.
    fn open(&self, device: &str, target: StreamTarget) -> Result<DeviceStream, &'static str> {
        self.open_service(device, &Service::of(target)?)
    }
}

/// Ends the ssh of a link of the hub.
struct SshEnd(Arc<dyn client::End>);

impl StreamEnd for SshEnd {
    fn close(&self) {
        self.0.close();
    }

    fn reason(&self) -> &'static str {
        self.0.reason()
    }
}

/// The writing half of a stream. Dropping it ends the request, as closing the input of ssh does,
/// and the answer goes on.
struct HalfClose(Duplex);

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

/// Ends one stream on a link. The link goes on.
struct StreamClose(Duplex);

impl StreamEnd for StreamClose {
    fn close(&self) {
        self.0.end();
    }
}

/// A stream whose link the device refused: its answer says why.
struct Refused;

impl StreamEnd for Refused {
    fn close(&self) {}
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
    serde_json::from_slice::<serde_json::Value>(line).ok().and_then(|value| value.get("ok").and_then(|ok| ok.as_str()).map(str::to_owned)).as_deref()
        == Some("stream")
}

/// The refusal of the device as one line with its word, and nothing else of its text.
fn refusal(line: &[u8]) -> Vec<u8> {
    let value: Option<serde_json::Value> = serde_json::from_slice(line).ok();
    let code = value
        .as_ref()
        .and_then(|value| value.get("error"))
        .and_then(|code| code.as_str())
        .filter(|code| code.len() <= 48 && code.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .unwrap_or("streamFailed");
    format!("{}\n", serde_json::json!({ "error": code })).into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::wire::Opening;

    /// What the helper reads from a first line that carries the text after `stream ` as its name.
    /// Text without that start is read as a first line of its own.
    fn from_command(text: &str) -> Option<StreamName> {
        let line = match text.strip_prefix("stream ") {
            Some(name) => format!("{{\"op\":\"stream\",\"name\":\"{name}\"}}"),
            None => text.to_owned(),
        };
        match Opening::parse(line.as_bytes())? {
            Opening::Stream(name) => Some(name),
            _ => None,
        }
    }

    #[test]
    fn only_a_link_to_a_provider_with_a_slug_id_is_a_name() {
        let name = from_command("stream mux:provider:p-0a1b2c3d4e5f").unwrap();
        assert_eq!(name, StreamName::Link(Service::Provider("p-0a1b2c3d4e5f".into())));
        assert_eq!(name.argument(), "mux:provider:p-0a1b2c3d4e5f");
        assert_eq!(StreamName::parse(&name.argument()), Some(name));
        for bad in [
            "stream",
            "stream ",
            "stream mux:",
            "stream mux:provider:",
            "stream  mux:provider:p-a",
            "stream mux:provider:p-a ",
            "stream mux:provider:p-a\n",
            "stream mux:provider:P-A",
            "stream mux:provider:../key",
            "stream mux:provider:p a",
            "stream mux:provider:p-a;id",
            "stream mux:provider:p-a mux:provider:p-b",
            "stream mux:proxy:p-a",
            "stream mux:Provider:p-a",
            "stream Mux:provider:p-a",
            "Stream mux:provider:p-a",
            "stream:mux:provider:p-a",
            "stream mux:mux:provider:p-a",
            // The names of single streams are gone: one link carries them all.
            "stream provider:p-a",
            "dispatch",
        ] {
            assert_eq!(from_command(bad), None, "{bad:?}");
        }
        assert_eq!(from_command(&format!("stream mux:provider:{}", "a".repeat(65))), None);
        assert!(from_command(&format!("stream mux:provider:{}", "a".repeat(64))).is_some());
        assert_eq!(Service::of(StreamTarget::Provider("p/x")).err(), Some("streamInvalid"));
    }

    #[test]
    fn a_hub_link_names_one_service_exactly() {
        assert_eq!(from_command("stream mux:hub:passthrough"), Some(StreamName::HubLink(Service::PassThrough)));
        let provider = from_command("stream mux:hub:provider:p-kimi").unwrap();
        assert_eq!(provider, StreamName::HubLink(Service::Provider("p-kimi".into())));
        assert_eq!(provider.argument(), "mux:hub:provider:p-kimi");
        assert_eq!(StreamName::parse(&provider.argument()), Some(provider));
        for bad in [
            "stream mux:hub:", "stream mux:hub:mux:hub:passthrough", "stream mux:hub:provider:", "stream mux:hub:provider:../x",
            "stream mux:hub: passthrough", "stream mux:hub:passthrough ", "stream Mux:hub:passthrough", "stream mux:hub:shell",
            "stream mux:hub:provider:p-a;id", "stream mux:hub passthrough", "stream serve:passthrough", "stream mux:Hub:passthrough",
            "stream mux:hub:hub:passthrough",
        ] {
            assert_eq!(from_command(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_bridged_service_is_a_name_of_a_hub_link_only() {
        const ID: &str = "0123456789abcdef0123456789abcdef";
        let provider = from_command(&format!("stream mux:hub:via:{ID}:provider:p-kimi")).unwrap();
        assert_eq!(provider, StreamName::HubLink(Service::bridged(ID, Service::Provider("p-kimi".into()))));
        assert_eq!(StreamName::parse(&provider.argument()), Some(provider));
        let pass = StreamName::HubLink(Service::bridged(ID, Service::PassThrough));
        assert_eq!(pass.argument(), format!("mux:hub:via:{ID}:passthrough"));
        assert_eq!(StreamName::parse(&pass.argument()), Some(pass));
        // The longest name still fits the first line.
        let long = StreamName::HubLink(Service::bridged(ID, Service::Provider("a".repeat(64))));
        assert!(from_command(&format!("stream {}", long.argument())).is_some());
        for bad in [
            format!("stream mux:via:{ID}:passthrough"),
            format!("stream mux:hub:via:{ID}:screen"),
            format!("stream mux:hub:via:{ID}:via:{ID}:passthrough"),
            format!("stream mux:hub:via:{ID}:"),
            format!("stream mux:hub:via:{ID}"),
            format!("stream mux:hub:via:{}:passthrough", ID.to_uppercase()),
            "stream mux:hub:via:0123:passthrough".to_owned(),
            "stream mux:hub:via::passthrough".to_owned(),
            format!("stream mux:hub:via:{ID}:provider:../x"),
            format!("stream mux:hub:via:{ID}:provider:p-a passthrough"),
            format!("stream mux:hub:via:{ID}x:passthrough"),
        ] {
            assert_eq!(from_command(&bad), None, "{bad:?}");
        }
        assert_eq!(Service::parse(&format!("via:{ID}:passthrough")), None);
    }

    #[test]
    fn the_pass_through_is_one_exact_name() {
        assert_eq!(from_command("stream mux:passthrough"), Some(StreamName::Link(Service::PassThrough)));
        assert_eq!(StreamName::Link(Service::PassThrough).argument(), "mux:passthrough");
        for bad in [
            "stream mux:passthrough ", "stream  mux:passthrough", "stream mux:Passthrough", "stream mux:passthrough:443",
            "stream mux:passthrough\n", "stream mux:pass-through", "stream mux:passthrough mux:provider:p-a", "mux:passthrough",
            "stream passthrough",
        ] {
            assert_eq!(from_command(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_screen_is_one_exact_name_and_never_a_hub_link() {
        assert_eq!(from_command("stream mux:screen"), Some(StreamName::Link(Service::Screen)));
        assert_eq!(StreamName::Link(Service::Screen).argument(), "mux:screen");
        assert_eq!(StreamName::parse("mux:screen"), Some(StreamName::Link(Service::Screen)));
        for bad in [
            "stream mux:screen ", "stream  mux:screen", "stream mux:Screen", "stream mux:screen:5900", "stream mux:screen\n",
            "stream mux:screens", "stream mux:screen mux:passthrough", "mux:screen", "stream screen", "stream mux:hub:screen",
            "stream mux:provider:screen:x", "stream mux:screen;id", "stream mux:vnc",
        ] {
            assert_eq!(from_command(bad), None, "{bad:?}");
        }
        assert_eq!(StreamName::parse("mux:hub:screen"), None);
    }

    #[test]
    fn using_an_application_is_one_exact_name_and_never_a_hub_link() {
        assert_eq!(from_command("stream mux:app"), Some(StreamName::Link(Service::UseApplication)));
        assert_eq!(StreamName::Link(Service::UseApplication).argument(), "mux:app");
        for bad in [
            "stream mux:app ", "stream  mux:app", "stream mux:App", "stream mux:app:com.apple.TextEdit", "stream mux:app\n", "stream mux:apps",
            "stream mux:app mux:screen", "mux:app", "stream app", "stream mux:hub:app", "stream mux:provider:app:x", "stream mux:app;id",
        ] {
            assert_eq!(from_command(bad), None, "{bad:?}");
        }
        assert_eq!(StreamName::parse("mux:hub:app"), None);
        assert_eq!(Service::parse_shared("app"), None);
        assert_eq!(Service::parse_shared("via:0123456789abcdef0123456789abcdef:app"), None);
    }

    #[test]
    fn a_refusal_of_the_device_keeps_only_its_word() {
        assert_eq!(refusal(br#"{"error":"notPermitted","x":"<b>"}"#), b"{\"error\":\"notPermitted\"}\n");
        assert_eq!(refusal(br#"{"error":"a b"}"#), b"{\"error\":\"streamFailed\"}\n");
        assert_eq!(refusal(b"junk"), b"{\"error\":\"streamFailed\"}\n");
        assert!(is_ok(br#"{"ok":"stream"}"#) && !is_ok(br#"{"ok":"shell"}"#));
    }
}
