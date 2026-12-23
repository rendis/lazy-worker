//! The screen of a device (`platform::ScreenSharing`): the service of its system, used as it is, or a host of ours where
//! the system has none. Lazy Worker adds one permission, Screen, that the person at the exposed device sets. This module
//! says what is still wrong with it, and carries the screen of another device over SSH.
//!
//! # The path of a screen
//!
//! The screen never goes over the network on its own. The controller listens on `127.0.0.1`, on a port the system gives
//! out (`Relay`), and opens the viewer of the system there. Each connection that the viewer makes is one stream on the
//! link `mux:screen` (`super::stream::SshStreams`). The device checks Control and Screen at the link and on every stream,
//! and relays each stream to the service of its system on the loopback, or answers it itself (`serve_stream`). The listener ends when it held no
//! connection for `IDLE`, when the device refuses the screen, when the device is removed, and when the app quits. Nothing
//! logs what a screen carries.

use super::{
    destination::Destination,
    server::{ScreenServe, StreamServe},
};
use crate::{
    platform::{self, Code, Duplex, Pane, ScreenHost, ScreenState},
    providers::{DeviceStream, StreamEnd},
};
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// How long the device has to reach its service for a new stream.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a screen listener stays with no connection: from its start, and after its last one closed.
pub const IDLE: Duration = Duration::from_secs(30);
/// How long the device has to answer a new stream. The first one may log in over SSH.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_ANSWER: usize = 256;
/// Connections of one screen at once. The viewer opens a few.
const MAX_OPEN: usize = 16;
const ACCEPT_INTERVAL: Duration = Duration::from_millis(100);

/// Reads the state. It can start a process, so call it off the main thread.
pub fn status() -> ScreenState {
    platform::screen().status()
}

/// Turns on the screen sharing of the system. Returns the new state, or the first thing that is still wrong. A system
/// that wants the switch in its settings leaves it off, and the view then shows the guide.
pub fn enable() -> Result<ScreenState, Code> {
    platform::screen().enable()?;
    // The service needs a moment to listen after it starts.
    let mut state = status();
    for _ in 0..6 {
        if state.on {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        state = status();
    }
    verdict(state).map(|()| state)
}

fn verdict(state: ScreenState) -> Result<(), Code> {
    if !state.on {
        Err("screenStillOff")
    } else if state.user_allowed == Some(false) {
        Err("userStillNotAllowed")
    } else {
        Ok(())
    }
}

/// Turns it off, where the switch is ours, and says the state after.
pub fn disable() -> Result<ScreenState, Code> {
    platform::screen().disable()?;
    Ok(status())
}

/// Opens the settings of the system at its screen sharing.
pub fn open_settings() -> Result<(), Code> {
    platform::settings().open(Pane::ScreenSharing).map_err(|_| "sharingSettingsFailed")
}

/// Opens the viewer of the system on the listener of the device's screen. The host of the device is never in it: the
/// screen goes through the listener here. It starts a program, so call it off the main thread.
pub fn open(name: &str, destination: &Destination, password: Option<&str>, port: u16) -> Result<(), Code> {
    platform::screen().open_viewer(&platform::SeenScreen { name, user: destination.user(), password, port })
}

/// Readies a stream of a device to the screen here, before the stream hears `ok`, so a screen that is off is refused
/// (`screenOff`): a connection to the service on loopback, or the host of ours.
pub fn serve_stream() -> Result<ScreenServe, &'static str> {
    Ok(match platform::screen().host()? {
        ScreenHost::Service(address) => ScreenServe { password: None, serve: serve_stream_to(address)? },
        ScreenHost::Own { password, serve } => ScreenServe { password: Some(password), serve },
    })
}

fn serve_stream_to(address: SocketAddr) -> Result<StreamServe, &'static str> {
    let server = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(|_| "screenOff")?;
    Ok(Box::new(move |stream: Duplex| {
        let (Ok(reader), Ok(writer)) = (stream.try_clone(), stream.try_clone()) else {
            stream.end();
            return;
        };
        splice(server, DeviceStream { reader: Box::new(reader), writer: Box::new(HalfClose(writer)), end: Arc::new(End(stream)) });
    }))
}

/// The writing half of a stream: dropping it ends the input of the other side.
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
struct End(Duplex);

impl StreamEnd for End {
    fn close(&self) {
        self.0.end();
    }
}

/// Copies a TCP connection and a stream both ways, each direction apart. The end of one direction
/// ends the writing of the other side; a broken one ends both.
fn splice(tcp: TcpStream, stream: DeviceStream) {
    let DeviceStream { mut reader, writer, end } = stream;
    let Ok(mut from_tcp) = tcp.try_clone() else {
        end.close();
        return;
    };
    let upload = thread::spawn(move || {
        let mut writer = writer;
        let mut chunk = vec![0u8; 32 * 1024];
        while let Ok(read) = from_tcp.read(&mut chunk) {
            if read == 0 || writer.write_all(&chunk[..read]).and_then(|()| writer.flush()).is_err() {
                break;
            }
        }
    });
    let mut to_tcp = tcp;
    let mut chunk = vec![0u8; 32 * 1024];
    let clean = loop {
        match reader.read(&mut chunk) {
            Ok(0) => break true,
            Ok(read) if to_tcp.write_all(&chunk[..read]).is_ok() => {}
            _ => break false,
        }
    };
    if clean {
        let _ = to_tcp.shutdown(Shutdown::Write);
    } else {
        crate::platform::end_tcp(&to_tcp);
    }
    let _ = upload.join();
    end.close();
    crate::platform::end_tcp(&to_tcp);
}

/// Opens one stream to the screen of the device.
pub type Opener = Arc<dyn Fn() -> Result<DeviceStream, &'static str> + Send + Sync>;
/// Hears once why a listener ended: `idle`, `stopped`, or the refusal of the device.
pub type OnEnd = Box<dyn FnOnce(&'static str) + Send>;

struct Shared {
    opener: Opener,
    idle: Duration,
    stop: AtomicBool,
    open: Mutex<HashMap<u64, TcpStream>>,
    next: AtomicU64,
    quiet_since: Mutex<Instant>,
    on_end: Mutex<Option<OnEnd>>,
    reason: Mutex<&'static str>,
}

impl Shared {
    /// Ends the listener and every connection on it. The first reason stays.
    fn stop(&self, reason: &'static str) {
        if !self.stop.swap(true, Ordering::SeqCst) {
            if let Ok(mut slot) = self.reason.lock() {
                *slot = reason;
            }
        }
        let open: Vec<TcpStream> = self.open.lock().map(|mut open| open.drain().map(|(_, client)| client).collect()).unwrap_or_default();
        for client in open {
            crate::platform::end_tcp(&client);
        }
    }

    fn quiet(&self) -> bool {
        self.open.lock().is_ok_and(|open| open.is_empty()) && self.quiet_since.lock().is_ok_and(|since| since.elapsed() >= self.idle)
    }
}

/// The listener of the screen of one device, on `127.0.0.1` on a port the system gives out.
pub struct Relay {
    shared: Arc<Shared>,
    port: u16,
}

impl Relay {
    pub fn start(opener: Opener, idle: Duration, on_end: OnEnd) -> Result<Self, &'static str> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| "screenOpenFailed")?;
        listener.set_nonblocking(true).map_err(|_| "screenOpenFailed")?;
        let port = listener.local_addr().map_err(|_| "screenOpenFailed")?.port();
        let shared = Arc::new(Shared {
            opener,
            idle,
            stop: AtomicBool::new(false),
            open: Mutex::default(),
            next: AtomicU64::new(0),
            quiet_since: Mutex::new(Instant::now()),
            on_end: Mutex::new(Some(on_end)),
            reason: Mutex::new("idle"),
        });
        let accepting = shared.clone();
        thread::Builder::new()
            .name("screen-relay".into())
            .spawn(move || accept(listener, accepting))
            .map_err(|_| "screenOpenFailed")?;
        Ok(Self { shared, port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn is_up(&self) -> bool {
        !self.shared.stop.load(Ordering::SeqCst)
    }

    /// Ends the listener and every connection on it.
    pub fn stop(&self) {
        self.shared.stop("stopped");
    }

    /// Opens one stream and closes it, so a device that refuses the screen says why before Screen
    /// Sharing opens, and tells the password of a screen that has one of ours. A refusal for access ends the listener.
    pub fn probe(&self) -> Result<Option<String>, &'static str> {
        let answered = (self.shared.opener)().and_then(answer);
        match answered {
            Ok((stream, password)) => {
                stream.end.close();
                Ok(password)
            }
            Err(code) => {
                if lost_access(code) {
                    self.shared.stop(code);
                }
                Err(code)
            }
        }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.shared.stop("stopped");
    }
}

fn lost_access(code: &str) -> bool {
    matches!(code, "notPermitted" | "screenNotAllowed" | "notPaired")
}

fn accept(listener: TcpListener, shared: Arc<Shared>) {
    while !shared.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((client, _)) => {
                let shared = shared.clone();
                thread::spawn(move || serve(client, &shared));
            }
            Err(_) if shared.quiet() => shared.stop("idle"),
            Err(_) => thread::sleep(ACCEPT_INTERVAL),
        }
    }
    drop(listener);
    let reason = shared.reason.lock().map_or("stopped", |reason| *reason);
    if let Some(on_end) = shared.on_end.lock().ok().and_then(|mut slot| slot.take()) {
        on_end(reason);
    }
}

fn serve(client: TcpStream, shared: &Shared) {
    if client.set_nonblocking(false).is_err() {
        return;
    }
    let id = shared.next.fetch_add(1, Ordering::Relaxed);
    {
        let Ok(mut open) = shared.open.lock() else { return };
        if open.len() >= MAX_OPEN || shared.stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(listed) = client.try_clone() else { return };
        open.insert(id, listed);
    }
    match (shared.opener)().and_then(answer) {
        Ok((stream, _)) => splice(client, stream),
        Err(code) => {
            crate::platform::end_tcp(&client);
            if lost_access(code) {
                shared.stop(code);
            }
        }
    }
    if let Ok(mut open) = shared.open.lock() {
        open.remove(&id);
    }
    if let Ok(mut since) = shared.quiet_since.lock() {
        *since = Instant::now();
    }
}

/// Reads the status line of a new stream, byte by byte, so nothing of the screen after it is taken.
/// A device that never answers is cut after `ANSWER_TIMEOUT`. The password comes with a screen that needs one.
fn answer(mut stream: DeviceStream) -> Result<(DeviceStream, Option<String>), &'static str> {
    let (answered, waiting) = mpsc::channel::<()>();
    let watched = stream.end.clone();
    thread::spawn(move || {
        if waiting.recv_timeout(ANSWER_TIMEOUT) == Err(mpsc::RecvTimeoutError::Timeout) {
            watched.close();
        }
    });
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    let complete = loop {
        match stream.reader.read(&mut byte) {
            Ok(1) if byte[0] == b'\n' => break true,
            Ok(1) if line.len() < MAX_ANSWER => line.push(byte[0]),
            _ => break false,
        }
    };
    let _ = answered.send(());
    if !complete {
        let reason = stream.end.reason();
        stream.end.close();
        return Err(reason);
    }
    match stream_status(&line) {
        Ok(password) => Ok((stream, password)),
        Err(code) => {
            stream.end.close();
            Err(code)
        }
    }
}

/// `{"ok":"stream"}`, with the password when there is one, or the word of a refusal that this app knows. Nothing else of
/// its text.
fn stream_status(line: &[u8]) -> Result<Option<String>, &'static str> {
    const KNOWN: &[&str] = &["notPermitted", "notPaired", "screenNotAllowed", "screenOff", "screenLocked", "busy", "streamsFull", "streamInvalid"];
    let value: serde_json::Value = serde_json::from_slice(line).map_err(|_| "screenOpenFailed")?;
    if value.get("ok").and_then(|ok| ok.as_str()) == Some("stream") {
        return Ok(value.get("password").and_then(|password| password.as_str()).map(str::to_owned));
    }
    let code = value.get("error").and_then(|code| code.as_str()).unwrap_or_default();
    Err(KNOWN.iter().find(|known| **known == code).copied().unwrap_or("screenOpenFailed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verdict_names_what_is_still_wrong() {
        let good = ScreenState { on: true, user_allowed: Some(true), ours: false };
        assert_eq!(verdict(good), Ok(()));
        assert_eq!(verdict(ScreenState { user_allowed: None, ..good }), Ok(()));
        assert_eq!(verdict(ScreenState { on: false, ..good }), Err("screenStillOff"));
        assert_eq!(verdict(ScreenState { user_allowed: Some(false), ..good }), Err("userStillNotAllowed"));
    }

    #[test]
    fn nothing_invalid_becomes_an_address() {
        for (user, host) in [
            ("alex", "host/../x"),
            ("alex", "host?x=1"),
            ("alex", "host#x"),
            ("alex", "a@b"),
            ("alex", "-oProxyCommand=x"),
            ("alex", "host name"),
            ("alex", "[1.2.3.4]"),
            ("alex", "fe80::1%en0 x"),
            ("alex", "2001:db8::1%en0"),
            ("a/b", "host"),
            ("a@b", "host"),
            ("a:b", "host"),
            ("-x", "host"),
            ("", "host"),
        ] {
            assert!(Destination::new(user, host, None).is_err(), "{user}@{host}");
        }
    }

    /// A stand-in of the service on loopback: it greets as a VNC server does, then echoes.
    fn fake_vnc() -> SocketAddr {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            for client in listener.incoming() {
                let Ok(mut client) = client else { continue };
                thread::spawn(move || {
                    let _ = client.write_all(b"RFB 003.008\n");
                    let mut chunk = [0u8; 1024];
                    while let Ok(read) = client.read(&mut chunk) {
                        if read == 0 || client.write_all(&chunk[..read]).is_err() {
                            break;
                        }
                    }
                });
            }
        });
        address
    }

    fn device_stream(stream: Duplex) -> DeviceStream {
        DeviceStream {
            reader: Box::new(stream.try_clone().unwrap()),
            writer: Box::new(HalfClose(stream.try_clone().unwrap())),
            end: Arc::new(End(stream)),
        }
    }

    /// The link of a device whose screen is `vnc`: each stream hears `ok` and goes to that server,
    /// or hears `refusal` while one is set.
    fn device(vnc: SocketAddr, refusal: Arc<Mutex<Option<&'static str>>>) -> (Opener, Arc<super::super::mux::Link>) {
        let accept: super::super::mux::Accept = Arc::new(move |mut stream: Duplex| {
            if let Some(code) = *refusal.lock().unwrap() {
                let _ = stream.write_all(format!("{{\"error\":\"{code}\"}}\n").as_bytes());
                return;
            }
            match serve_stream_to(vnc) {
                Ok(serve) => {
                    let _ = stream.write_all(b"{\"ok\":\"stream\"}\n");
                    serve(stream);
                }
                Err(code) => {
                    let _ = stream.write_all(format!("{{\"error\":\"{code}\"}}\n").as_bytes());
                }
            }
        });
        let (opener, server) = super::super::mux::tests::pair(accept);
        let link = opener.clone();
        (Arc::new(move || link.open().map(device_stream)), server)
    }

    fn until(what: &str, check: impl Fn() -> bool) {
        let deadline = Instant::now() + crate::test_support::WAIT_BOUND;
        while !check() {
            assert!(Instant::now() < deadline, "timed out: {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_screen_connection_goes_through_one_stream_to_the_screen_of_the_device_and_ends_when_idle() {
        let (opener, _server) = device(fake_vnc(), Arc::default());
        let (ended, reason) = mpsc::channel();
        let relay = Relay::start(opener, Duration::from_millis(300), Box::new(move |why| ended.send(why).unwrap())).unwrap();
        relay.probe().unwrap();
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port())).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut greeting = [0u8; 12];
        client.read_exact(&mut greeting).unwrap();
        // Nothing of the status line reaches the viewer: it hears the server first.
        assert_eq!(&greeting, b"RFB 003.008\n");
        client.write_all(b"pointer").unwrap();
        let mut back = [0u8; 7];
        client.read_exact(&mut back).unwrap();
        assert_eq!(&back, b"pointer");
        // A second connection at once is a stream of its own.
        let mut second = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port())).unwrap();
        second.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        second.read_exact(&mut greeting).unwrap();
        thread::sleep(Duration::from_millis(500));
        assert!(relay.is_up(), "a listener with connections is not idle");
        drop((client, second));
        assert_eq!(reason.recv_timeout(crate::test_support::WAIT_BOUND), Ok("idle"));
        assert!(!relay.is_up());
        crate::providers::gateway::tests::assert_unserved(relay.port());
    }

    #[test]
    fn a_device_that_refuses_the_screen_ends_the_listener_and_its_connections() {
        let refusal = Arc::new(Mutex::new(Some("screenNotAllowed")));
        let (opener, _server) = device(fake_vnc(), refusal.clone());
        let (ended, reason) = mpsc::channel();
        let relay = Relay::start(opener.clone(), IDLE, Box::new(move |why| ended.send(why).unwrap())).unwrap();
        assert_eq!(relay.probe(), Err("screenNotAllowed"));
        assert_eq!(reason.recv_timeout(crate::test_support::WAIT_BOUND), Ok("screenNotAllowed"));
        assert!(!relay.is_up());

        // Control that goes while a screen is open ends it at the next stream.
        *refusal.lock().unwrap() = None;
        let (ended, reason) = mpsc::channel();
        let relay = Relay::start(opener, IDLE, Box::new(move |why| ended.send(why).unwrap())).unwrap();
        let mut open = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port())).unwrap();
        open.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut greeting = [0u8; 12];
        open.read_exact(&mut greeting).unwrap();
        *refusal.lock().unwrap() = Some("notPermitted");
        let refused = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port())).unwrap();
        drop(refused);
        assert_eq!(reason.recv_timeout(crate::test_support::WAIT_BOUND), Ok("notPermitted"));
        let mut rest = Vec::new();
        assert!(open.read_to_end(&mut rest).is_ok(), "the open connection ends");
        until("ended", || !relay.is_up());
    }

    #[test]
    fn a_screen_that_is_off_is_refused_and_a_stopped_listener_says_so() {
        let closed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap();
        assert_eq!(serve_stream_to(closed).err(), Some("screenOff"));
        let (opener, _server) = device(closed, Arc::default());
        let (ended, reason) = mpsc::channel();
        let relay = Relay::start(opener, IDLE, Box::new(move |why| ended.send(why).unwrap())).unwrap();
        // Off is no loss of access: the listener stays for the person to try again.
        assert_eq!(relay.probe(), Err("screenOff"));
        assert!(relay.is_up());
        relay.stop();
        assert_eq!(reason.recv_timeout(crate::test_support::WAIT_BOUND), Ok("stopped"));
    }

    #[test]
    fn only_known_words_of_a_refusal_come_through() {
        assert_eq!(stream_status(br#"{"ok":"stream"}"#), Ok(None));
        assert_eq!(stream_status(br#"{"ok":"stream","password":"aB3dE6gH"}"#), Ok(Some("aB3dE6gH".into())));
        assert_eq!(stream_status(br#"{"ok":"shell"}"#), Err("screenOpenFailed"));
        assert_eq!(stream_status(br#"{"error":"screenOff","x":"<b>"}"#), Err("screenOff"));
        assert_eq!(stream_status(br#"{"error":"<script>"}"#), Err("screenOpenFailed"));
        assert_eq!(stream_status(b"RFB 003.008"), Err("screenOpenFailed"));
    }
}
