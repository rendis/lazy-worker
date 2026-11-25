//! The gateway of a launch whose provider server is on a paired device.
//!
//! The client on this Mac gets the address of a gateway on `127.0.0.1` and a token of its launch,
//! as for a server of this Mac. That gateway checks the request as every gateway does (`Origin`,
//! `Host`, the listed paths, the token), and then opens one byte stream to the device for it
//! through `DeviceStreams`. It sends the request without the token and without any credential of
//! the caller, and copies the answer back as it comes. The device puts in its own key, so the key
//! never reaches this Mac, and the token never leaves it.
//!
//! The device answers one status line before the HTTP answer: `{"ok":"stream"}`, or
//! `{"error":"<code>"}` when it refuses. A refusal becomes an HTTP error of our own words, so text
//! from the device never reaches the client as anything but the answer of its provider.

use super::gateway::{
    host_allowed, read_head, reply, route, token, Head, LogEntry, Shared, FORWARDED, HEAD_TIMEOUT, SESSION_ENDED,
};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpStream},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};

/// How long the device has to answer the status line. The first stream may log in over SSH.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
/// The longest status line that the device may send.
const MAX_ANSWER: u64 = 256;
/// The headers that frame the body, which the device needs to read it, besides the forwarded ones.
const FRAMING: [&str; 3] = ["content-length", "transfer-encoding", "expect"];

/// Ends one stream: the pipes fail, and the stream to the device is gone.
pub trait StreamEnd: Send + Sync {
    fn close(&self);

    /// A code for why a stream that gave no answer ended, read after it ended. A stream that cannot
    /// tell says only that it failed.
    fn reason(&self) -> &'static str {
        "streamFailed"
    }
}

/// One byte stream to a provider server of a paired device.
pub struct DeviceStream {
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    pub end: Arc<dyn StreamEnd>,
}

/// The service of a paired device that a stream reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamTarget<'a> {
    /// A provider server, by its id.
    Provider(&'a str),
    /// The Pass-through of that device.
    PassThrough,
    /// The Claude sign-in that the hub of this device shares with it.
    ClaudePlan,
}

/// Opens streams to the services of paired devices. The app opens them over SSH. A test gives its own.
pub trait DeviceStreams: Send + Sync {
    fn open(&self, device: &str, target: StreamTarget) -> Result<DeviceStream, &'static str>;
}

/// Where a gateway of one launch relays: a server of a device or the Claude sign-in of a hub, and
/// the streams open to it now.
pub struct Relay {
    device: String,
    /// The provider server, or `None` for the Claude sign-in.
    server: Option<String>,
    streams: Arc<dyn DeviceStreams>,
    ends: Mutex<HashMap<u64, Arc<dyn StreamEnd>>>,
}

impl Relay {
    pub fn new(device: &str, server: &str, streams: Arc<dyn DeviceStreams>) -> Self {
        Self { device: device.to_owned(), server: Some(server.to_owned()), streams, ends: Mutex::default() }
    }

    /// A relay to the Claude sign-in that the hub `hub` shares with this device.
    pub fn claude_plan(hub: &str, streams: Arc<dyn DeviceStreams>) -> Self {
        Self { device: hub.to_owned(), server: None, streams, ends: Mutex::default() }
    }

    fn target(&self) -> StreamTarget<'_> {
        self.server.as_deref().map_or(StreamTarget::ClaudePlan, StreamTarget::Provider)
    }

    /// Ends every open stream, when the gateway stops.
    pub(super) fn close_all(&self) {
        let ends: Vec<_> = self.ends.lock().map(|mut ends| ends.drain().map(|(_, end)| end).collect()).unwrap_or_default();
        for end in ends {
            end.close();
        }
    }
}

/// Takes a stream out of the list and ends it, however the request ends.
struct Listed<'a> {
    relay: &'a Relay,
    id: u64,
    end: Arc<dyn StreamEnd>,
}

impl Drop for Listed<'_> {
    fn drop(&mut self) {
        if let Ok(mut ends) = self.relay.ends.lock() {
            ends.remove(&self.id);
        }
        self.end.close();
    }
}

/// What the status line of the device means for the client: go on, or an HTTP error of our own.
fn answer(line: &[u8]) -> Result<(), (u16, &'static str, &'static str)> {
    let value: Option<serde_json::Value> = serde_json::from_slice(line.trim_ascii_end()).ok();
    if value.as_ref().and_then(|value| value.get("ok")).and_then(|ok| ok.as_str()) == Some("stream") {
        return Ok(());
    }
    let code = value.as_ref().and_then(|value| value.get("error")).and_then(|code| code.as_str());
    Err(match code {
        Some("notPermitted" | "notPaired" | "providerInvalid") => {
            (403, "permission_error", "The other computer does not share this provider with this Mac now.")
        }
        Some("providerOff") => (403, "permission_error", "This provider is off on the other computer. Turn it on to use it."),
        Some("busy") => (503, "overloaded_error", "The other computer has too many open requests from this Mac."),
        Some("appNotRunning") => (502, "api_error", "Lazy Worker is not running on the other computer."),
        _ => (502, "api_error", "Lazy Worker could not reach the other computer."),
    })
}

/// The status code in the first line of an HTTP answer.
fn http_status(start: &[u8]) -> Option<u16> {
    let text = std::str::from_utf8(start.get(..start.len().min(16))?).ok()?;
    text.strip_prefix("HTTP/1.")?.get(2..5)?.parse().ok()
}

/// The request as the device gets it: the line, the forwarded headers, the framing of the body,
/// and nothing that names the caller. The token stays here.
fn head_for_device(head: &Head, extra: &[&str]) -> String {
    let mut out = format!("{} {}", head.method, head.path);
    if let Some(query) = &head.query {
        out.push('?');
        out.push_str(query);
    }
    out.push_str(" HTTP/1.1\r\n");
    for (name, value) in &head.headers {
        if FORWARDED.contains(&name.as_str()) || extra.contains(&name.as_str()) || FRAMING.contains(&name.as_str()) {
            out.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    out.push_str("Connection: close\r\n\r\n");
    out
}

/// Relays one request of a client on this Mac to the device, and its answer back.
pub(super) fn relay(stream: &mut TcpStream, shared: &Shared, relay: &Relay, id: u64, entry: &mut LogEntry) -> io::Result<()> {
    stream.set_read_timeout(Some(HEAD_TIMEOUT))?;
    let unreadable = |stream: &mut TcpStream, entry: &mut LogEntry| {
        entry.status = 400;
        reply(stream, 400, "invalid_request_error", "Lazy Worker could not read the request.")
    };
    let Some((text, rest)) = read_head(stream)? else { return unreadable(stream, entry) };
    let Some(head) = Head::parse(&text) else { return unreadable(stream, entry) };
    entry.method = head.method.chars().take(10).collect();
    if head.header("origin").is_some() || !host_allowed(head.header("host"), shared.port()) {
        entry.status = 403;
        return reply(stream, 403, "permission_error", "Lazy Worker accepts requests from apps on this Mac only.");
    }
    let Some((_, path, _)) = route(&head.method, &head.path) else {
        entry.status = 404;
        return reply(stream, 404, "not_found_error", "Lazy Worker does not forward this request.");
    };
    entry.path = path.into();
    let Some(grant) = token(&head).and_then(|token| shared.sessions.check(&entry.server, token)) else {
        entry.status = 403;
        return reply(stream, 403, "permission_error", SESSION_ENDED);
    };
    entry.launch = Some(grant.launch);
    entry.device = Some(relay.device.clone());

    let unreachable = |stream: &mut TcpStream, entry: &mut LogEntry| {
        entry.status = 502;
        reply(stream, 502, "api_error", "Lazy Worker could not reach the other computer.")
    };
    let DeviceStream { reader, mut writer, end } = match relay.streams.open(&relay.device, relay.target()) {
        Ok(opened) => opened,
        Err(_) => return unreachable(stream, entry),
    };
    if let Ok(mut ends) = relay.ends.lock() {
        ends.insert(id, end.clone());
    }
    let _listed = Listed { relay, id, end: end.clone() };
    let sent = writer
        .write_all(head_for_device(&head, shared.config().map_or(&[][..], |config| config.extra_forwarded)).as_bytes())
        .and_then(|()| writer.write_all(&rest))
        .and_then(|()| writer.flush());
    if sent.is_err() {
        return unreachable(stream, entry);
    }
    stream.set_read_timeout(None)?;
    let mut upload = stream.try_clone()?;
    let uploader = thread::spawn(move || {
        let mut total = 0u64;
        let mut chunk = vec![0; 16 * 1024];
        while let Ok(read) = upload.read(&mut chunk) {
            if read == 0 || writer.write_all(&chunk[..read]).and_then(|()| writer.flush()).is_err() {
                break;
            }
            total += read as u64;
        }
        // The end of the request ends the input of the device. Its answer goes on.
        total
    });
    let finish = |stream: &mut TcpStream, uploader: thread::JoinHandle<u64>, entry: &mut LogEntry| {
        end.close();
        let _ = stream.shutdown(Shutdown::Both);
        entry.bytes_in = rest.len() as u64 + uploader.join().unwrap_or(0);
    };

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
    let _ = answered.send(());
    if let Err((status, kind, message)) = answer(&line) {
        entry.status = status;
        let result = reply(stream, status, kind, message);
        finish(stream, uploader, entry);
        return result;
    }

    let mut chunk = vec![0; 16 * 1024];
    loop {
        let read = match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        if entry.bytes_out == 0 {
            entry.status = http_status(&chunk[..read]).unwrap_or(502);
        }
        if stream.write_all(&chunk[..read]).is_err() {
            break;
        }
        entry.bytes_out += read as u64;
    }
    if entry.bytes_out == 0 {
        entry.status = 502;
        let _ = reply(stream, 502, "api_error", "Lazy Worker could not reach the other computer.");
    }
    let _ = stream.flush();
    finish(stream, uploader, entry);
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::providers::{
        gateway::{tests::send, Config, Gateway, Log},
        sessions::{new_token, Route, Session, Sessions},
        settings::KeyHeader,
    };
    use std::{os::unix::net::UnixStream, sync::atomic::{AtomicUsize, Ordering}, time::Instant};

    pub struct SocketEnd(pub UnixStream);

    impl StreamEnd for SocketEnd {
        fn close(&self) {
            let _ = self.0.shutdown(Shutdown::Both);
        }
    }

    /// A device that answers each stream with `answer`, after it read the request head. It keeps
    /// what each stream received.
    pub struct Fake {
        pub answer: Vec<u8>,
        pub received: Received,
        pub opened: Arc<AtomicUsize>,
    }

    impl DeviceStreams for Fake {
        fn open(&self, device: &str, target: StreamTarget) -> Result<DeviceStream, &'static str> {
            assert_eq!((device, target), ("0123456789abcdef0123456789abcdef", StreamTarget::Provider("p-remote")));
            self.opened.fetch_add(1, Ordering::SeqCst);
            let (ours, mut theirs) = UnixStream::pair().map_err(|_| "sshFailed")?;
            let (answer, received) = (self.answer.clone(), self.received.clone());
            thread::spawn(move || {
                let mut data = Vec::new();
                let mut chunk = [0; 4096];
                while !data.windows(4).any(|window| window == b"\r\n\r\n") {
                    match theirs.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => data.extend_from_slice(&chunk[..read]),
                    }
                }
                received.lock().unwrap().push(data);
                let _ = theirs.write_all(&answer);
            });
            Ok(DeviceStream {
                reader: Box::new(ours.try_clone().unwrap()),
                writer: Box::new(ours.try_clone().unwrap()),
                end: Arc::new(SocketEnd(ours)),
            })
        }
    }

    /// What each stream of the fake device received.
    type Received = Arc<Mutex<Vec<Vec<u8>>>>;

    fn relay_gateway(answer: &[u8]) -> (Gateway, String, Received, Arc<Log>) {
        let sessions = Arc::new(Sessions::default());
        let log = Arc::new(Log::default());
        let token = new_token();
        let key = "0123456789abcdef0123456789abcdef/p-remote";
        sessions.add(Session {
            launch: "launch-r".into(),
            server: key.into(),
            token: token.clone(),
            route: Route::Own,
            proxy: None,
            pid: None,
            created: Instant::now(),
            copy: None,
        });
        let received = Arc::new(Mutex::new(Vec::new()));
        let streams = Arc::new(Fake { answer: answer.to_vec(), received: received.clone(), opened: Arc::default() });
        let config = Config {
            server: key.into(),
            anthropic_url: None,
            responses_url: None,
            key_header: KeyHeader::Bearer,
            headers: Vec::new(),
            key: None,
            extra_forwarded: &[],
        };
        let relay = Relay::new("0123456789abcdef0123456789abcdef", "p-remote", streams);
        (Gateway::start_relay(config, sessions, log.clone(), relay).unwrap(), token, received, log)
    }

    #[test]
    fn the_device_gets_the_request_without_the_token_and_its_answer_comes_back() {
        let (gateway, token, received, log) =
            relay_gateway(b"{\"ok\":\"stream\"}\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi");
        let port = gateway.port();
        let body = r#"{"model":"m"}"#;
        let answer = send(
            port,
            &format!(
                "POST /anthropic/v1/messages?beta=true HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nx-api-key: {token}\r\nanthropic-version: 2023-06-01\r\nCookie: c=1\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        );
        assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with("hi"), "{answer}");
        let sent = String::from_utf8(received.lock().unwrap()[0].clone()).unwrap();
        assert!(sent.starts_with("POST /anthropic/v1/messages?beta=true HTTP/1.1\r\n"), "{sent}");
        assert!(sent.contains("anthropic-version: 2023-06-01") && sent.contains("content-length: 13"), "{sent}");
        for kept_here in [token.as_str(), "authorization", "x-api-key", "cookie", "host"] {
            assert!(!sent.to_ascii_lowercase().contains(kept_here), "{kept_here}: {sent}");
        }
        // The gateway writes its line when the connection ends, a moment after the client read the end.
        let deadline = Instant::now() + Duration::from_secs(5);
        while log.list().is_empty() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        let entry = &log.list()[0];
        assert_eq!((entry.status, entry.path.as_str(), entry.device.as_deref()), (200, "/anthropic/v1/messages", Some("0123456789abcdef0123456789abcdef")));
    }

    #[test]
    fn a_wrong_token_a_browser_and_an_unlisted_path_never_open_a_stream() {
        let (gateway, token, received, _) = relay_gateway(b"{\"ok\":\"stream\"}\nHTTP/1.1 200 OK\r\n\r\n");
        let port = gateway.port();
        let ask = |extra: &str, path: &str| {
            send(port, &format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{extra}Content-Length: 0\r\n\r\n"))
        };
        assert!(ask("Authorization: Bearer lw_wrong\r\n", "/anthropic/v1/messages").starts_with("HTTP/1.1 403"));
        assert!(ask(&format!("Authorization: Bearer {token}\r\nOrigin: https://evil.example\r\n"), "/anthropic/v1/messages").starts_with("HTTP/1.1 403"));
        assert!(ask(&format!("Authorization: Bearer {token}\r\n"), "/anthropic/v1/files").starts_with("HTTP/1.1 404"));
        assert!(received.lock().unwrap().is_empty());
    }

    #[test]
    fn a_refusal_of_the_device_becomes_our_own_error() {
        for (line, status) in [
            (&b"{\"error\":\"notPermitted\"}\n"[..], 403),
            (b"{\"error\":\"providerOff\"}\n", 403),
            (b"{\"error\":\"busy\"}\n", 503),
            (b"{\"error\":\"<script>\"}\n", 502),
            (b"not json at all\n", 502),
            (b"", 502),
        ] {
            let (gateway, token, _, _) = relay_gateway(line);
            let port = gateway.port();
            let answer = send(port, &format!("POST /openai/v1/responses HTTP/1.1\r\nHost: localhost:{port}\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\n\r\n"));
            assert!(answer.starts_with(&format!("HTTP/1.1 {status}")), "{answer}");
            assert!(!answer.contains("<script>"), "{answer}");
        }
    }

    #[test]
    fn status_lines_are_read_strictly() {
        assert_eq!(answer(b"{\"ok\":\"stream\"}\n"), Ok(()));
        assert!(answer(b"{\"ok\":\"shell\"}\n").is_err());
        assert_eq!(http_status(b"HTTP/1.1 429 Too Many"), Some(429));
        assert_eq!(http_status(b"garbage"), None);
    }
}
