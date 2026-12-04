//! The gateway of one provider server: a small HTTP server on `127.0.0.1` that the CLIs on this
//! Mac use instead of the provider. It runs on standard threads, one per connection.
//!
//! Rules, each with a test below:
//! - It listens on `127.0.0.1` only. It refuses any request with an `Origin` header and any `Host`
//!   other than `127.0.0.1:<port>` or `localhost:<port>`, so a web page cannot reach it (CSRF, DNS
//!   rebinding).
//! - It forwards a fixed set of paths, by prefix:
//!   `POST /anthropic/v1/messages`, `POST /anthropic/v1/messages/count_tokens` and
//!   `GET /anthropic/v1/models` go to the Anthropic address of the server, after its base;
//!   `POST /openai/v1/responses` and `GET /openai/v1/models` go to its Responses address as
//!   `/responses` and `/models`. Claude Code uses `http://127.0.0.1:<port>/anthropic` as its base
//!   and Codex `http://127.0.0.1:<port>/openai/v1`. Every other path gets 404, so a token never
//!   reaches the files, billing, or key endpoints of a provider.
//! - A request carries the token of a launch as `Authorization: Bearer` or `x-api-key`. A wrong or
//!   ended token gets 403 with a `permission_error`: Claude Code stops at a 403 and retries a 401
//!   for minutes.
//! - It removes the caller's `Authorization` and `x-api-key`, adds the real key, forwards a few
//!   headers (`anthropic-version` and `anthropic-beta` among them) and the body unchanged, and
//!   streams the answer back as it arrives.
//! - It follows no redirect, and its log holds the method, path, status, and sizes only. Never a
//!   header or a body.
//!
//! The same rules serve a paired device that streams a request here over SSH (`serve_device`).
//! There the SSH key and the providers grant of that device stand for the token, which the device
//! never has, and no `Host` is checked, because no browser can reach that path. A gateway of a
//! launch on this Mac that uses a provider server of another device relays its requests there
//! (`super::relay`).

use super::{
    keys::Secret,
    sessions::{Grant, Sessions},
    settings::KeyHeader,
    upstream,
};
use crate::platform::Duplex;
use reqwest::blocking::Client;
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex, RwLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(super) const HEAD_LIMIT: usize = 64 * 1024;
pub(super) const HEAD_TIMEOUT: Duration = Duration::from_secs(30);
/// Anthropic accepts requests up to 32 MB, images included.
pub const BODY_LIMIT: usize = 32 * 1024 * 1024;
const MAX_CONNECTIONS: usize = 64;
const LOG_LIMIT: usize = 200;

/// The caller headers that reach the provider. Everything else stays here.
pub(super) const FORWARDED: [&str; 7] = [
    "content-type",
    "accept",
    "anthropic-version",
    "anthropic-beta",
    "openai-beta",
    "user-agent",
    "idempotency-key",
];

/// Response headers that belong to one HTTP connection, or that a provider has no reason to set here.
const DROPPED: [&str; 10] = [
    "connection",
    "keep-alive",
    "transfer-encoding",
    "content-length",
    "proxy-connection",
    "proxy-authenticate",
    "te",
    "trailer",
    "upgrade",
    "set-cookie",
];

pub const SESSION_ENDED: &str = "This Lazy Worker session ended. Open it again from Lazy Worker.";

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: u64,
    /// Seconds since the Unix epoch.
    pub time: u64,
    pub server: String,
    pub launch: Option<String>,
    /// The paired device whose stream sent the request, for a request that came over SSH.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    pub method: String,
    /// One of the forwarded paths, or `other`. Never the query.
    pub path: String,
    pub status: u16,
    pub bytes_in: u64,
    pub bytes_out: u64,
}

/// The requests of every gateway, newest first, in memory only.
#[derive(Default)]
pub struct Log {
    entries: Mutex<VecDeque<LogEntry>>,
    next: AtomicU64,
}

impl Log {
    pub(super) fn record(&self, mut entry: LogEntry) {
        entry.id = self.next.fetch_add(1, Ordering::Relaxed);
        entry.time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        if let Ok(mut entries) = self.entries.lock() {
            if entries.len() == LOG_LIMIT {
                entries.pop_back();
            }
            entries.push_front(entry);
        }
    }

    pub fn list(&self) -> Vec<LogEntry> {
        self.entries
            .lock()
            .map(|entries| entries.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear(&self, server: &str) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.retain(|entry| entry.server != server);
        }
    }
}

/// Where the gateway sends the requests of one server, and with which key.
#[derive(Clone, Debug)]
pub struct Config {
    pub server: String,
    pub anthropic_url: Option<String>,
    pub responses_url: Option<String>,
    pub key_header: KeyHeader,
    pub headers: Vec<(String, String)>,
    pub key: Option<Secret>,
}

/// A connection that the gateway serves: a TCP connection of a client on this Mac, or the app
/// socket connection of a stream from a paired device.
pub(super) trait Conn: Read + Write {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    fn shutdown_write(&self) -> io::Result<()>;
}

impl Conn for TcpStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }

    fn shutdown_write(&self) -> io::Result<()> {
        self.shutdown(Shutdown::Write)
    }
}

impl Conn for Duplex {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        Duplex::set_read_timeout(self, timeout)
    }

    fn shutdown_write(&self) -> io::Result<()> {
        self.shutdown(Shutdown::Write)
    }
}

/// The HTTP clients to providers, one for each Pass-through proxy, built once.
#[derive(Default)]
pub struct Upstreams(Mutex<HashMap<Option<String>, Client>>);

impl Upstreams {
    fn get(&self, proxy: Option<&str>) -> Result<Client, &'static str> {
        let mut clients = self.0.lock().map_err(|_| "providerClientFailed")?;
        let key = proxy.map(str::to_owned);
        if let Some(client) = clients.get(&key) {
            return Ok(client.clone());
        }
        let client = upstream::client(proxy, upstream::STREAM_TIMEOUT)?;
        clients.insert(key, client.clone());
        Ok(client)
    }
}

/// Who sent a request, and so what stands for the token.
enum Caller<'a> {
    /// A client on this Mac, with the token of its launch, at the gateway on this port.
    Launch { port: u16, sessions: &'a Sessions },
    /// A paired device, over SSH, whose providers grant the app socket checked before.
    Device { peer: &'a str },
}

pub(super) struct Shared {
    stop: AtomicBool,
    port: u16,
    config: RwLock<Config>,
    pub(super) sessions: Arc<Sessions>,
    log: Arc<Log>,
    upstreams: Upstreams,
    open: Mutex<HashMap<u64, TcpStream>>,
    next_open: AtomicU64,
    connections: AtomicUsize,
    /// For the gateway of a launch that uses a provider server of another device: where it relays.
    relay: Option<super::relay::Relay>,
}

impl Shared {
    pub(super) fn port(&self) -> u16 {
        self.port
    }

    pub(super) fn config(&self) -> Option<Config> {
        self.config.read().ok().map(|config| config.clone())
    }
}

pub struct Gateway {
    shared: Arc<Shared>,
    listener: Option<JoinHandle<()>>,
    /// When it started listening, for the time a server has been on.
    started_at: std::time::Instant,
}

impl Gateway {
    /// Binds `127.0.0.1:<port>` first, so the address exists before anyone is told about it.
    /// Port 0 takes a free port, for a gateway that lives for one launch.
    pub fn start(port: u16, config: Config, sessions: Arc<Sessions>, log: Arc<Log>) -> Result<Self, &'static str> {
        Self::start_with(port, config, sessions, log, None)
    }

    /// A gateway of one launch on a free port that relays each request to a provider server of a
    /// paired device. `config.server` names the sessions it accepts, and it holds no address or key.
    pub fn start_relay(config: Config, sessions: Arc<Sessions>, log: Arc<Log>, relay: super::relay::Relay) -> Result<Self, &'static str> {
        Self::start_with(0, config, sessions, log, Some(relay))
    }

    fn start_with(
        port: u16,
        config: Config,
        sessions: Arc<Sessions>,
        log: Arc<Log>,
        relay: Option<super::relay::Relay>,
    ) -> Result<Self, &'static str> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|error| match error.kind() {
            io::ErrorKind::AddrInUse => "providerPortInUse",
            _ => "providerStartFailed",
        })?;
        let port = listener.local_addr().map_err(|_| "providerStartFailed")?.port();
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            port,
            config: RwLock::new(config),
            sessions,
            log,
            upstreams: Upstreams::default(),
            open: Mutex::new(HashMap::new()),
            next_open: AtomicU64::new(0),
            connections: AtomicUsize::new(0),
            relay,
        });
        let accepting = shared.clone();
        let listener = thread::spawn(move || accept(listener, accepting));
        Ok(Self { shared, listener: Some(listener), started_at: std::time::Instant::now() })
    }

    /// The whole seconds since it started.
    pub fn elapsed_seconds(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    pub fn port(&self) -> u16 {
        self.shared.port
    }

    pub fn server(&self) -> String {
        self.shared.config.read().map(|config| config.server.clone()).unwrap_or_default()
    }

    pub fn is_running(&self) -> bool {
        self.listener.as_ref().is_some_and(|listener| !listener.is_finished())
    }

    /// New addresses, headers, or key for the next requests. A running request keeps what it had.
    pub fn set_config(&self, config: Config) {
        if let Ok(mut current) = self.shared.config.write() {
            *current = config;
        }
    }

    pub fn set_key(&self, key: Option<Secret>) {
        if let Ok(mut current) = self.shared.config.write() {
            current.key = key;
        }
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        // The listener blocks in `accept`. A connection of our own wakes it to see the stop.
        let _ = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, self.shared.port).into(), Duration::from_secs(1));
        if let Ok(open) = self.shared.open.lock() {
            for stream in open.values() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
        if let Some(relay) = &self.shared.relay {
            relay.close_all();
        }
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

fn accept(listener: TcpListener, shared: Arc<Shared>) {
    for stream in listener.incoming() {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        let Ok(stream) = stream else {
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        let shared = shared.clone();
        thread::spawn(move || {
            let _ = connection(stream, &shared);
        });
    }
}

/// Keeps one connection in the list that a stop closes, and counts it.
struct Open<'a> {
    shared: &'a Shared,
    id: u64,
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.shared.connections.fetch_sub(1, Ordering::SeqCst);
        if let Ok(mut open) = self.shared.open.lock() {
            open.remove(&self.id);
        }
    }
}

fn connection(mut stream: TcpStream, shared: &Shared) -> io::Result<()> {
    let count = shared.connections.fetch_add(1, Ordering::SeqCst) + 1;
    let id = shared.next_open.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut open) = shared.open.lock() {
        open.insert(id, stream.try_clone()?);
    }
    let _open = Open { shared, id };
    if shared.stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    if count > MAX_CONNECTIONS {
        return reply(&mut stream, 503, "overloaded_error", "Lazy Worker has too many open requests.");
    }
    stream.set_nonblocking(false)?;
    let Some(config) = shared.config() else { return Ok(()) };
    let mut entry = LogEntry::new(&config.server);
    let result = match &shared.relay {
        Some(relay) => super::relay::relay(&mut stream, shared, relay, id, &mut entry),
        None => serve(
            &mut stream,
            &config,
            Caller::Launch { port: shared.port, sessions: &shared.sessions },
            &shared.upstreams,
            &mut entry,
        ),
    };
    if !entry.method.is_empty() || entry.status != 0 {
        shared.log.record(entry);
    }
    result
}

impl LogEntry {
    pub(super) fn new(server: &str) -> Self {
        Self {
            id: 0,
            time: 0,
            server: server.to_owned(),
            launch: None,
            device: None,
            method: String::new(),
            path: "other".into(),
            status: 0,
            bytes_in: 0,
            bytes_out: 0,
        }
    }
}

/// Serves one request that a paired device streamed here over SSH, on its app socket connection,
/// with the rules of every gateway. The app socket checked the device and its grant for this
/// server before. The request is in the log with the device, never with its headers or body.
pub fn serve_device(mut stream: Duplex, config: &Config, peer: &str, upstreams: &Upstreams, log: &Log) {
    let mut entry = LogEntry::new(&config.server);
    entry.device = Some(peer.to_owned());
    let _ = serve(&mut stream, config, Caller::Device { peer }, upstreams, &mut entry);
    if !entry.method.is_empty() || entry.status != 0 {
        log.record(entry);
    }
}

/// Answers with a JSON error in the shape both Anthropic and OpenAI clients read: `error.message`.
pub(super) fn reply(stream: &mut impl Write, status: u16, kind: &str, message: &str) -> io::Result<()> {
    let body = serde_json::json!({ "type": "error", "error": { "type": kind, "message": message } }).to_string();
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reason(status),
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

fn reason(status: u16) -> &'static str {
    reqwest::StatusCode::from_u16(status)
        .ok()
        .and_then(|status| status.canonical_reason())
        .unwrap_or("Unknown")
}

pub(super) struct Head {
    pub method: String,
    pub path: String,
    pub query: Option<String>,
    pub headers: Vec<(String, String)>,
}

impl Head {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.split("\r\n");
        let mut parts = lines.next()?.split(' ');
        let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() || version != "HTTP/1.1" && version != "HTTP/1.0" || !target.starts_with('/') {
            return None;
        }
        let (path, query) = match target.split_once('?') {
            Some((path, query)) => (path, Some(query.to_owned())),
            None => (target, None),
        };
        let mut headers = Vec::new();
        for line in lines.take_while(|line| !line.is_empty()) {
            let (name, value) = line.split_once(':')?;
            if name.is_empty() || name.bytes().any(|byte| byte.is_ascii_whitespace()) {
                return None;
            }
            headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
        }
        Some(Self { method: method.to_owned(), path: path.to_owned(), query, headers })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    Anthropic,
    Responses,
}

/// The paths the gateway forwards, and where each one goes after the base of its side.
pub(super) fn route(method: &str, path: &str) -> Option<(Side, &'static str, &'static str)> {
    Some(match (method, path) {
        ("POST", "/anthropic/v1/messages") => (Side::Anthropic, "/anthropic/v1/messages", "/v1/messages"),
        ("POST", "/anthropic/v1/messages/count_tokens") => {
            (Side::Anthropic, "/anthropic/v1/messages/count_tokens", "/v1/messages/count_tokens")
        }
        ("GET", "/anthropic/v1/models") => (Side::Anthropic, "/anthropic/v1/models", "/v1/models"),
        ("POST", "/openai/v1/responses") => (Side::Responses, "/openai/v1/responses", "/responses"),
        ("GET", "/openai/v1/models") => (Side::Responses, "/openai/v1/models", "/models"),
        _ => return None,
    })
}

pub(super) fn host_allowed(host: Option<&str>, port: u16) -> bool {
    host.is_some_and(|host| {
        host == format!("127.0.0.1:{port}") || host.eq_ignore_ascii_case(&format!("localhost:{port}"))
    })
}

pub(super) fn token(head: &Head) -> Option<&str> {
    if let Some(value) = head.header("authorization") {
        let (scheme, token) = value.split_once(' ')?;
        return scheme.eq_ignore_ascii_case("bearer").then(|| token.trim());
    }
    head.header("x-api-key")
}

pub(super) fn read_head(stream: &mut impl Read) -> io::Result<Option<(String, Vec<u8>)>> {
    let mut data = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Ok(None);
        }
        data.extend_from_slice(&chunk[..read]);
        if let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            let rest = data.split_off(end + 4);
            data.truncate(end + 2);
            return Ok(String::from_utf8(data).ok().map(|head| (head, rest)));
        }
        if data.len() > HEAD_LIMIT {
            return Ok(None);
        }
    }
}

enum BodyError {
    TooLarge,
    Invalid,
    Io,
}

/// Reads the body by its `Content-Length`, or decodes a chunked one. Never more than the limit.
fn read_body(stream: &mut impl Read, head: &Head, mut rest: Vec<u8>, limit: usize) -> Result<Vec<u8>, BodyError> {
    let chunked = head
        .header("transfer-encoding")
        .is_some_and(|value| value.eq_ignore_ascii_case("chunked"));
    if chunked {
        return read_chunked(stream, rest, limit);
    }
    let length = match head.header("content-length") {
        Some(value) => value.parse::<usize>().map_err(|_| BodyError::Invalid)?,
        None => 0,
    };
    if length > limit {
        return Err(BodyError::TooLarge);
    }
    if rest.len() > length {
        rest.truncate(length);
    }
    let missing = length - rest.len();
    let mut more = vec![0; missing];
    stream.read_exact(&mut more).map_err(|_| BodyError::Io)?;
    rest.extend_from_slice(&more);
    Ok(rest)
}

fn read_chunked(stream: &mut impl Read, mut data: Vec<u8>, limit: usize) -> Result<Vec<u8>, BodyError> {
    let mut body = Vec::new();
    let mut at = 0;
    let mut fill = |data: &mut Vec<u8>| -> Result<(), BodyError> {
        let mut chunk = [0; 8192];
        let read = stream.read(&mut chunk).map_err(|_| BodyError::Io)?;
        if read == 0 {
            return Err(BodyError::Invalid);
        }
        data.extend_from_slice(&chunk[..read]);
        Ok(())
    };
    loop {
        let line_end = loop {
            if let Some(end) = data[at..].windows(2).position(|window| window == b"\r\n") {
                break at + end;
            }
            if data.len() - at > 1024 {
                return Err(BodyError::Invalid);
            }
            fill(&mut data)?;
        };
        let size_text = std::str::from_utf8(&data[at..line_end]).map_err(|_| BodyError::Invalid)?;
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| BodyError::Invalid)?;
        at = line_end + 2;
        if size == 0 {
            return Ok(body);
        }
        if body.len() + size > limit {
            return Err(BodyError::TooLarge);
        }
        while data.len() < at + size + 2 {
            fill(&mut data)?;
        }
        body.extend_from_slice(&data[at..at + size]);
        at += size + 2;
    }
}

fn serve<C: Conn>(stream: &mut C, config: &Config, caller: Caller<'_>, upstreams: &Upstreams, entry: &mut LogEntry) -> io::Result<()> {
    stream.set_read_timeout(Some(HEAD_TIMEOUT))?;
    let Some((text, rest)) = read_head(stream)? else {
        entry.status = 400;
        return reply(stream, 400, "invalid_request_error", "Lazy Worker could not read the request.");
    };
    let Some(head) = Head::parse(&text) else {
        entry.status = 400;
        return reply(stream, 400, "invalid_request_error", "Lazy Worker could not read the request.");
    };
    entry.method = head.method.chars().take(10).collect();

    // A browser sends `Origin`. On this Mac a foreign `Host` is DNS rebinding. A device stream comes
    // from no browser, but a request with `Origin` is refused there too.
    let host_ok = match caller {
        Caller::Launch { port, .. } => host_allowed(head.header("host"), port),
        Caller::Device { .. } => true,
    };
    if head.header("origin").is_some() || !host_ok {
        entry.status = 403;
        return reply(stream, 403, "permission_error", "Lazy Worker accepts requests from apps on this Mac only.");
    }
    let Some((side, path, upstream_path)) = route(&head.method, &head.path) else {
        entry.status = 404;
        return reply(stream, 404, "not_found_error", "Lazy Worker does not forward this request.");
    };
    entry.path = path.into();
    let base = match side {
        Side::Anthropic => config.anthropic_url.clone(),
        Side::Responses => config.responses_url.clone(),
    };
    let Some(base) = base else {
        entry.status = 404;
        return reply(stream, 404, "not_found_error", "This provider has no address for this request.");
    };
    let grant: Option<Grant> = match caller {
        Caller::Launch { sessions, .. } => token(&head).and_then(|token| sessions.check(&config.server, token)),
        // The device leaves from this Mac, straight to the provider.
        Caller::Device { peer } => Some(Grant { launch: format!("device-{peer}"), proxy: None }),
    };
    let Some(grant) = grant else {
        entry.status = 403;
        return reply(stream, 403, "permission_error", SESSION_ENDED);
    };
    if matches!(caller, Caller::Launch { .. }) {
        entry.launch = Some(grant.launch.clone());
    }

    if head.header("expect").is_some_and(|value| value.eq_ignore_ascii_case("100-continue")) {
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    let body = match read_body(stream, &head, rest, BODY_LIMIT) {
        Ok(body) => body,
        Err(BodyError::TooLarge) => {
            entry.status = 413;
            return reply(stream, 413, "request_too_large", "The request is larger than Lazy Worker forwards.");
        }
        Err(BodyError::Invalid) => {
            entry.status = 400;
            return reply(stream, 400, "invalid_request_error", "Lazy Worker could not read the request.");
        }
        Err(BodyError::Io) => return Ok(()),
    };
    entry.bytes_in = body.len() as u64;
    stream.set_read_timeout(None)?;

    let unreachable = |stream: &mut C, entry: &mut LogEntry| {
        entry.status = 502;
        reply(stream, 502, "api_error", "Lazy Worker could not reach the provider.")
    };
    let Ok(url) = upstream::target(&base, upstream_path, head.query.as_deref()) else {
        return unreachable(stream, entry);
    };
    let Ok(client) = upstreams.get(grant.proxy.as_deref()) else {
        return unreachable(stream, entry);
    };
    let method = if head.method == "GET" { reqwest::Method::GET } else { reqwest::Method::POST };
    let mut request = client.request(method, url);
    for (name, value) in &head.headers {
        if FORWARDED.contains(&name.as_str()) {
            request = request.header(name.as_str(), value.as_str());
        }
    }
    for (name, value) in &config.headers {
        request = request.header(name.as_str(), value.as_str());
    }
    let style = match side {
        Side::Anthropic => config.key_header,
        Side::Responses => KeyHeader::Bearer,
    };
    let request = upstream::authorize(request, config.key.as_ref(), style).body(body);
    let mut response = match request.send() {
        Ok(response) => response,
        Err(error) if error.is_timeout() => {
            entry.status = 504;
            return reply(stream, 504, "timeout_error", "The provider took too long to answer.");
        }
        Err(_) => return unreachable(stream, entry),
    };
    let status = response.status();
    if status.is_redirection() {
        entry.status = 502;
        return reply(stream, 502, "api_error", "The provider answered with a redirect. Lazy Worker does not follow it.");
    }
    entry.status = status.as_u16();

    let mut head = format!("HTTP/1.1 {} {}\r\n", status.as_u16(), status.canonical_reason().unwrap_or("Unknown"));
    for (name, value) in response.headers() {
        if DROPPED.contains(&name.as_str()) {
            continue;
        }
        if let Ok(value) = value.to_str() {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    if let Some(length) = response.content_length() {
        head.push_str(&format!("Content-Length: {length}\r\n"));
    }
    // Without a length, the end of the connection ends the body, which streams as it comes.
    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes())?;

    let mut chunk = vec![0; 16 * 1024];
    loop {
        let read = match response.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        if stream.write_all(&chunk[..read]).is_err() {
            break;
        }
        entry.bytes_out += read as u64;
    }
    let _ = stream.flush();
    let _ = stream.shutdown_write();
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::providers::sessions::{new_token, Route, Session};
    use std::{sync::mpsc, time::Instant};

    /// A provider on this machine. Each connection runs `answer` with the raw request it read.
    pub struct Upstream {
        pub base: String,
        pub requests: Arc<Mutex<Vec<Vec<u8>>>>,
        pub connections: Arc<AtomicUsize>,
    }

    pub fn upstream(answer: impl Fn(&[u8], &mut TcpStream) + Send + Sync + 'static) -> Upstream {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(AtomicUsize::new(0));
        let (seen, count) = (requests.clone(), connections.clone());
        let answer = Arc::new(answer);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                count.fetch_add(1, Ordering::SeqCst);
                let (seen, answer) = (seen.clone(), answer.clone());
                thread::spawn(move || {
                    let mut data = Vec::new();
                    let mut chunk = [0; 8192];
                    let end = loop {
                        let Ok(read) = stream.read(&mut chunk) else { return };
                        if read == 0 {
                            return;
                        }
                        data.extend_from_slice(&chunk[..read]);
                        if let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") {
                            break end + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    while data.len() < end + length {
                        let Ok(read) = stream.read(&mut chunk) else { return };
                        if read == 0 {
                            break;
                        }
                        data.extend_from_slice(&chunk[..read]);
                    }
                    seen.lock().unwrap().push(data.clone());
                    answer(&data, &mut stream);
                });
            }
        });
        Upstream { base, requests, connections }
    }

    pub fn json_answer(body: &'static str) -> impl Fn(&[u8], &mut TcpStream) + Send + Sync + 'static {
        move |_, stream| {
            let _ = stream.write_all(
                format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                    .as_bytes(),
            );
        }
    }

    pub struct Running {
        pub gateway: Gateway,
        pub sessions: Arc<Sessions>,
        pub log: Arc<Log>,
        pub token: String,
    }

    pub fn running(anthropic: Option<&str>, responses: Option<&str>, style: KeyHeader) -> Running {
        let sessions = Arc::new(Sessions::default());
        let log = Arc::new(Log::default());
        let token = new_token();
        sessions.add(Session {
            launch: "launch-1".into(),
            server: "p-test".into(),
            token: token.clone(),
            route: Route::Saved,
            proxy: None,
            pid: None,
            created: Instant::now(),
            copy: None,
        });
        let config = Config {
            server: "p-test".into(),
            anthropic_url: anthropic.map(str::to_owned),
            responses_url: responses.map(str::to_owned),
            key_header: style,
            headers: vec![("x-workspace".into(), "ws-1".into())],
            key: Some(Secret::new(b"sk-real-provider-key".to_vec())),
        };
        let gateway = Gateway::start(0, config, sessions.clone(), log.clone()).unwrap();
        Running { gateway, sessions, log, token }
    }

    /// Sends raw text and reads the whole answer.
    pub fn send(port: u16, request: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }

    /// Checks that nothing serves `port` after its listener closed. A child that another test forks
    /// at that moment holds a copy of every descriptor until its exec, so the port may still take a
    /// connection for that instant, and it never answers: the exec closes the copy, which resets it.
    pub fn assert_unserved(port: u16) {
        let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else { return };
        // macOS refuses socket options on a connection that was reset already, which is that exec.
        if stream.set_read_timeout(Some(Duration::from_secs(2))).is_err() {
            return;
        }
        let _ = stream.write_all(format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").as_bytes());
        let mut answer = [0; 1];
        assert!(!matches!(stream.read(&mut answer), Ok(read) if read > 0), "port {port} still answers");
    }

    fn post(port: u16, path: &str, extra: &str, body: &str) -> String {
        send(
            port,
            &format!(
                "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        )
    }

    fn status(answer: &str) -> u16 {
        answer.split(' ').nth(1).and_then(|code| code.parse().ok()).unwrap_or(0)
    }

    #[test]
    fn it_listens_on_loopback_only() {
        let up = upstream(json_answer("{}"));
        let gateway = running(Some(&up.base), None, KeyHeader::Bearer);
        let port = gateway.gateway.port();
        // Another address of this Mac, when it has one, does not reach the gateway.
        let own = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|socket| {
                socket.connect("192.0.2.1:9")?;
                socket.local_addr()
            })
            .map(|address| address.ip())
            .ok()
            .filter(|address| !address.is_loopback() && !address.is_unspecified());
        if let Some(address) = own {
            assert!(TcpStream::connect_timeout(&(address, port).into(), Duration::from_secs(2)).is_err());
        }
        assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
        assert!(TcpStream::connect(("::1", port)).is_err());
    }

    #[test]
    fn browsers_and_foreign_hosts_are_refused_before_anything_else() {
        let up = upstream(json_answer("{}"));
        let gateway = running(Some(&up.base), None, KeyHeader::Bearer);
        let port = gateway.gateway.port();
        let auth = format!("Authorization: Bearer {}\r\n", gateway.token);
        let origin = post(port, "/anthropic/v1/messages", &format!("{auth}Origin: https://evil.example\r\n"), "{}");
        assert_eq!(status(&origin), 403);
        for host in ["evil.example", "127.0.0.1:1", "evil.example:{port}"] {
            let host = host.replace("{port}", &port.to_string());
            let answer = send(
                port,
                &format!("POST /anthropic/v1/messages HTTP/1.1\r\nHost: {host}\r\n{auth}Content-Length: 2\r\n\r\n{{}}"),
            );
            assert_eq!(status(&answer), 403, "{host}");
        }
        let no_host = send(port, &format!("POST /anthropic/v1/messages HTTP/1.1\r\n{auth}Content-Length: 2\r\n\r\n{{}}"));
        assert_eq!(status(&no_host), 403);
        let localhost = send(
            port,
            &format!("POST /anthropic/v1/messages HTTP/1.1\r\nHost: localhost:{port}\r\n{auth}Content-Length: 2\r\n\r\n{{}}"),
        );
        assert_eq!(status(&localhost), 200);
        assert_eq!(up.connections.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn only_the_listed_paths_are_forwarded() {
        let up = upstream(json_answer("{}"));
        let gateway = running(Some(&up.base), Some(&format!("{}/v1", up.base)), KeyHeader::Bearer);
        let port = gateway.gateway.port();
        let auth = format!("Authorization: Bearer {}\r\n", gateway.token);
        let get = |path: &str| send(port, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{auth}\r\n"));
        for path in ["/anthropic/v1/messages", "/anthropic/v1/messages/count_tokens", "/openai/v1/responses"] {
            assert_eq!(status(&post(port, path, &auth, "{}")), 200, "{path}");
        }
        for path in ["/anthropic/v1/models", "/openai/v1/models"] {
            assert_eq!(status(&get(path)), 200, "{path}");
        }
        for path in ["/v1/messages", "/anthropic/v1/files", "/anthropic/v1/messages/batches", "/openai/v1/files",
            "/openai/v1/responses/abc", "/anthropic/../openai/v1/responses", "/"] {
            assert_eq!(status(&post(port, path, &auth, "{}")), 404, "{path}");
        }
        assert_eq!(status(&get("/anthropic/v1/messages")), 404);
        assert_eq!(status(&post(port, "/openai/v1/models", &auth, "{}")), 404);
        let forwarded: Vec<String> = up
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|request| String::from_utf8_lossy(request).lines().next().unwrap().to_owned())
            .collect();
        assert_eq!(
            forwarded,
            [
                "POST /v1/messages HTTP/1.1",
                "POST /v1/messages/count_tokens HTTP/1.1",
                "POST /v1/responses HTTP/1.1",
                "GET /v1/models HTTP/1.1",
                "GET /v1/models HTTP/1.1",
            ]
        );

        // A server without a Responses address forwards nothing to it.
        let anthropic_only = running(Some(&up.base), None, KeyHeader::Bearer);
        let port = anthropic_only.gateway.port();
        let auth = format!("Authorization: Bearer {}\r\n", anthropic_only.token);
        assert_eq!(status(&post(port, "/openai/v1/responses", &auth, "{}")), 404);
    }

    #[test]
    fn a_wrong_missing_or_ended_token_gets_403_with_a_plain_message() {
        let up = upstream(json_answer("{}"));
        let gateway = running(Some(&up.base), None, KeyHeader::Bearer);
        let port = gateway.gateway.port();
        let wrong = format!("Authorization: Bearer {}\r\n", new_token());
        let near = format!("Authorization: Bearer {}x\r\n", gateway.token);
        for extra in ["", wrong.as_str(), near.as_str(), "Authorization: Basic abc\r\n", "x-api-key: lw_nope\r\n"] {
            let answer = post(port, "/anthropic/v1/messages", extra, "{}");
            assert_eq!(status(&answer), 403, "{extra}");
            let body = answer.split("\r\n\r\n").nth(1).unwrap();
            let value: serde_json::Value = serde_json::from_str(body).unwrap();
            assert_eq!(value["type"], "error");
            assert_eq!(value["error"]["type"], "permission_error");
            assert_eq!(value["error"]["message"], SESSION_ENDED);
        }
        let ok = format!("x-api-key: {}\r\n", gateway.token);
        assert_eq!(status(&post(port, "/anthropic/v1/messages", &ok, "{}")), 200);
        gateway.sessions.revoke(|_| true);
        assert_eq!(status(&post(port, "/anthropic/v1/messages", &ok, "{}")), 403);
        assert_eq!(up.connections.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn caller_credentials_are_replaced_by_the_real_key_and_the_body_is_unchanged() {
        let up = upstream(json_answer("{}"));
        for style in [KeyHeader::Bearer, KeyHeader::XApiKey] {
            let gateway = running(Some(&up.base), Some(&up.base), style);
            let port = gateway.gateway.port();
            let body = r#"{"model":"kimi-k3","messages":[{"role":"user","content":"hola ñ"}],"stream":true}"#;
            let extra = format!(
                "Authorization: Bearer {token}\r\nx-api-key: {token}\r\nanthropic-version: 2023-06-01\r\nanthropic-beta: tools-2026,ctx-1m\r\nCookie: a=b\r\nX-Caller: secret-ish\r\n",
                token = gateway.token
            );
            assert_eq!(status(&post(port, "/anthropic/v1/messages?beta=true", &extra, body)), 200);
            assert_eq!(status(&post(port, "/openai/v1/responses", &extra, body)), 200);
            let requests = up.requests.lock().unwrap().split_off(0);
            for (index, request) in requests.iter().enumerate() {
                let text = String::from_utf8(request.clone()).unwrap();
                let (head, sent) = text.split_once("\r\n\r\n").unwrap();
                let head = head.to_ascii_lowercase();
                assert_eq!(sent, body);
                assert!(!text.contains(&gateway.token), "the token never leaves this Mac");
                assert!(!head.contains("cookie") && !head.contains("x-caller"), "{head}");
                assert!(head.contains("x-workspace: ws-1"));
                let anthropic = index == 0;
                if anthropic {
                    assert!(head.starts_with("post /v1/messages?beta=true http/1.1"), "{head}");
                    assert!(head.contains("anthropic-version: 2023-06-01"));
                    assert!(head.contains("anthropic-beta: tools-2026,ctx-1m"));
                }
                let bearer = !anthropic || style == KeyHeader::Bearer;
                assert_eq!(head.contains("authorization: bearer sk-real-provider-key"), bearer, "{head}");
                assert_eq!(head.contains("x-api-key: sk-real-provider-key"), !bearer, "{head}");
                assert_eq!(head.matches("authorization").count() + head.matches("x-api-key").count(), 1);
            }
        }
    }

    /// Serves one request on a socket as a device stream would bring it, and answers the reply.
    fn device_request(config: &Config, log: &Log, request: &str) -> String {
        let (mut ours, theirs) = crate::platform::LocalStream::pair().unwrap();
        ours.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        ours.write_all(request.as_bytes()).unwrap();
        let upstreams = Upstreams::default();
        serve_device(Duplex::new(theirs), config, "0123456789abcdef0123456789abcdef", &upstreams, log);
        let mut answer = String::new();
        let _ = ours.read_to_string(&mut answer);
        answer
    }

    #[test]
    fn a_device_stream_needs_no_token_or_host_and_keeps_every_other_rule() {
        let up = upstream(json_answer("{}"));
        let gateway = running(Some(&up.base), None, KeyHeader::Bearer);
        let config = gateway.gateway.shared.config().unwrap();
        let body = r#"{"model":"m"}"#;
        let post = |path: &str, extra: &str| {
            device_request(&config, &gateway.log, &format!("POST {path} HTTP/1.1\r\n{extra}Content-Length: {}\r\n\r\n{body}", body.len()))
        };
        assert_eq!(status(&post("/anthropic/v1/messages", "Authorization: Bearer lw_from-another-device\r\n")), 200);
        let sent = String::from_utf8(up.requests.lock().unwrap()[0].clone()).unwrap().to_ascii_lowercase();
        assert!(sent.contains("authorization: bearer sk-real-provider-key") && !sent.contains("lw_from-another-device"), "{sent}");
        assert_eq!(status(&post("/anthropic/v1/files", "")), 404);
        assert_eq!(status(&post("/openai/v1/responses", "")), 404, "this server has no Responses address");
        assert_eq!(status(&post("/anthropic/v1/messages", "Origin: https://evil.example\r\n")), 403);
        let log = gateway.log.list();
        assert!(log.iter().all(|entry| entry.device.as_deref() == Some("0123456789abcdef0123456789abcdef") && entry.launch.is_none()));
        assert_eq!(log.iter().map(|entry| entry.status).collect::<Vec<_>>(), [403, 404, 404, 200]);
    }

    #[test]
    fn a_stream_reaches_the_caller_as_it_arrives() {
        let (release, wait) = mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let up = upstream(move |_, stream| {
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
            );
            let event = b"event: message_start\ndata: {}\n\n";
            let _ = stream.write_all(format!("{:x}\r\n", event.len()).as_bytes());
            let _ = stream.write_all(event);
            let _ = stream.write_all(b"\r\n");
            let _ = stream.flush();
            // The second event waits until the caller has read the first.
            let _ = wait.lock().unwrap().recv_timeout(crate::test_support::WAIT_BOUND);
            let last = b"event: message_stop\ndata: {}\n\n";
            let _ = stream.write_all(format!("{:x}\r\n", last.len()).as_bytes());
            let _ = stream.write_all(last);
            let _ = stream.write_all(b"\r\n0\r\n\r\n");
        });
        let gateway = running(Some(&up.base), None, KeyHeader::Bearer);
        let port = gateway.gateway.port();
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream
            .write_all(
                format!(
                    "POST /anthropic/v1/messages HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Length: 2\r\n\r\n{{}}",
                    gateway.token
                )
                .as_bytes(),
            )
            .unwrap();
        let mut seen = Vec::new();
        let mut chunk = [0; 1024];
        while !String::from_utf8_lossy(&seen).contains("message_start") {
            let read = stream.read(&mut chunk).expect("the first event arrives before the second is sent");
            assert!(read > 0);
            seen.extend_from_slice(&chunk[..read]);
        }
        let text = String::from_utf8_lossy(&seen).to_string();
        assert!(text.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(text.to_ascii_lowercase().contains("content-type: text/event-stream"));
        assert!(!text.contains("message_stop"));
        release.send(()).unwrap();
        let mut more = String::new();
        stream.read_to_string(&mut more).unwrap();
        assert!(more.contains("event: message_stop"));
        assert!(!more.contains("0\r\n\r\n"), "the caller gets the events, not the upstream framing");
    }

    #[test]
    fn a_redirect_is_never_followed() {
        let elsewhere = upstream(json_answer("{}"));
        let location = format!("{}/v1/messages", elsewhere.base);
        let up = upstream(move |_, stream| {
            let _ = stream.write_all(
                format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            );
        });
        let gateway = running(Some(&up.base), None, KeyHeader::XApiKey);
        let port = gateway.gateway.port();
        let answer = post(port, "/anthropic/v1/messages", &format!("x-api-key: {}\r\n", gateway.token), "{}");
        assert_eq!(status(&answer), 502);
        assert!(!answer.to_ascii_lowercase().contains("location"));
        thread::sleep(Duration::from_millis(100));
        assert_eq!(elsewhere.connections.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_log_keeps_sizes_and_codes_but_no_header_or_body() {
        let up = upstream(json_answer(r#"{"echo":"upstream-secret-answer"}"#));
        let gateway = running(Some(&up.base), None, KeyHeader::Bearer);
        let port = gateway.gateway.port();
        let auth = format!("Authorization: Bearer {}\r\nanthropic-beta: private-beta-flag\r\n", gateway.token);
        let body = r#"{"messages":"my-private-prompt"}"#;
        post(port, "/anthropic/v1/messages?key=query-secret", &auth, body);
        post(port, "/anthropic/v1/files/secret-path", &auth, body);
        post(port, "/anthropic/v1/messages", "Authorization: Bearer lw_wrong-token\r\n", body);
        let log = gateway.log.list();
        assert_eq!(log.len(), 3);
        let newest_first: Vec<_> = log.iter().map(|e| (e.method.as_str(), e.path.as_str(), e.status)).collect();
        assert_eq!(
            newest_first,
            [("POST", "/anthropic/v1/messages", 403), ("POST", "other", 404), ("POST", "/anthropic/v1/messages", 200)]
        );
        assert_eq!((log[2].bytes_in, log[2].bytes_out), (body.len() as u64, r#"{"echo":"upstream-secret-answer"}"#.len() as u64));
        assert_eq!(log[2].launch.as_deref(), Some("launch-1"));
        assert_eq!(log[2].server, "p-test");
        let text = serde_json::to_string(&log).unwrap();
        for secret in [gateway.token.as_str(), "sk-real-provider-key", "my-private-prompt", "upstream-secret-answer",
            "private-beta-flag", "query-secret", "secret-path", "lw_wrong-token", "ws-1"] {
            assert!(!text.contains(secret), "{secret}");
        }
    }

    #[test]
    fn the_log_drops_the_oldest_entry() {
        let log = Log::default();
        for status in 0..LOG_LIMIT as u16 + 3 {
            log.record(LogEntry {
                id: 0,
                time: 0,
                server: "p".into(),
                launch: None,
                device: None,
                method: "POST".into(),
                path: "other".into(),
                status,
                bytes_in: 0,
                bytes_out: 0,
            });
        }
        let list = log.list();
        assert_eq!(list.len(), LOG_LIMIT);
        assert_eq!(list[0].status, LOG_LIMIT as u16 + 2);
        assert_eq!(list.last().unwrap().status, 3);
    }

    #[test]
    fn a_chunked_request_body_is_decoded_and_a_huge_one_refused() {
        let up = upstream(json_answer("{}"));
        let gateway = running(Some(&up.base), None, KeyHeader::Bearer);
        let port = gateway.gateway.port();
        let answer = send(
            port,
            &format!(
                "POST /anthropic/v1/messages HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{{\"a\"\r\n3\r\n:1}}\r\n0\r\n\r\n",
                gateway.token
            ),
        );
        assert_eq!(status(&answer), 200);
        let sent = up.requests.lock().unwrap()[0].clone();
        assert!(String::from_utf8(sent).unwrap().ends_with("\r\n\r\n{\"a\":1}"));
        let huge = send(
            port,
            &format!(
                "POST /anthropic/v1/messages HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n",
                gateway.token,
                BODY_LIMIT + 1
            ),
        );
        assert_eq!(status(&huge), 413);
    }

    #[test]
    fn a_stopped_gateway_closes_its_port() {
        let up = upstream(json_answer("{}"));
        let gateway = running(Some(&up.base), None, KeyHeader::Bearer);
        let port = gateway.gateway.port();
        assert!(gateway.gateway.is_running());
        drop(gateway);
        assert_unserved(port);
    }
}
