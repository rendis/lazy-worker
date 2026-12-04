//! The Pass-through: an HTTP proxy (CONNECT and plain HTTP) that listens on `127.0.0.1` only.
//!
//! Another computer reaches it only over SSH: a paired device with Control opens one stream for
//! each connection on its link (`remote::stream`, `mux:passthrough`), and the app serves
//! that stream here (`Streams::serve`) with the same logic as a local connection. No port is open
//! to the network.
//!
//! Every request goes to the public internet only, on ports 443 and 80. The host is resolved once,
//! each address is checked (`public_target`), the connection goes to a checked address, and the
//! address that answered is checked again, so a second DNS answer can never reach this Mac or its
//! network. The log keeps who asked, the host and port, and the outcome. Never a header or a body.

use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const HEAD_LIMIT: usize = 64 * 1024;
const HEAD_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const ACCEPT_INTERVAL: Duration = Duration::from_millis(100);
const PEER_MEMORY: Duration = Duration::from_secs(24 * 60 * 60);
const LOG_LIMIT: usize = 200;
const LOG_TARGET_LIMIT: usize = 120;
/// The only ports a request may reach: HTTPS and HTTP.
const PORTS: [u16; 2] = [443, 80];

/// One request, kept in memory while the server runs.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: u64,
    /// Seconds since the Unix epoch.
    pub time: u64,
    /// The name of the device that asked, or `127.0.0.1` for this Mac.
    pub peer: String,
    pub target: String,
    pub outcome: &'static str,
    /// Why this Mac could not open the way to another device's Pass-through, as a code of ours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

/// A computer that used the Pass-through in the last day.
#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    /// The device id, or `127.0.0.1` for this Mac.
    pub address: String,
    pub name: Option<String>,
    /// True for a paired device that came over SSH.
    pub device: bool,
    pub connections: usize,
    pub idle_seconds: u64,
}

/// Who a connection speaks for.
#[derive(Clone)]
struct Visitor {
    key: String,
    name: Option<String>,
    device: bool,
}

impl Visitor {
    fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.key)
    }
}

struct PeerState {
    name: Option<String>,
    device: bool,
    connections: usize,
    last_seen: Instant,
}

/// One end of a connection: a TCP socket of this Mac, or the app socket of a stream.
enum Conn {
    Tcp(TcpStream),
    #[cfg(unix)]
    Unix(crate::platform::Duplex),
}

impl Conn {
    fn try_clone(&self) -> io::Result<Self> {
        Ok(match self {
            Self::Tcp(stream) => Self::Tcp(stream.try_clone()?),
            #[cfg(unix)]
            Self::Unix(stream) => Self::Unix(stream.try_clone()?),
        })
    }

    fn shutdown(&self, how: Shutdown) {
        let _ = match self {
            Self::Tcp(stream) => stream.shutdown(how),
            #[cfg(unix)]
            Self::Unix(stream) => stream.shutdown(how),
        };
    }

    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        match self {
            Self::Tcp(stream) => stream.set_read_timeout(timeout),
            #[cfg(unix)]
            Self::Unix(stream) => stream.set_read_timeout(timeout),
        }
    }
}

impl Read for Conn {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.read(buffer),
            #[cfg(unix)]
            Self::Unix(stream) => stream.read(buffer),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.write(buffer),
            #[cfg(unix)]
            Self::Unix(stream) => stream.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Tcp(stream) => stream.flush(),
            #[cfg(unix)]
            Self::Unix(stream) => stream.flush(),
        }
    }
}

type Resolve = dyn Fn(&str, u16) -> io::Result<Vec<SocketAddr>> + Send + Sync;
type OwnAddresses = dyn Fn() -> Vec<IpAddr> + Send + Sync;

/// Where requests may go. The app uses `internet`. A test may resolve names itself, or reach a
/// loopback upstream on any port.
pub(crate) struct Policy {
    /// Resolves a host once per request.
    resolve: Box<Resolve>,
    /// The addresses of the interfaces of this machine, read for each request.
    own: Box<OwnAddresses>,
    /// A test reaches its own upstream on this machine, on any port.
    any_target: bool,
}

impl Policy {
    pub(crate) fn internet() -> Self {
        Self {
            resolve: Box::new(|host, port| Ok((host, port).to_socket_addrs()?.collect())),
            own: Box::new(interfaces::own_addresses),
            any_target: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn any_target() -> Self {
        Self { any_target: true, ..Self::internet() }
    }

    fn allows(&self, ip: IpAddr, own: &[IpAddr]) -> bool {
        let ip = ip.to_canonical();
        self.any_target || (public_target(ip) && !own.contains(&ip))
    }
}

/// True for an address of the public internet. Loopback, private, link-local, shared (CGNAT),
/// multicast, documentation, and reserved ranges are refused, also inside IPv6 forms that carry IPv4.
pub(crate) fn public_target(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => public_v6(ip),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let refused = a == 0
        || a == 10
        || a == 127
        || (a == 100 && b & 0xc0 == 64)
        || (a == 169 && b == 254)
        || (a == 172 && b & 0xf0 == 16)
        || (a == 192 && b == 168)
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 198 && b & 0xfe == 18)
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || a >= 224;
    !refused
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let embedded = |high: u16, low: u16| Ipv4Addr::new((high >> 8) as u8, high as u8, (low >> 8) as u8, low as u8);
    if s[..6] == [0; 6] {
        // `::`, `::1`, and the old IPv4-compatible form.
        return false;
    }
    if s[0] & 0xfe00 == 0xfc00 || s[0] & 0xffc0 == 0xfe80 || s[0] & 0xffc0 == 0xfec0 || s[0] & 0xff00 == 0xff00 {
        return false;
    }
    match s {
        // Documentation, Teredo, discard, and the local NAT64 range.
        [0x2001, 0x0db8, ..] | [0x2001, 0x0000, ..] | [0x0100, 0, 0, 0, ..] | [0x0064, 0xff9b, 0x0001, ..] => false,
        // NAT64 and 6to4 carry an IPv4 address, which must be public too.
        [0x0064, 0xff9b, 0, 0, 0, 0, high, low] => public_v4(embedded(high, low)),
        [0x2002, high, low, ..] => public_v4(embedded(high, low)),
        _ => true,
    }
}

/// The adapter that lists the addresses of this machine's own interfaces.
pub(crate) mod interfaces {
    use std::net::IpAddr;

    pub fn own_addresses() -> Vec<IpAddr> {
        own_interfaces().into_iter().map(|(_, address)| address).collect()
    }

    /// Each address of this machine with the name of its interface, such as `en0` or `utun4`.
    #[cfg(unix)]
    pub fn own_interfaces() -> Vec<(String, IpAddr)> {
        use std::net::{Ipv4Addr, Ipv6Addr};
        let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: `getifaddrs` fills the pointer with a list that `freeifaddrs` releases below.
        if unsafe { libc::getifaddrs(&mut first) } != 0 {
            return Vec::new();
        }
        let mut addresses = Vec::new();
        let mut current = first;
        while !current.is_null() {
            // SAFETY: each node of the list is valid until `freeifaddrs`.
            let node = unsafe { &*current };
            if !node.ifa_addr.is_null() {
                // SAFETY: `ifa_addr` points to a socket address whose family says its type.
                let address = match i32::from(unsafe { (*node.ifa_addr).sa_family }) {
                    libc::AF_INET => {
                        let address = unsafe { &*(node.ifa_addr as *const libc::sockaddr_in) };
                        Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr))))
                    }
                    libc::AF_INET6 => {
                        let address = unsafe { &*(node.ifa_addr as *const libc::sockaddr_in6) };
                        Some(IpAddr::V6(Ipv6Addr::from(address.sin6_addr.s6_addr)))
                    }
                    _ => None,
                };
                if let Some(address) = address {
                    // SAFETY: `ifa_name` is a C string that lives as long as the node.
                    let name = unsafe { std::ffi::CStr::from_ptr(node.ifa_name) };
                    addresses.push((name.to_string_lossy().into_owned(), address));
                }
            }
            current = node.ifa_next;
        }
        // SAFETY: the list came from `getifaddrs` and is released once.
        unsafe { libc::freeifaddrs(first) };
        addresses
    }

    #[cfg(not(unix))]
    pub fn own_interfaces() -> Vec<(String, IpAddr)> {
        Vec::new()
    }
}

struct Shared {
    stop: AtomicBool,
    peers: Mutex<HashMap<String, PeerState>>,
    streams: Mutex<HashMap<u64, Conn>>,
    next_stream: AtomicU64,
    log: Mutex<VecDeque<LogEntry>>,
    next_entry: AtomicU64,
    policy: Policy,
}

impl Shared {
    fn new(policy: Policy) -> Self {
        Self {
            stop: AtomicBool::new(false),
            peers: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
            next_stream: AtomicU64::new(0),
            log: Mutex::new(VecDeque::new()),
            next_entry: AtomicU64::new(0),
            policy,
        }
    }

    /// Keeps the newest entries only, so a server left on for days stays small.
    fn record(&self, peer: &str, target: &str, outcome: &'static str) {
        let entry = LogEntry {
            id: self.next_entry.fetch_add(1, Ordering::Relaxed),
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs()),
            peer: peer.chars().take(LOG_TARGET_LIMIT).collect(),
            target: target.chars().take(LOG_TARGET_LIMIT).collect(),
            outcome,
            reason: None,
        };
        if let Ok(mut log) = self.log.lock() {
            if log.len() == LOG_LIMIT {
                log.pop_back();
            }
            log.push_front(entry);
        }
    }

    /// Lists a connection, so a stop closes it. A stop that came first closes it at once.
    fn list(&self, conn: &Conn) -> Option<u64> {
        let id = self.next_stream.fetch_add(1, Ordering::Relaxed);
        if let (Ok(clone), Ok(mut streams)) = (conn.try_clone(), self.streams.lock()) {
            streams.insert(id, clone);
        }
        if self.stop.load(Ordering::SeqCst) {
            conn.shutdown(Shutdown::Both);
            self.unlist(id);
            return None;
        }
        Some(id)
    }

    fn unlist(&self, id: u64) {
        if let Ok(mut streams) = self.streams.lock() {
            streams.remove(&id);
        }
    }
}

pub struct Server {
    shared: Arc<Shared>,
    port: u16,
    listener: Option<JoinHandle<()>>,
}

/// Serves the streams of paired devices while its server runs. A stop ends the open ones.
#[derive(Clone)]
pub struct Streams(Arc<Shared>);

impl Streams {
    /// Serves one stream of the paired device `peer` until either side closes. Answers the code of a
    /// refusal, for the security log, or nothing.
    #[cfg(unix)]
    pub fn serve(&self, peer: &str, name: Option<String>, stream: crate::platform::Duplex) -> Option<&'static str> {
        let visitor = Visitor { key: peer.to_owned(), name, device: true };
        serve(Conn::Unix(stream), visitor, &self.0).unwrap_or(None)
    }

    #[cfg(test)]
    fn is_running(&self) -> bool {
        !self.0.stop.load(Ordering::SeqCst)
    }
}

impl Server {
    pub fn start(port: u16) -> Result<Self, &'static str> {
        Self::start_with(port, Policy::internet())
    }

    pub(crate) fn start_with(port: u16, policy: Policy) -> Result<Self, &'static str> {
        // Loopback only: another computer comes over SSH, never through a port of this Mac.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|error| match error.kind() {
            io::ErrorKind::AddrInUse => "proxyPortInUse",
            _ => "proxyStartFailed",
        })?;
        listener
            .set_nonblocking(true)
            .map_err(|_| "proxyStartFailed")?;
        let port = listener
            .local_addr()
            .map_err(|_| "proxyStartFailed")?
            .port();
        let shared = Arc::new(Shared::new(policy));
        let accepting = shared.clone();
        let listener = thread::spawn(move || accept(listener, accepting));
        Ok(Self {
            shared,
            port,
            listener: Some(listener),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn is_running(&self) -> bool {
        self.listener
            .as_ref()
            .is_some_and(|listener| !listener.is_finished())
    }

    pub fn streams(&self) -> Streams {
        Streams(self.shared.clone())
    }

    /// The newest requests first.
    pub fn log(&self) -> Vec<LogEntry> {
        self.shared
            .log
            .lock()
            .map(|log| log.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn peers(&self) -> Vec<Peer> {
        let Ok(mut peers) = self.shared.peers.lock() else {
            return Vec::new();
        };
        peers.retain(|_, peer| peer.connections > 0 || peer.last_seen.elapsed() < PEER_MEMORY);
        let mut list: Vec<_> = peers
            .iter()
            .map(|(address, peer)| Peer {
                address: address.clone(),
                name: peer.name.clone(),
                device: peer.device,
                connections: peer.connections,
                idle_seconds: peer.last_seen.elapsed().as_secs(),
            })
            .collect();
        list.sort_unstable_by(|a, b| {
            (b.connections > 0)
                .cmp(&(a.connections > 0))
                .then(a.idle_seconds.cmp(&b.idle_seconds))
                .then(a.address.cmp(&b.address))
        });
        list
    }
}

impl Drop for Server {
    /// Off means off for everyone: every open connection ends, the streams of other devices too.
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Ok(streams) = self.shared.streams.lock() {
            for stream in streams.values() {
                stream.shutdown(Shutdown::Both);
            }
        }
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

fn accept(listener: TcpListener, shared: Arc<Shared>) {
    while !shared.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, address)) => {
                let shared = shared.clone();
                thread::spawn(move || {
                    // Accepted sockets can inherit the listener's non-blocking mode.
                    if stream.set_nonblocking(false).is_err() {
                        return;
                    }
                    let key = address.ip().to_canonical().to_string();
                    let visitor = Visitor { key, name: None, device: false };
                    let _ = serve(Conn::Tcp(stream), visitor, &shared);
                });
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(ACCEPT_INTERVAL)
            }
            Err(_) => thread::sleep(ACCEPT_INTERVAL),
        }
    }
}

/// Counts one connection for its computer while it lives.
struct Visit<'a> {
    shared: &'a Shared,
    key: String,
}

impl<'a> Visit<'a> {
    fn start(shared: &'a Shared, visitor: &Visitor) -> Self {
        if let Ok(mut peers) = shared.peers.lock() {
            let state = peers.entry(visitor.key.clone()).or_insert(PeerState {
                name: None,
                device: visitor.device,
                connections: 0,
                last_seen: Instant::now(),
            });
            state.name = visitor.name.clone();
            state.connections += 1;
            state.last_seen = Instant::now();
        }
        Self { shared, key: visitor.key.clone() }
    }
}

impl Drop for Visit<'_> {
    fn drop(&mut self) {
        if let Ok(mut peers) = self.shared.peers.lock() {
            if let Some(state) = peers.get_mut(&self.key) {
                state.connections = state.connections.saturating_sub(1);
                state.last_seen = Instant::now();
            }
        }
    }
}

/// Takes a listed connection off the list, however its request ends.
struct Listed<'a> {
    shared: &'a Shared,
    id: u64,
}

impl Drop for Listed<'_> {
    fn drop(&mut self) {
        self.shared.unlist(self.id);
    }
}

fn refuse(stream: &mut impl Write, status: &str) -> io::Result<()> {
    stream.write_all(
        format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").as_bytes(),
    )
}

/// Serves one connection: one request, or one tunnel. Answers the code of a refused target.
fn serve(mut client: Conn, visitor: Visitor, shared: &Shared) -> io::Result<Option<&'static str>> {
    let Some(id) = shared.list(&client) else {
        return Ok(None);
    };
    let _listed = Listed { shared, id };
    let _visit = Visit::start(shared, &visitor);
    let peer = visitor.label().to_owned();

    client.set_read_timeout(Some(HEAD_TIMEOUT))?;
    let Some((head, rest)) = read_head(&mut client)? else {
        shared.record(&peer, "", "invalid");
        refuse(&mut client, "400 Bad Request")?;
        return Ok(None);
    };
    let Some(request) = Request::parse(&head) else {
        shared.record(&peer, "", "invalid");
        refuse(&mut client, "400 Bad Request")?;
        return Ok(None);
    };
    let target = format!("{}:{}", request.host, request.port);
    let mut upstream = match connect(&request.host, request.port, &shared.policy) {
        Ok(upstream) => upstream,
        Err(refusal @ (Refusal::Target | Refusal::Port)) => {
            shared.record(&peer, &target, "blocked");
            refuse(&mut client, "403 Forbidden")?;
            return Ok(Some(if matches!(refusal, Refusal::Port) { "portBlocked" } else { "targetBlocked" }));
        }
        Err(Refusal::Unreachable) => {
            shared.record(&peer, &target, "unreachable");
            refuse(&mut client, "502 Bad Gateway")?;
            return Ok(None);
        }
    };
    shared.record(&peer, &target, "ok");
    match request.forward {
        Some(head) => upstream.write_all(head.as_bytes())?,
        None => client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?,
    }
    upstream.write_all(&rest)?;
    client.set_read_timeout(None)?;
    tunnel(client, upstream, shared)?;
    Ok(None)
}

pub(crate) fn read_head(stream: &mut impl Read) -> io::Result<Option<(String, Vec<u8>)>> {
    let mut data = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Ok(None);
        }
        data.extend_from_slice(&chunk[..read]);
        if let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            let rest = data.split_off(end + 4);
            return Ok(String::from_utf8(data).ok().map(|head| (head, rest)));
        }
        if data.len() > HEAD_LIMIT {
            return Ok(None);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Request {
    pub host: String,
    pub port: u16,
    /// The rewritten head for a plain HTTP request. `None` asks for a tunnel.
    pub forward: Option<String>,
}

impl Request {
    pub(crate) fn parse(head: &str) -> Option<Self> {
        let mut lines = head.split("\r\n");
        let mut parts = lines.next()?.split(' ');
        let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() || !version.starts_with("HTTP/1.") {
            return None;
        }
        if method.eq_ignore_ascii_case("CONNECT") {
            let (host, port) = split_authority(target, None)?;
            return Some(Self {
                host,
                port,
                forward: None,
            });
        }

        let location = target
            .get(..7)
            .filter(|scheme| scheme.eq_ignore_ascii_case("http://"))
            .map(|_| &target[7..])?;
        let (authority, rest) = location.split_at(location.find(['/', '?']).unwrap_or(location.len()));
        let (host, port) = split_authority(authority, Some(80))?;
        let path = if rest.starts_with('/') {
            rest.to_owned()
        } else {
            format!("/{rest}")
        };
        let mut forward = format!("{method} {path} {version}\r\n");
        for line in lines.take_while(|line| !line.is_empty()) {
            let name = line.split(':').next().unwrap_or_default().trim();
            // One request per connection keeps the relay free of HTTP framing rules.
            if !["proxy-connection", "proxy-authorization", "connection", "keep-alive"]
                .iter()
                .any(|hop| name.eq_ignore_ascii_case(hop))
            {
                forward.push_str(line);
                forward.push_str("\r\n");
            }
        }
        forward.push_str("Connection: close\r\n\r\n");
        Some(Self {
            host,
            port,
            forward: Some(forward),
        })
    }
}

fn split_authority(authority: &str, default_port: Option<u16>) -> Option<(String, u16)> {
    let authority = authority.rsplit('@').next()?;
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        (host, after.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    let port = match port {
        Some(port) => port.parse().ok()?,
        None => default_port?,
    };
    (!host.is_empty() && port != 0).then(|| (host.to_owned(), port))
}

#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    /// The host is not on the public internet, or is this machine.
    Target,
    /// A port other than 443 and 80.
    Port,
    Unreachable,
}

/// Resolves the host once and connects to a checked address. The address that answered is checked
/// again, so nothing after the check can lead elsewhere.
fn connect(host: &str, port: u16, policy: &Policy) -> Result<TcpStream, Refusal> {
    if !policy.any_target && !PORTS.contains(&port) {
        return Err(Refusal::Port);
    }
    let addresses = (policy.resolve)(host, port).map_err(|_| Refusal::Unreachable)?;
    if addresses.is_empty() {
        return Err(Refusal::Unreachable);
    }
    let own = (policy.own)();
    let checked: Vec<SocketAddr> = addresses.into_iter().filter(|address| policy.allows(address.ip(), &own)).collect();
    if checked.is_empty() {
        return Err(Refusal::Target);
    }
    for address in &checked {
        let Ok(stream) = TcpStream::connect_timeout(address, CONNECT_TIMEOUT) else { continue };
        let answered = stream.peer_addr().map(|peer| peer.ip().to_canonical());
        if answered.is_ok_and(|ip| checked.iter().any(|address| address.ip().to_canonical() == ip) && policy.allows(ip, &own)) {
            return Ok(stream);
        }
        let _ = stream.shutdown(Shutdown::Both);
        return Err(Refusal::Target);
    }
    Err(Refusal::Unreachable)
}

fn tunnel(client: Conn, upstream: TcpStream, shared: &Shared) -> io::Result<()> {
    let Some(id) = shared.list(&Conn::Tcp(upstream.try_clone()?)) else {
        client.shutdown(Shutdown::Both);
        return Ok(());
    };
    let _listed = Listed { shared, id };

    let (mut client_reader, mut upstream_writer) = (client.try_clone()?, upstream.try_clone()?);
    let upload = thread::spawn(move || {
        let _ = io::copy(&mut client_reader, &mut upstream_writer);
        let _ = upstream_writer.shutdown(Shutdown::Write);
    });
    let (mut upstream_reader, mut client_writer) = (upstream, client);
    let _ = io::copy(&mut upstream_reader, &mut client_writer);
    // The origin is done, so a client that keeps its side open must not hold the relay.
    client_writer.shutdown(Shutdown::Both);
    let _ = upload.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// How a connection of this Mac shows in the log and the list of computers.
    const THIS_MAC: &str = "127.0.0.1";

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    /// Accepts one connection, returns what it received, and answers with `reply`.
    fn upstream(reply: &'static [u8], expected: usize) -> (u16, JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut received = vec![0; expected];
            stream.read_exact(&mut received).unwrap();
            stream.write_all(reply).unwrap();
            received
        });
        (port, handle)
    }

    fn client(server: &Server) -> TcpStream {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port())).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
    }

    #[test]
    fn only_public_internet_addresses_are_targets() {
        for refused in [
            "0.0.0.0", "0.1.2.3", "10.0.0.7", "100.64.0.1", "100.127.255.254", "127.0.0.1", "127.8.8.8", "169.254.10.1",
            "172.16.0.1", "172.31.255.255", "192.0.0.8", "192.0.2.1", "192.168.1.33", "198.18.0.1", "198.19.255.1",
            "198.51.100.7", "203.0.113.9", "224.0.0.251", "239.255.255.250", "240.0.0.1", "255.255.255.255",
            "::", "::1", "::127.0.0.1", "::ffff:10.0.0.1", "::ffff:127.0.0.1", "fc00::1", "fd12:3456::1", "fe80::1",
            "fec0::1", "ff02::fb", "2001:db8::1", "2001:0:4136:e378::1", "100::1", "64:ff9b::a00:1", "64:ff9b:1::1",
            "2002:c0a8:0101::1", "2002:7f00:0001::1",
        ] {
            assert!(!public_target(ip(refused)), "{refused}");
        }
        for allowed in [
            "1.1.1.1", "8.8.8.8", "100.63.255.255", "100.128.0.1", "172.15.255.255", "172.32.0.1", "160.79.104.10",
            "192.0.1.1", "198.17.0.1", "223.255.255.254", "::ffff:1.1.1.1", "2606:4700::6810:84e5", "2a00:1450::1",
            "64:ff9b::808:808", "2002:0808:0808::1",
        ] {
            assert!(public_target(ip(allowed)), "{allowed}");
        }
    }

    /// A policy that answers `answers` for every name, and counts how often it was asked.
    fn resolving(answers: Vec<&'static str>, own: Vec<&'static str>) -> (Policy, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        let counted = asked.clone();
        let policy = Policy {
            resolve: Box::new(move |_, port| {
                counted.fetch_add(1, Ordering::SeqCst);
                Ok(answers.iter().map(|address| SocketAddr::new(address.parse().unwrap(), port)).collect())
            }),
            own: Box::new(move || own.iter().map(|address| address.parse().unwrap()).collect()),
            any_target: false,
        };
        (policy, asked)
    }

    #[test]
    fn a_name_that_resolves_to_this_network_or_this_mac_is_refused_and_only_ports_443_and_80_are_reached() {
        let (policy, asked) = resolving(vec!["10.0.0.1"], vec![]);
        assert_eq!(connect("rebind.example", 443, &policy).err(), Some(Refusal::Target));
        // A public address of this Mac's own interfaces is refused too.
        let (policy, _) = resolving(vec!["203.0.114.7"], vec!["203.0.114.7"]);
        assert_eq!(connect("me.example", 443, &policy).err(), Some(Refusal::Target));
        // Each port other than 443 and 80 is refused before any name is resolved.
        let (policy, asked_port) = resolving(vec!["1.1.1.1"], vec![]);
        for port in [22, 25, 8080, 8443, 5900, 1] {
            assert_eq!(connect("example.com", port, &policy).err(), Some(Refusal::Port), "{port}");
        }
        assert_eq!(asked_port.load(Ordering::SeqCst), 0);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_name_is_resolved_once_and_only_its_checked_addresses_are_tried() {
        // Every address of the one answer is checked before any is tried, and the name is not asked
        // again, so a second answer that points at this network can never be used.
        let (policy, asked) = resolving(vec!["192.168.1.1", "127.0.0.1", "169.254.169.254"], vec![]);
        assert_eq!(connect("rebind.example", 443, &policy).err(), Some(Refusal::Target));
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        let empty = Policy { resolve: Box::new(|_, _| Ok(Vec::new())), ..Policy::internet() };
        assert_eq!(connect("nothing.example", 443, &empty).err(), Some(Refusal::Unreachable));
    }

    #[test]
    fn the_pass_through_listens_on_loopback_only() {
        let server = Server::start(0).unwrap();
        let port = server.port();
        for address in interfaces::own_addresses() {
            if address.is_loopback() || matches!(address, IpAddr::V6(v6) if v6.segments()[0] & 0xffc0 == 0xfe80) {
                continue;
            }
            let reached = TcpStream::connect_timeout(&SocketAddr::new(address, port), Duration::from_millis(500));
            assert!(reached.is_err(), "the Pass-through answered on {address}");
        }
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok());
    }

    #[test]
    fn the_log_keeps_only_the_newest_requests() {
        let shared = Shared::new(Policy::internet());
        for index in 0..LOG_LIMIT + 5 {
            shared.record("Studio", &format!("host-{index}:443"), "ok");
        }
        let log = shared.log.lock().unwrap();
        assert_eq!(log.len(), LOG_LIMIT);
        assert_eq!(log.front().unwrap().target, format!("host-{}:443", LOG_LIMIT + 4));
        assert_eq!(log.back().unwrap().target, "host-5:443");
    }

    #[test]
    fn connect_requests_ask_for_a_tunnel() {
        assert_eq!(
            Request::parse("CONNECT api.example.com:443 HTTP/1.1\r\nHost: api.example.com:443\r\n\r\n"),
            Some(Request {
                host: "api.example.com".into(),
                port: 443,
                forward: None
            })
        );
        assert_eq!(
            Request::parse("CONNECT [2001:db8::1]:443 HTTP/1.1\r\n\r\n").map(|request| request.host),
            Some("2001:db8::1".into())
        );
        assert_eq!(Request::parse("CONNECT example.com HTTP/1.1\r\n\r\n"), None);
    }

    #[test]
    fn plain_requests_are_rewritten_for_the_origin() {
        let request = Request::parse(
            "GET http://example.com:8080/a?b=1 HTTP/1.1\r\nHost: example.com:8080\r\nProxy-Connection: keep-alive\r\nProxy-Authorization: Basic x\r\nAccept: */*\r\n\r\n",
        )
        .unwrap();
        assert_eq!((request.host.as_str(), request.port), ("example.com", 8080));
        assert_eq!(
            request.forward.as_deref(),
            Some("GET /a?b=1 HTTP/1.1\r\nHost: example.com:8080\r\nAccept: */*\r\nConnection: close\r\n\r\n")
        );
        assert_eq!(
            Request::parse("GET http://example.com HTTP/1.1\r\n\r\n").and_then(|request| request.forward),
            Some("GET / HTTP/1.1\r\nConnection: close\r\n\r\n".into())
        );
        assert_eq!(Request::parse("GET /local HTTP/1.1\r\n\r\n"), None);
        assert_eq!(Request::parse("GET https://example.com/ HTTP/1.1\r\n\r\n"), None);
    }

    #[test]
    fn a_tunnel_carries_bytes_both_ways_and_reports_its_peer() {
        let (port, origin) = upstream(b"pong", 4);
        let server = Server::start_with(0, Policy::any_target()).unwrap();
        let mut stream = client(&server);
        stream
            .write_all(format!("CONNECT 127.0.0.1:{port} HTTP/1.1\r\n\r\n").as_bytes())
            .unwrap();
        let mut established = [0; 39];
        stream.read_exact(&mut established).unwrap();
        assert_eq!(&established, b"HTTP/1.1 200 Connection Established\r\n\r\n");

        stream.write_all(b"ping").unwrap();
        let mut reply = [0; 4];
        stream.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"pong");
        assert_eq!(origin.join().unwrap(), b"ping");

        let log = server.log();
        assert_eq!(log.len(), 1);
        assert_eq!(
            (log[0].peer.as_str(), log[0].target.as_str(), log[0].outcome),
            (THIS_MAC, format!("127.0.0.1:{port}").as_str(), "ok")
        );

        let peers = server.peers();
        assert_eq!(peers.len(), 1);
        assert_eq!((peers[0].address.as_str(), peers[0].device), (THIS_MAC, false));
    }

    #[test]
    fn a_plain_request_reaches_the_origin_in_origin_form() {
        let expected = "GET /status HTTP/1.1\r\nHost: origin\r\nConnection: close\r\n\r\n";
        let (port, origin) = upstream(b"HTTP/1.1 204 No Content\r\n\r\n", expected.len());
        let server = Server::start_with(0, Policy::any_target()).unwrap();
        let mut stream = client(&server);
        stream
            .write_all(
                format!("GET http://127.0.0.1:{port}/status HTTP/1.1\r\nHost: origin\r\n\r\n")
                    .as_bytes(),
            )
            .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert_eq!(reply, "HTTP/1.1 204 No Content\r\n\r\n");
        assert_eq!(origin.join().unwrap(), expected.as_bytes());
    }

    #[test]
    fn this_machine_is_not_a_target_and_stopping_closes_open_tunnels() {
        let server = Server::start(0).unwrap();
        let mut stream = client(&server);
        stream
            .write_all(b"CONNECT 127.0.0.1:443 HTTP/1.1\r\n\r\n")
            .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 403 Forbidden"));
        assert_eq!(server.log()[0].outcome, "blocked");

        let origin = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = origin.local_addr().unwrap().port();
        let server = Server::start_with(0, Policy::any_target()).unwrap();
        let mut stream = client(&server);
        stream
            .write_all(format!("CONNECT 127.0.0.1:{port} HTTP/1.1\r\n\r\n").as_bytes())
            .unwrap();
        let mut established = [0; 39];
        stream.read_exact(&mut established).unwrap();
        let (held, _) = origin.accept().unwrap();
        drop(server);
        assert_eq!(stream.read(&mut [0; 1]).unwrap(), 0);
        drop(held);
    }

    #[test]
    fn a_stream_of_a_device_is_served_like_a_local_connection_and_ends_when_the_server_stops() {
        use std::os::unix::net::UnixStream;
        let origin = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = origin.local_addr().unwrap().port();
        let server = Server::start_with(0, Policy::any_target()).unwrap();
        let streams = server.streams();
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        ours.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let serving = thread::spawn(move || streams.serve("0123456789abcdef0123456789abcdef", Some("Laptop".into()), crate::platform::Duplex::new(theirs)));
        ours.write_all(format!("CONNECT 127.0.0.1:{port} HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
        let mut established = [0; 39];
        ours.read_exact(&mut established).unwrap();
        let (mut held, _) = origin.accept().unwrap();
        ours.write_all(b"ping").unwrap();
        let mut received = [0; 4];
        held.read_exact(&mut received).unwrap();
        held.write_all(b"pong").unwrap();
        ours.read_exact(&mut received).unwrap();
        assert_eq!(&received, b"pong");
        let peers = server.peers();
        assert_eq!((peers[0].name.as_deref(), peers[0].device, peers[0].connections), (Some("Laptop"), true, 1));
        assert_eq!(server.log()[0].peer, "Laptop");
        // Turning the Pass-through off ends the stream of the other device too.
        drop(server);
        assert_eq!(ours.read(&mut [0; 1]).unwrap(), 0);
        assert_eq!(serving.join().unwrap(), None);
    }

    #[test]
    fn a_refused_target_of_a_stream_answers_its_code_for_the_security_log() {
        use std::os::unix::net::UnixStream;
        let server = Server::start(0).unwrap();
        for (head, code) in [
            ("CONNECT 10.0.0.1:443 HTTP/1.1\r\n\r\n", "targetBlocked"),
            ("CONNECT 127.0.0.1:443 HTTP/1.1\r\n\r\n", "targetBlocked"),
            ("CONNECT example.com:22 HTTP/1.1\r\n\r\n", "portBlocked"),
            ("GET http://192.168.1.1/ HTTP/1.1\r\n\r\n", "targetBlocked"),
        ] {
            let (mut ours, theirs) = UnixStream::pair().unwrap();
            ours.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let streams = server.streams();
            let serving = thread::spawn(move || streams.serve("0123456789abcdef0123456789abcdef", None, crate::platform::Duplex::new(theirs)));
            ours.write_all(head.as_bytes()).unwrap();
            let mut reply = String::new();
            let _ = ours.read_to_string(&mut reply);
            assert!(reply.starts_with("HTTP/1.1 403"), "{head}: {reply}");
            assert_eq!(serving.join().unwrap(), Some(code), "{head}");
        }
        // A stopped server serves no stream at all.
        let streams = server.streams();
        drop(server);
        assert!(!streams.is_running());
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        ours.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(streams.serve("0123456789abcdef0123456789abcdef", None, crate::platform::Duplex::new(theirs)), None);
        assert_eq!(ours.read(&mut [0; 1]).unwrap(), 0);
    }
}
