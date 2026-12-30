//! The Pass-through of a paired device, for one launch on this Mac.
//!
//! A client that leaves through the Pass-through of another computer gets a proxy of its own launch:
//! a listener on `127.0.0.1`, on a port the system gives out, and a proxy key that only this launch
//! has. The child gets both through the hand-off of `launch`, as
//! `HTTPS_PROXY=http://lw:<key>@127.0.0.1:<port>`. The key is never in an argument or a file.
//!
//! The listener takes a connection only with that key in `Proxy-Authorization: Basic`, checked in a
//! time that does not depend on how close it came. It answers any other with 407 and opens nothing.
//! It removes the key from the request and relays the connection over one stream to the device
//! (the link `mux:passthrough`, named in the first line of its session), which checks Control and serves it as its
//! Pass-through: the public internet only, on ports 443 and 80. Each tunnel or request takes one
//! stream on the one link to that device (`remote::stream`). Everything of the launch ends when
//! its client exits. A connection that cannot get through is logged with the code of why.
//!
//! A desktop app (the App form of Claude or Codex) has a Chromium network stack, which cannot send
//! the credentials of a proxy address. Its listener (`Admission::Open`) takes connections without a
//! key, so its limits are elsewhere: it listens on `127.0.0.1` on a port the system gives out, it
//! lives only while the app that it was opened for runs, and it logs each connection (time, host and
//! port, outcome, never content). The device filters and checks Control the same way for both.

use super::{
    gateway::{read_head, HEAD_TIMEOUT},
    relay::{DeviceStream, DeviceStreams, StreamEnd, StreamTarget},
    sessions::{same, touch, Used},
};
use base64::Engine;
use std::{
    collections::{HashMap, VecDeque},
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The user name of the proxy address. Only the key after it is secret.
pub const USER: &str = "lw";
/// How long the device has to answer the status line. The first stream may log in over SSH.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_ANSWER: u64 = 256;
const ACCEPT_INTERVAL: Duration = Duration::from_millis(100);
/// How often a listener that comes back after a restart tries its port again.
const BIND_RETRY: Duration = Duration::from_millis(200);
/// Connections of one launch at once. A desktop app opens dozens of tunnels at once, and one link
/// carries `mux::MAX_STREAMS` streams.
const MAX_OPEN: usize = crate::remote::mux::MAX_STREAMS;
/// Connections that one keyless listener keeps in its log, newest first.
const LOG_LIMIT: usize = 200;
const LOG_TEXT_LIMIT: usize = 120;

/// Who may use the listener of a launch.
pub enum Admission {
    /// Only a client that sends this proxy key, for a client that reads `HTTPS_PROXY`.
    Key(String),
    /// Any process on this Mac, for a desktop app that cannot send a key. Each connection goes to
    /// the log under the name of `client`.
    Open { client: String },
}

/// The proxy address that the child of a launch gets.
pub fn proxy_url(port: u16, key: &str) -> String {
    format!("http://{USER}:{key}@127.0.0.1:{port}")
}

/// What a client sends for that address.
fn credentials(key: &str) -> String {
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{key}")))
}

/// Ends what one connection holds, when the launch ends.
struct Open {
    client: TcpStream,
    end: Option<Arc<dyn StreamEnd>>,
}

struct Shared {
    device: String,
    /// The `Proxy-Authorization` value of a keyed listener. A keyless one has none.
    expected: Option<String>,
    /// The name that a keyless listener logs its connections under.
    client: Option<String>,
    log: Mutex<VecDeque<crate::proxy::LogEntry>>,
    next_entry: AtomicU64,
    streams: Arc<dyn DeviceStreams>,
    stop: AtomicBool,
    open: Mutex<HashMap<u64, Open>>,
    next: AtomicU64,
    /// For the listener of a copied line: when a connection last came or ended.
    used: Mutex<Option<Used>>,
    /// True once a connection could not reach the device or was refused by it (exit offline/off/revoked).
    route_failed: AtomicBool,
}

impl Shared {
    /// Logs a connection of a keyless listener: when, where to, how it went, and, when this Mac could
    /// not open the way to the device, the code of why. Never its content.
    fn record(&self, target: &str, outcome: &'static str, reason: Option<&'static str>) {
        let Some(client) = &self.client else { return };
        let entry = crate::proxy::LogEntry {
            id: self.next_entry.fetch_add(1, Ordering::Relaxed),
            time: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs()),
            peer: client.chars().take(LOG_TEXT_LIMIT).collect(),
            target: target.chars().take(LOG_TEXT_LIMIT).collect(),
            outcome,
            reason,
        };
        if let Ok(mut log) = self.log.lock() {
            if log.len() == LOG_LIMIT {
                log.pop_back();
            }
            log.push_front(entry);
        }
    }

    fn touch(&self) {
        if let Some(used) = self.used.lock().ok().and_then(|used| used.clone()) {
            touch(&used);
        }
    }

    fn unlist(&self, id: u64) {
        let open = self.open.lock().ok().and_then(|mut open| open.remove(&id));
        if let Some(Open { end: Some(end), .. }) = open {
            end.close();
        }
    }
}

/// The listener of one launch.
pub struct Relay {
    shared: Arc<Shared>,
    port: u16,
    listener: Option<JoinHandle<()>>,
}

impl Relay {
    /// Binds first, so the address goes to the child only once it is ours.
    pub fn start(device: &str, admission: Admission, streams: Arc<dyn DeviceStreams>) -> Result<Self, &'static str> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| "passThroughLaunchFailed")?;
        Self::serve_on(listener, device, admission, streams)
    }

    /// Binds `port` again, for a launch whose app still runs after Lazy Worker restarted: that app
    /// keeps the address it got at launch. The Lazy Worker that ends may hold the port for a moment,
    /// so it tries again until `wait` passed. A port that stays taken is `restartPortTaken`.
    pub fn start_on(port: u16, wait: Duration, device: &str, admission: Admission, streams: Arc<dyn DeviceStreams>) -> Result<Self, &'static str> {
        let deadline = std::time::Instant::now() + wait;
        let listener = loop {
            match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
                Ok(listener) => break listener,
                Err(_) if std::time::Instant::now() < deadline => thread::sleep(BIND_RETRY),
                Err(_) => return Err("restartPortTaken"),
            }
        };
        Self::serve_on(listener, device, admission, streams)
    }

    fn serve_on(listener: TcpListener, device: &str, admission: Admission, streams: Arc<dyn DeviceStreams>) -> Result<Self, &'static str> {
        listener.set_nonblocking(true).map_err(|_| "passThroughLaunchFailed")?;
        let port = listener.local_addr().map_err(|_| "passThroughLaunchFailed")?.port();
        let (expected, client) = match admission {
            Admission::Key(key) => (Some(credentials(&key)), None),
            Admission::Open { client } => (None, Some(client)),
        };
        let shared = Arc::new(Shared {
            device: device.to_owned(),
            expected,
            client,
            log: Mutex::default(),
            next_entry: AtomicU64::new(0),
            streams,
            stop: AtomicBool::new(false),
            open: Mutex::default(),
            next: AtomicU64::new(0),
            used: Mutex::default(),
            route_failed: AtomicBool::new(false),
        });
        let accepting = shared.clone();
        let listener = thread::spawn(move || accept(listener, accepting));
        Ok(Self { shared, port, listener: Some(listener) })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Marks `used` on each connection with the key, for the listener of a copied line.
    pub fn track(&self, used: Used) {
        if let Ok(mut slot) = self.shared.used.lock() {
            *slot = Some(used);
        }
    }

    /// The connections a keyless listener logged, newest first. A keyed one logs none.
    pub fn log(&self) -> Vec<crate::proxy::LogEntry> {
        self.shared.log.lock().map(|log| log.iter().cloned().collect()).unwrap_or_default()
    }

    /// Whether a stream through this relay failed to open or was refused by the device/hub.
    pub fn route_failed(&self) -> bool {
        self.shared.route_failed.load(Ordering::SeqCst)
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        let open: Vec<Open> = self.shared.open.lock().map(|mut open| open.drain().map(|(_, open)| open).collect()).unwrap_or_default();
        for Open { client, end } in open {
            crate::platform::end_tcp(&client);
            if let Some(end) = end {
                end.close();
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
            Ok((client, _)) => {
                let shared = shared.clone();
                thread::spawn(move || {
                    let _ = serve(client, &shared);
                });
            }
            Err(_) => thread::sleep(ACCEPT_INTERVAL),
        }
    }
}

/// Lists a connection while it lives, so the end of the launch closes it.
struct Listed<'a> {
    shared: &'a Shared,
    id: u64,
}

impl Drop for Listed<'_> {
    fn drop(&mut self) {
        self.shared.unlist(self.id);
    }
}

/// Marks the listener used when it comes and when it drops.
struct Touched<'a>(&'a Shared);

impl Drop for Touched<'_> {
    fn drop(&mut self) {
        self.0.touch();
    }
}

fn answer_status(stream: &mut impl Write, status: &str, message: &str) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{message}",
        message.len()
    )?;
    stream.flush()
}

/// The value of the first header named `name`, which is lowercase.
fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.split("\r\n").skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

/// The head as the device gets it: the same lines, without the proxy key.
fn without_key(head: &str) -> String {
    let mut out = String::new();
    for line in head.split("\r\n").filter(|line| !line.is_empty()) {
        let name = line.split(':').next().unwrap_or_default().trim();
        if name.eq_ignore_ascii_case("proxy-authorization") {
            continue;
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    out
}

/// A request line that a proxy serves: CONNECT, or a plain request to an `http://` address.
fn proxy_request(head: &str) -> bool {
    let mut parts = head.split("\r\n").next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some(version), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    version.starts_with("HTTP/1.")
        && (method.eq_ignore_ascii_case("CONNECT") || target.get(..7).is_some_and(|scheme| scheme.eq_ignore_ascii_case("http://")))
}

/// The host and port that a proxy request names, as the log shows it.
fn target_of(head: &str) -> String {
    let target = head.split("\r\n").next().unwrap_or_default().split(' ').nth(1).unwrap_or_default();
    let Some(rest) = target.get(7..).filter(|_| target[..7].eq_ignore_ascii_case("http://")) else {
        return target.to_owned();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or_default();
    let has_port = authority.rsplit_once(':').is_some_and(|(_, port)| !port.contains(']'));
    if has_port {
        authority.to_owned()
    } else {
        format!("{authority}:80")
    }
}

/// How the first answer line of a tunnel reads in the log: open, refused by the device, or not reached.
fn tunnel_outcome(line: &[u8]) -> &'static str {
    let mut parts = line.split(|byte| *byte == b' ');
    let (Some(version), Some(code)) = (parts.next(), parts.next()) else {
        return "unreachable";
    };
    match (version.starts_with(b"HTTP/1."), code) {
        (true, b"200") => "ok",
        (true, b"403") => "blocked",
        _ => "unreachable",
    }
}

/// Why the device refused a stream: one of our codes, never its text. `None` when it said nothing.
fn refusal_code(code: Option<&str>) -> Option<&'static str> {
    Some(match code? {
        "notPermitted" => "notPermitted",
        "notPaired" => "notPaired",
        "passThroughOff" => "passThroughOff",
        "busy" => "busy",
        "appNotRunning" => "appNotRunning",
        _ => "deviceRefused",
    })
}

/// What the status line of the device means for the client: go on, or an answer of our own words,
/// with the code of the refusal when the device sent one.
pub(super) fn device_answer(line: &[u8]) -> Result<(), (&'static str, &'static str, Option<&'static str>)> {
    let value: Option<serde_json::Value> = serde_json::from_slice(line.trim_ascii_end()).ok();
    if value.as_ref().and_then(|value| value.get("ok")).and_then(|ok| ok.as_str()) == Some("stream") {
        return Ok(());
    }
    let code = refusal_code(value.as_ref().and_then(|value| value.get("error")).and_then(|code| code.as_str()));
    let (status, message) = match code {
        Some("notPermitted" | "notPaired") => ("403 Forbidden", "This Mac does not have Control on the other computer now."),
        Some("passThroughOff") => ("503 Service Unavailable", "Shared internet is off on the other device. Turn it on to use it."),
        Some("busy") => ("503 Service Unavailable", "The other computer has too many open connections from this Mac."),
        Some("appNotRunning") => ("502 Bad Gateway", "Lazy Worker is not running on the other computer."),
        _ => ("502 Bad Gateway", "Lazy Worker could not reach the other computer."),
    };
    Err((status, message, code))
}

fn serve(mut client: TcpStream, shared: &Shared) -> io::Result<()> {
    client.set_nonblocking(false)?;
    let id = shared.next.fetch_add(1, Ordering::Relaxed);
    {
        let mut open = shared.open.lock().map_err(|_| io::Error::other("poisoned"))?;
        if open.len() >= MAX_OPEN {
            drop(open);
            shared.record("", "blocked", Some("tooManyConnections"));
            return answer_status(&mut client, "503 Service Unavailable", "Too many connections at once.");
        }
        open.insert(id, Open { client: client.try_clone()?, end: None });
    }
    let _listed = Listed { shared, id };
    if shared.stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    client.set_read_timeout(Some(HEAD_TIMEOUT))?;
    let Some((head, rest)) = read_head(&mut client)? else {
        shared.record("", "invalid", None);
        return answer_status(&mut client, "400 Bad Request", "Lazy Worker could not read the request.");
    };
    // Only the key of this launch opens a stream of a keyed listener. Nothing else is read before it matches.
    if let Some(expected) = &shared.expected {
        let given = header(&head, "proxy-authorization").unwrap_or_default();
        if !same(given.as_bytes(), expected.as_bytes()) {
            client.write_all(
                b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"Lazy Worker\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )?;
            return client.flush();
        }
    }
    // A connection with the key uses a copied line when it comes and when it ends. One without does not.
    shared.touch();
    let _used = Touched(shared);
    if !proxy_request(&head) {
        shared.record("", "invalid", None);
        return answer_status(&mut client, "400 Bad Request", "Lazy Worker forwards proxy requests only.");
    }
    let target = target_of(&head);
    let tunnel = head.get(..8).is_some_and(|method| method.eq_ignore_ascii_case("CONNECT "));

    let DeviceStream { reader, mut writer, end } = match shared.streams.open(&shared.device, StreamTarget::PassThrough) {
        Ok(opened) => opened,
        Err(code) => {
            shared.route_failed.store(true, Ordering::SeqCst);
            shared.record(&target, "unreachable", Some(code));
            return answer_status(&mut client, "502 Bad Gateway", "Lazy Worker could not reach the other computer.");
        }
    };
    if let Ok(mut open) = shared.open.lock() {
        if let Some(entry) = open.get_mut(&id) {
            entry.end = Some(end.clone());
        }
    }
    let sent = writer
        .write_all(without_key(&head).as_bytes())
        .and_then(|()| writer.write_all(&rest))
        .and_then(|()| writer.flush());
    if sent.is_err() {
        shared.route_failed.store(true, Ordering::SeqCst);
        shared.record(&target, "unreachable", Some(end.reason()));
        end.close();
        return answer_status(&mut client, "502 Bad Gateway", "Lazy Worker could not reach the other computer.");
    }

    // A device that never answers is cut after a while, so the client is not held.
    let (answered, waiting) = mpsc::channel::<()>();
    let watched = end.clone();
    thread::spawn(move || {
        if waiting.recv_timeout(ANSWER_TIMEOUT) == Err(mpsc::RecvTimeoutError::Timeout) {
            watched.close();
        }
    });
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    let _ = (&mut reader).take(MAX_ANSWER).read_until(b'\n', &mut line);
    if let Err((status, message, code)) = device_answer(&line) {
        let _ = answered.send(());
        shared.route_failed.store(true, Ordering::SeqCst);
        // A stream that said nothing ended in ssh, which tells why.
        let reason = code.unwrap_or_else(|| end.reason());
        end.close();
        shared.record(&target, if status.starts_with("502") { "unreachable" } else { "blocked" }, Some(reason));
        return answer_status(&mut client, status, message);
    }
    // A keyless listener logs whether the tunnel opened. The device answers its first line before the
    // client sends anything, so reading it holds nothing back.
    if shared.client.is_some() {
        let outcome = if tunnel {
            let mut first = Vec::new();
            let _ = (&mut reader).take(MAX_ANSWER).read_until(b'\n', &mut first);
            let outcome = tunnel_outcome(&first);
            if client.write_all(&first).is_err() {
                let _ = answered.send(());
                end.close();
                return Ok(());
            }
            outcome
        } else {
            "ok"
        };
        shared.record(&target, outcome, None);
    }
    let _ = answered.send(());

    client.set_read_timeout(None)?;
    let mut upload = client.try_clone()?;
    let uploader = thread::spawn(move || {
        let mut chunk = vec![0; 16 * 1024];
        while let Ok(read) = upload.read(&mut chunk) {
            if read == 0 || writer.write_all(&chunk[..read]).and_then(|()| writer.flush()).is_err() {
                break;
            }
        }
        // The end of the client's side ends the input of the device. Its answer goes on.
        drop(writer);
    });
    let mut chunk = vec![0; 16 * 1024];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                if client.write_all(&chunk[..read]).is_err() {
                    break;
                }
            }
        }
    }
    let _ = client.flush();
    end.close();
    crate::platform::end_tcp(&client);
    let _ = uploader.join();
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::providers::relay::tests::SocketEnd;
    use crate::platform::LocalStream;
    use std::{sync::atomic::AtomicUsize};

    const DEVICE: &str = "0123456789abcdef0123456789abcdef";
    const KEY: &str = "lw_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// A device that answers each stream with `answer` after the request head, then echoes in upper case.
    pub struct Device {
        pub answer: &'static [u8],
        pub received: Arc<Mutex<Vec<String>>>,
        pub opened: Arc<AtomicUsize>,
    }

    impl DeviceStreams for Device {
        fn open(&self, device: &str, target: StreamTarget) -> Result<DeviceStream, &'static str> {
            assert_eq!((device, target), (DEVICE, StreamTarget::PassThrough));
            self.opened.fetch_add(1, Ordering::SeqCst);
            let (ours, mut theirs) = LocalStream::pair().map_err(crate::journal::because_io("sshFailed"))?;
            let (answer, received) = (self.answer, self.received.clone());
            thread::spawn(move || {
                let mut data = Vec::new();
                let mut chunk = [0; 4096];
                while !data.windows(4).any(|window| window == b"\r\n\r\n") {
                    match theirs.read(&mut chunk) {
                        Ok(0) | Err(_) => return,
                        Ok(read) => data.extend_from_slice(&chunk[..read]),
                    }
                }
                received.lock().unwrap().push(String::from_utf8_lossy(&data).into_owned());
                let _ = theirs.write_all(answer);
                // A helper that refuses ends there, as ssh does.
                if !answer.starts_with(b"{\"ok\"") {
                    return;
                }
                while let Ok(read) = theirs.read(&mut chunk) {
                    if read == 0 || theirs.write_all(&chunk[..read].to_ascii_uppercase()).is_err() {
                        break;
                    }
                }
            });
            Ok(DeviceStream {
                reader: Box::new(ours.try_clone().unwrap()),
                writer: Box::new(ours.try_clone().unwrap()),
                end: Arc::new(SocketEnd(ours)),
            })
        }
    }

    fn relay(answer: &'static [u8]) -> (Relay, Arc<Mutex<Vec<String>>>, Arc<AtomicUsize>) {
        let received = Arc::new(Mutex::new(Vec::new()));
        let opened = Arc::new(AtomicUsize::new(0));
        let device = Arc::new(Device { answer, received: received.clone(), opened: opened.clone() });
        (Relay::start(DEVICE, Admission::Key(KEY.into()), device).unwrap(), received, opened)
    }

    fn open_relay(answer: &'static [u8]) -> (Relay, Arc<Mutex<Vec<String>>>, Arc<AtomicUsize>) {
        let received = Arc::new(Mutex::new(Vec::new()));
        let opened = Arc::new(AtomicUsize::new(0));
        let device = Arc::new(Device { answer, received: received.clone(), opened: opened.clone() });
        (Relay::start(DEVICE, Admission::Open { client: "Claude".into() }, device).unwrap(), received, opened)
    }

    fn connect(relay: &Relay) -> TcpStream {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port())).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream
    }

    #[test]
    fn only_the_key_of_the_launch_opens_a_stream() {
        let (relay, received, opened) = relay(b"{\"ok\":\"stream\"}\nHTTP/1.1 200 Connection Established\r\n\r\n");
        let wrong = credentials("lw_wrong");
        let near = credentials(&format!("{}0", &KEY[..KEY.len() - 1]));
        for auth in [String::new(), format!("Proxy-Authorization: {wrong}\r\n"), format!("Proxy-Authorization: {near}\r\n"),
                     format!("Authorization: {}\r\n", credentials(KEY)), "Proxy-Authorization: Basic\r\n".into()] {
            let mut client = connect(&relay);
            write!(client, "CONNECT api.anthropic.com:443 HTTP/1.1\r\nHost: api.anthropic.com:443\r\n{auth}\r\n").unwrap();
            let mut reply = String::new();
            let _ = client.read_to_string(&mut reply);
            assert!(reply.starts_with("HTTP/1.1 407") && reply.contains("Proxy-Authenticate: Basic"), "{auth}: {reply}");
        }
        assert_eq!(opened.load(Ordering::SeqCst), 0, "no stream opened without the key");
        assert!(received.lock().unwrap().is_empty());
    }

    #[test]
    fn a_tunnel_reaches_the_device_without_the_key_and_carries_bytes_both_ways() {
        let (relay, received, _) = relay(b"{\"ok\":\"stream\"}\nHTTP/1.1 200 Connection Established\r\n\r\n");
        let mut client = connect(&relay);
        write!(
            client,
            "CONNECT api.anthropic.com:443 HTTP/1.1\r\nHost: api.anthropic.com:443\r\nproxy-authorization: {}\r\nUser-Agent: claude\r\n\r\n",
            credentials(KEY)
        )
        .unwrap();
        let mut established = [0; 39];
        client.read_exact(&mut established).unwrap();
        assert_eq!(&established, b"HTTP/1.1 200 Connection Established\r\n\r\n");
        client.write_all(b"hello").unwrap();
        let mut echoed = [0; 5];
        client.read_exact(&mut echoed).unwrap();
        assert_eq!(&echoed, b"HELLO");
        let sent = received.lock().unwrap()[0].clone();
        assert_eq!(sent, "CONNECT api.anthropic.com:443 HTTP/1.1\r\nHost: api.anthropic.com:443\r\nUser-Agent: claude\r\n\r\n");
        assert!(!sent.contains(KEY) && !sent.to_ascii_lowercase().contains("proxy-authorization"));
        // Ending the launch ends the tunnel.
        drop(relay);
        assert_eq!(client.read(&mut [0; 1]).unwrap_or(0), 0);
    }

    #[test]
    fn a_refusal_of_the_device_becomes_our_own_answer() {
        for (line, status) in [
            (&b"{\"error\":\"notPermitted\"}\n"[..], "403"),
            (b"{\"error\":\"passThroughOff\"}\n", "503"),
            (b"{\"error\":\"<script>\"}\n", "502"),
            (b"garbage\n", "502"),
            (b"", "502"),
        ] {
            let (relay, _, _) = relay(line);
            let mut client = connect(&relay);
            write!(client, "GET http://example.com/ HTTP/1.1\r\nHost: example.com\r\nProxy-Authorization: {}\r\n\r\n", credentials(KEY)).unwrap();
            let mut reply = String::new();
            let _ = client.read_to_string(&mut reply);
            assert!(reply.starts_with(&format!("HTTP/1.1 {status}")), "{reply}");
            assert!(!reply.contains("<script>"));
        }
        // A request that is not a proxy request opens nothing.
        let (relay, _, opened) = relay(b"{\"ok\":\"stream\"}\n");
        let mut client = connect(&relay);
        write!(client, "GET /local HTTP/1.1\r\nProxy-Authorization: {}\r\n\r\n", credentials(KEY)).unwrap();
        let mut reply = String::new();
        let _ = client.read_to_string(&mut reply);
        assert!(reply.starts_with("HTTP/1.1 400"), "{reply}");
        assert_eq!(opened.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_keyless_listener_takes_a_tunnel_without_a_key_and_logs_where_it_went() {
        let (relay, received, _) = open_relay(b"{\"ok\":\"stream\"}\nHTTP/1.1 200 Connection Established\r\n\r\n");
        let mut client = connect(&relay);
        write!(client, "CONNECT claude.ai:443 HTTP/1.1\r\nHost: claude.ai:443\r\n\r\n").unwrap();
        let mut established = [0; 39];
        client.read_exact(&mut established).unwrap();
        assert_eq!(&established, b"HTTP/1.1 200 Connection Established\r\n\r\n");
        client.write_all(b"secret body").unwrap();
        let mut echoed = [0; 11];
        client.read_exact(&mut echoed).unwrap();
        assert_eq!(&echoed, b"SECRET BODY");
        assert_eq!(received.lock().unwrap()[0], "CONNECT claude.ai:443 HTTP/1.1\r\nHost: claude.ai:443\r\n\r\n");
        let log = relay.log();
        assert_eq!(log.len(), 1);
        assert_eq!((log[0].peer.as_str(), log[0].target.as_str(), log[0].outcome), ("Claude", "claude.ai:443", "ok"));
        assert!(log[0].time > 0);
        assert!(!format!("{log:?}").contains("SECRET") && !format!("{log:?}").contains("secret"));
    }

    #[test]
    fn a_keyless_listener_logs_refusals_and_a_keyed_one_logs_nothing() {
        for (answer, request, target, outcome, reason) in [
            (&b"{\"ok\":\"stream\"}\nHTTP/1.1 403 Forbidden\r\n\r\n"[..], "CONNECT 10.0.0.2:22 HTTP/1.1\r\n\r\n", "10.0.0.2:22", "blocked", None),
            (b"{\"ok\":\"stream\"}\nHTTP/1.1 502 Bad Gateway\r\n\r\n", "CONNECT gone.example:443 HTTP/1.1\r\n\r\n", "gone.example:443", "unreachable", None),
            (b"{\"error\":\"notPermitted\"}\n", "CONNECT claude.ai:443 HTTP/1.1\r\n\r\n", "claude.ai:443", "blocked", Some("notPermitted")),
            (b"{\"error\":\"appNotRunning\"}\n", "CONNECT claude.ai:443 HTTP/1.1\r\n\r\n", "claude.ai:443", "unreachable", Some("appNotRunning")),
            // Text of the device never becomes a reason, only a code of ours.
            (b"{\"error\":\"<b>x</b>\"}\n", "CONNECT claude.ai:443 HTTP/1.1\r\n\r\n", "claude.ai:443", "unreachable", Some("deviceRefused")),
            // A stream that ends without a word says why through its end.
            (b"", "CONNECT claude.ai:443 HTTP/1.1\r\n\r\n", "claude.ai:443", "unreachable", Some("streamFailed")),
            (b"{\"ok\":\"stream\"}\nHTTP/1.1 200 OK\r\n\r\n", "GET http://example.com/a?b HTTP/1.1\r\nHost: example.com\r\n\r\n", "example.com:80", "ok", None),
            (b"{\"ok\":\"stream\"}\n", "GET /local HTTP/1.1\r\n\r\n", "", "invalid", None),
        ] {
            let (relay, _, _) = open_relay(answer);
            let mut client = connect(&relay);
            client.write_all(request.as_bytes()).unwrap();
            // The device keeps an open stream for echo. The full response head arrives after the relay records its decision.
            let (head, _) = read_head(&mut client).unwrap().expect("complete proxy response");
            assert!(head.starts_with("HTTP/1.1 "), "{head}");
            let log = relay.log();
            assert_eq!(log.len(), 1, "{request}");
            assert_eq!((log[0].target.as_str(), log[0].outcome, log[0].reason), (target, outcome, reason), "{request}");
        }
        let (relay, _, _) = relay(b"{\"ok\":\"stream\"}\nHTTP/1.1 200 Connection Established\r\n\r\n");
        let mut client = connect(&relay);
        write!(client, "CONNECT claude.ai:443 HTTP/1.1\r\nProxy-Authorization: {}\r\n\r\n", credentials(KEY)).unwrap();
        let mut established = [0; 39];
        client.read_exact(&mut established).unwrap();
        assert!(relay.log().is_empty());
    }

    /// Opens nothing, as a link that is full does.
    struct Refusing(&'static str);

    impl DeviceStreams for Refusing {
        fn open(&self, _: &str, _: StreamTarget) -> Result<DeviceStream, &'static str> {
            Err(self.0)
        }
    }

    #[test]
    fn a_stream_that_cannot_open_is_logged_with_its_code_and_never_silent() {
        for code in ["streamsFull", "sshSessionRefused", "sshUnreachable"] {
            let relay = Relay::start(DEVICE, Admission::Open { client: "Codex".into() }, Arc::new(Refusing(code))).unwrap();
            let mut client = connect(&relay);
            client.write_all(b"CONNECT chatgpt.com:443 HTTP/1.1\r\nHost: chatgpt.com:443\r\n\r\n").unwrap();
            let mut reply = String::new();
            let _ = client.read_to_string(&mut reply);
            assert!(reply.starts_with("HTTP/1.1 502"), "{reply}");
            let log = relay.log();
            assert_eq!((log[0].peer.as_str(), log[0].target.as_str(), log[0].outcome, log[0].reason), ("Codex", "chatgpt.com:443", "unreachable", Some(code)));
            let shown = serde_json::to_value(&log[0]).unwrap();
            assert_eq!(shown["reason"], code);
        }
    }

    #[test]
    fn the_log_names_the_host_and_port_of_a_request() {
        assert_eq!(target_of("CONNECT api.openai.com:443 HTTP/1.1\r\n"), "api.openai.com:443");
        assert_eq!(target_of("GET http://example.com:8080/x HTTP/1.1\r\n"), "example.com:8080");
        assert_eq!(target_of("GET HTTP://user:pw@example.com/x HTTP/1.1\r\n"), "example.com:80");
        assert_eq!(target_of("GET http://[2001:db8::1]/x HTTP/1.1\r\n"), "[2001:db8::1]:80");
    }

    /// What a client sends with the key of its launch.
    pub fn authorization(key: &str) -> String {
        credentials(key)
    }

    #[test]
    fn the_address_carries_the_key_that_the_listener_expects() {
        assert_eq!(proxy_url(8123, KEY), format!("http://lw:{KEY}@127.0.0.1:8123"));
        assert_eq!(credentials("k"), "Basic bHc6aw==");
    }
}
