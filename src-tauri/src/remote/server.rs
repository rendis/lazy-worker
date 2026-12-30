//! The socket that the helper connects to, and the one place where a remote request meets the dispatcher.
//!
//! The helper speaks for a peer, but the peer is only a claim. Every request looks the peer up
//! again, so a removed or downgraded device loses access on its next request, on the same open
//! connection. The socket answers only our own user.

use crate::platform::{self, LocalListener, LocalStream};
use super::{
    askpass,
    device_key::Secret,
    identity::DeviceId,
    log::{Entry, Log},
    pake::SESSION_TIMEOUT,
    pairing::{Dialed, Pairing},
    peer_is_this_user,
    peers::Peers,
    wire::{error_line, read_line, LineError, Opening, MAX_DISPATCH_LINE, MAX_OPENING_LINE, MAX_REQUEST_LINE},
};
use crate::capabilities::Capability;
use crate::platform::{Duplex, Processes};
use crate::dispatch::{Origin, PeerId, Permissions, Request};
use serde::Deserialize;
use serde_json::Value;
use zeroize::Zeroizing;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufReader, Cursor, Read, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// When a device last moved a chunk of a file here (Files or Mailbox), in seconds since the Unix epoch. A transfer
/// sends one every moment, so a recent one means that a transfer runs and a restart would cut it.
static LAST_CHUNK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Whether a device moved a chunk of a file here in the last `seconds`.
pub fn chunk_within(now: u64, seconds: u64) -> bool {
    now.saturating_sub(LAST_CHUNK.load(Ordering::Relaxed)) < seconds
}

/// Every connection of the app socket at once. A device may hold dozens of Pass-through tunnels too.
pub const MAX_CONNECTIONS: usize = 160;
/// Open connections that one paired device may have.
const MAX_PER_PEER: usize = 4;
/// Open shell sessions that one paired device may have. They count apart from the connections above.
const MAX_SHELLS_PER_PEER: usize = 2;
/// Open links that one paired device may have: one for each service it reaches here, or that its hub
/// shares (`stream::StreamName`). They count apart too. Each link carries at most `mux::MAX_STREAMS`
/// requests or tunnels at once.
pub const MAX_STREAMS_PER_PEER: usize = 64;
/// Terminal shells that this device may have open at once on one device that it controls.
const MAX_TERMINALS_PER_DEVICE: usize = 8;
/// Open screen links that one paired device may have: its one link, and a new one that replaces it.
const MAX_SCREENS_PER_PEER: usize = 2;
/// Open links to applications that one paired device may have: its one link, and a new one that replaces it. It
/// also bounds the applications it shows at once (`super::mirror::Served`), because each one is a program here.
pub const MAX_MIRRORS_PER_PEER: usize = 4;
/// For every write to a stream. An answer that streams waits on the client of the other device.
const STREAM_WRITE: Duration = Duration::from_secs(60);
/// Pairing connections at once. The pairing session takes one slot too.
const MAX_PAIRING: usize = 1;

/// The times that bound a connection. A test may use shorter ones.
#[derive(Clone, Copy)]
struct Limits {
    /// From connect to the end of the hello line.
    hello: Duration,
    /// From the hello to the start message of a pairing.
    start: Duration,
    /// A whole pairing session, from the hello.
    session: Duration,
    /// Between request lines.
    idle: Duration,
    /// From the first byte of a request line to its end.
    line: Duration,
    /// For every write to the peer.
    write: Duration,
}

const LIMITS: Limits = Limits {
    hello: Duration::from_secs(10),
    start: Duration::from_secs(10),
    session: SESSION_TIMEOUT,
    idle: Duration::from_secs(10 * 60),
    line: Duration::from_secs(30),
    write: Duration::from_secs(10),
};
const MAX_RESPONSE: usize = 1024 * 1024;

/// Runs one request for an origin. The app runs the same dispatcher as the webview does.
pub trait Handler: Send + Sync + 'static {
    fn handle(&self, origin: Origin, request: Request) -> Result<Value, &'static str>;

    /// A shell session of a peer began, or ended. The default does nothing.
    fn shell_started(&self, _peer: &str) {}
    fn shell_ended(&self, _peer: &str) {}

    /// Opens a terminal shell on the device `peer`, which this one controls, for a valid token, and
    /// answers what relays it to the program of the terminal. See `attach`. The default refuses.
    fn attach(&self, _peer: &str, _token: &str) -> Result<StreamServe, &'static str> {
        Err("shellUnavailable")
    }

    /// The passphrase of the device key for an `ssh` of this app, or why it is refused. See
    /// `askpass::answer`. The default refuses.
    fn askpass(&self, _caller: Option<&askpass::Caller>, _prompt: &str) -> Result<Secret, &'static str> {
        Err("askpassNoKey")
    }

    /// Readies a stream of a peer to the provider server `server` here, whose grant the socket
    /// checked, and answers what serves it. The default refuses.
    fn provider_stream(&self, _peer: &str, _server: &str) -> Result<StreamServe, &'static str> {
        Err("providerInvalid")
    }

    /// Readies a stream of a peer to the Pass-through here, which serves it while it is on. The
    /// default refuses.
    fn pass_through_stream(&self, _peer: &str) -> Result<StreamServe, &'static str> {
        Err("passThroughOff")
    }

    /// Readies the link that the hub `peer`, which controls this device, opened for its `service`:
    /// what holds it while apps here open streams in it (`super::hub_channels`). The default refuses.
    fn hub_link(&self, _peer: &str, _service: &super::stream::Service) -> Result<StreamServe, &'static str> {
        Err("hubUnavailable")
    }

    /// Whether this device controls `peer` through a link that `peer` keeps open to it
    /// (`super::control_link`), so that device may open it. The default says no.
    fn controls_held(&self, _peer: &str) -> bool {
        false
    }

    /// Whether the person here keeps the provider server `server` back from `peer`, a device that this one also
    /// controls and shares its services with. The default says no.
    fn keeps_provider_back(&self, _peer: &str, _server: &str) -> bool {
        false
    }

    /// What runs a shell of this device for a controller that no helper serves.
    fn shell_host(&self) -> Arc<dyn platform::ShellHost> {
        platform::shell_host()
    }

    /// Readies a stream of a peer to Screen Sharing here, which serves it while macOS listens. The
    /// default refuses.
    fn screen_stream(&self, _peer: &str) -> Result<ScreenServe, &'static str> {
        Err("screenOff")
    }

    /// Readies a stream of a peer that uses one application of this device (`super::mirror`): it reads its
    /// request line, and shares the application. The default refuses.
    fn mirror_stream(&self, _peer: &str) -> Result<StreamServe, &'static str> {
        Err("appMirrorUnsupported")
    }

    /// Whether the kernel confirms what the process at the other end of the socket (`caller`)
    /// claims to be (`askpass::verify`), and sshd the key of its line (`askpass::confirm`), or the
    /// code of the refusal. A test that runs the helper in its own process, or under an sshd of its
    /// own, says so.
    fn confirms(&self, caller: Option<&askpass::Caller>, claim: askpass::Claim) -> Result<(), &'static str> {
        askpass::check(caller, claim)
    }
}

/// Serves one stream on its app socket connection until the answer ends.
pub type StreamServe = Box<dyn FnOnce(Duplex) + Send>;

/// What serves the screen, with the password that its viewer needs when the screen is ours (`platform::ScreenHost`).
pub struct ScreenServe {
    pub password: Option<String>,
    pub serve: StreamServe,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    hello: HelloBody,
}

/// A paired device names itself with `peer`. A device that is pairing says `pair: true`. A peer
/// that wants a shell adds `shell: true`, and one that opens a stream names it in `stream`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HelloBody {
    peer: Option<String>,
    pair: Option<bool>,
    /// A pairing where the device that shows the code dialed this one (`super::pair_held`).
    pair_held: Option<bool>,
    shell: Option<bool>,
    /// The prompt of an `ssh` of this app that needs the passphrase of the device key.
    askpass: Option<String>,
    /// A terminal shell that the person here started, with its token.
    attach: Option<AttachBody>,
    /// A stream to a service here, such as `provider:<id>`. See `super::stream`.
    stream: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachBody {
    peer: String,
    token: String,
}

/// The registered name of a pairing connection. It is not a device id, so it never matches a peer.
const PAIRING_CONNECTION: &str = "pairing";

/// A stream that ends its reads at a fixed time, whatever the other side does. Until the first
/// line is complete it also ends them at `first_line`.
struct Deadlined {
    stream: Duplex,
    deadline: Instant,
    first_line: Option<Instant>,
}

impl Read for Deadlined {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let limit = self.first_line.map_or(self.deadline, |at| at.min(self.deadline));
        let left = limit.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        let count = self.stream.read(buffer)?;
        if buffer[..count].contains(&b'\n') {
            self.first_line = None;
        }
        Ok(count)
    }
}

/// A stream with two read limits: `idle` while no line has begun, and `line` from the first
/// byte of a line to its end, so a slow drip is cut.
struct Dripped {
    stream: Duplex,
    idle: Duration,
    line: Duration,
    /// When the line that is now partly read began.
    began: Option<Instant>,
}

/// Where the line stands after `chunk`: when the line now partly read began, if there is one.
fn line_began(began: Option<Instant>, chunk: &[u8], now: Instant) -> Option<Instant> {
    match chunk.iter().rposition(|&byte| byte == b'\n') {
        // The chunk ends a line. What follows the last end mark begins the next one.
        Some(last) => (last + 1 < chunk.len()).then_some(now),
        None if chunk.is_empty() => began,
        None => began.or(Some(now)),
    }
}

impl Read for Dripped {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let wait = match self.began {
            Some(began) => self.line.saturating_sub(began.elapsed()),
            None => self.idle,
        };
        if wait.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(wait))?;
        let count = self.stream.read(buffer)?;
        self.began = line_began(self.began, &buffer[..count], Instant::now());
        Ok(count)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    request: Value,
}

/// What a listed connection is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Requests,
    Shell,
    Stream,
    /// A screen link, which losing Screen ends on its own.
    Screen,
    /// A link to the applications of this device, which losing Use applications ends on its own.
    Mirror,
    /// A terminal shell of this app on a device that it controls, named by that device.
    Terminal,
    /// The link that a device keeps open so that this one controls it. Nothing that it may do here covers it.
    Control,
}

/// One listed connection. A shell session and a stream are listed too, so that revoking, cutting,
/// or removing ends them.
struct Open {
    peer: String,
    stream: LocalStream,
    kind: Use,
}

#[derive(Default)]
struct Connections {
    next: u64,
    open: HashMap<u64, Open>,
}

struct Shared {
    peers: Arc<Peers>,
    log: Arc<Log>,
    pairing: Arc<Pairing>,
    handler: Box<dyn Handler>,
    /// Names the process at the other end of a connection.
    processes: Arc<dyn Processes>,
    limits: Limits,
    connections: Mutex<Connections>,
    live: AtomicUsize,
    stopped: AtomicBool,
}

pub struct Server {
    shared: Arc<Shared>,
    path: PathBuf,
}

/// Frees the slot of a connection when its thread ends, however it ends.
struct Slot {
    shared: Arc<Shared>,
    id: Option<u64>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            self.shared.lock().open.remove(&id);
        }
        self.shared.live.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Connections> {
        self.connections
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

/// The `command` tag of a request. Nothing else of the request is ever recorded.
fn command_name(request: &Value) -> String {
    request
        .get("command")
        .and_then(Value::as_str)
        .filter(|name| name.len() <= 48 && name.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .unwrap_or("unknown")
        .to_owned()
}

impl Server {
    /// Binds the socket and starts the accept thread. A path that is too long, or a leftover
    /// that is not ours, stops it, and the app then reports why.
    pub fn start(
        path: PathBuf,
        peers: Arc<Peers>,
        log: Arc<Log>,
        pairing: Arc<Pairing>,
        handler: impl Handler,
        processes: Arc<dyn Processes>,
    ) -> Result<Self, &'static str> {
        Self::start_with(path, peers, log, pairing, handler, processes, LIMITS)
    }

    fn start_with(
        path: PathBuf,
        peers: Arc<Peers>,
        log: Arc<Log>,
        pairing: Arc<Pairing>,
        handler: impl Handler,
        processes: Arc<dyn Processes>,
        limits: Limits,
    ) -> Result<Self, &'static str> {
        let directory = path.parent().ok_or_else(crate::journal::missing("remoteIo"))?;
        let name = path.file_name().and_then(|name| name.to_str()).ok_or_else(crate::journal::missing("remoteIo"))?;
        crate::platform::channel_path(directory, name)?;
        let meta = fs::symlink_metadata(directory).map_err(crate::journal::because_io("remoteIo"))?;
        if !meta.is_dir() || platform::check_private(directory).is_err() {
            return Err("remoteDirInvalid");
        }
        match platform::is_our_channel(&path) {
            // A socket that a past run left.
            Ok(true) => {
                fs::remove_file(&path).map_err(crate::journal::because_io("remoteIo"))?;
            }
            Ok(_) => return Err("socketPathBusy"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("remoteIo"),
        }
        let listener = LocalListener::bind(&path).map_err(|_| "socketBindFailed")?;
        crate::platform::make_private(&path).map_err(crate::journal::because_io("remoteIo"))?;
        let shared = Arc::new(Shared {
            peers,
            log,
            pairing,
            handler: Box::new(handler),
            processes,
            limits,
            connections: Mutex::new(Connections::default()),
            live: AtomicUsize::new(0),
            stopped: AtomicBool::new(false),
        });
        let accepting = shared.clone();
        thread::Builder::new()
            .name("remote-accept".into())
            .spawn(move || accept(listener, accepting))
            .map_err(crate::journal::because_io("remoteIo"))?;
        Ok(Self { shared, path })
    }

    /// Ends every open connection of one peer at once.
    pub fn close_peer(&self, id: &str) {
        for open in self.shared.lock().open.values() {
            if open.peer == id {
                let _ = open.stream.shutdown(std::net::Shutdown::Both);
            }
        }
    }

    /// Ends the shell sessions of one peer and leaves its other connections open.
    pub fn close_shell(&self, id: &str) {
        self.close_kind(id, Use::Shell);
    }

    /// Ends the terminal shells that this app opened on a device it controls, when it is removed.
    pub fn close_terminals(&self, id: &str) {
        self.close_kind(id, Use::Terminal);
    }

    /// Ends the screen links of one peer, when it loses Screen.
    pub fn close_screens(&self, id: &str) {
        self.close_kind(id, Use::Screen);
    }

    /// Ends the application links of one peer, when it loses Use applications.
    pub fn close_mirrors(&self, id: &str) {
        self.close_kind(id, Use::Mirror);
    }

    /// Ends the links of one peer to the services here and of its hub, when it loses a capability
    /// that they use. The screen has its own permission.
    pub fn close_links(&self, id: &str) {
        self.close_kind(id, Use::Stream);
    }

    fn close_kind(&self, id: &str, kind: Use) {
        for open in self.shared.lock().open.values() {
            if open.kind == kind && open.peer == id {
                let _ = open.stream.shutdown(std::net::Shutdown::Both);
            }
        }
    }

    pub fn close_all(&self) {
        for open in self.shared.lock().open.values() {
            let _ = open.stream.shutdown(std::net::Shutdown::Both);
        }
    }

    /// The ids of the peers that have a connection now.
    pub fn connected(&self) -> HashSet<String> {
        self.shared
            .lock()
            .open
            .values()
            .filter(|open| open.kind == Use::Requests)
            .map(|open| open.peer.clone())
            .collect()
    }

    /// Serves one session of the device `id`, which controls this one, on a stream of the link that this
    /// device keeps open to it (`super::control_link`). It says what it is for in its first line, as a
    /// session over SSH does, and has the same checks, limits, log, and ends as one of the app socket.
    pub fn serve_control(&self, id: &str, stream: Duplex) {
        control(&self.shared, id, stream);
    }

    /// Ends the connections and removes the socket.
    pub fn stop(&self) {
        self.shared.stopped.store(true, Ordering::SeqCst);
        self.close_all();
        let _ = fs::remove_file(&self.path);
        // A connection wakes the accept thread, so it sees the flag and ends.
        let _ = LocalStream::connect(&self.path);
    }
}

fn accept(listener: LocalListener, shared: Arc<Shared>) {
    for stream in listener.incoming() {
        if shared.stopped.load(Ordering::SeqCst) {
            break;
        }
        let Ok(stream) = stream else { continue };
        if shared.live.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            shared.live.fetch_sub(1, Ordering::SeqCst);
            let mut stream = stream;
            let _ = stream.set_write_timeout(Some(shared.limits.write));
            let _ = stream.write_all(error_line("busy").as_bytes());
            continue;
        }
        let slot = Slot {
            shared: shared.clone(),
            id: None,
        };
        let spawned = thread::Builder::new()
            .name("remote-connection".into())
            .spawn(move || connection(stream, slot));
        if spawned.is_err() {
            // The closure, and with it the slot, is dropped, which frees the count.
        }
    }
}

/// Lists the connection, so that cutting a device or stopping the server ends it. A name that
/// has `max` connections already is refused, and the check and the listing are one step.
fn register(
    shared: &Shared,
    slot: &mut Slot,
    name: &str,
    max: usize,
    stream: LocalStream,
    kind: Use,
) -> Result<(), ()> {
    let mut open = shared.lock();
    let same = |open: &&Open| open.peer == name && open.kind == kind;
    if open.open.values().filter(same).count() >= max {
        return Err(());
    }
    open.next += 1;
    let key = open.next;
    open.open.insert(
        key,
        Open {
            peer: name.to_owned(),
            stream,
            kind,
        },
    );
    slot.id = Some(key);
    Ok(())
}

/// Runs one pairing session. It has `limits.session` in all, from the hello, and its start
/// message must come within `limits.start`.
fn serve_pairing(reader: BufReader<Dripped>, mut writer: LocalStream, shared: &Shared, dialed: Dialed) {
    // The start message may have come in the same read as the hello, so keep what is buffered.
    let buffered = reader.buffer().to_vec();
    let stream = reader.into_inner().stream;
    let now = Instant::now();
    let limits = shared.limits;
    let first_line = (!buffered.contains(&b'\n')).then(|| now + limits.start);
    let _ = writer.set_write_timeout(Some(limits.write));
    let mut input = BufReader::new(Cursor::new(buffered).chain(Deadlined {
        stream,
        deadline: now + limits.session,
        first_line,
    }));
    shared.pairing.serve(&mut input, &mut writer, dialed);
}

/// A shell session that the grant of a peer covers: listed, so that the end of the grant ends it, and
/// logged. Its end is logged when this goes.
struct ShellSession<'a> {
    shared: &'a Shared,
    id: &'a str,
    name: String,
}

impl<'a> ShellSession<'a> {
    /// Begins one only while the grant of the peer lasts now, or answers why not. The app ends its
    /// connection when the grant ends, when the peer is removed, when all access is cut, or when it quits.
    fn begin(shared: &'a Shared, slot: &mut Slot, id: &'a str, registered: LocalStream) -> Result<Self, &'static str> {
        let granted = || shared.peers.get(id).filter(|peer| peer.permissions.shell);
        let refused = |name: Option<&str>, code: &'static str| {
            let _ = shared.log.append(&Entry::new(Some(id), name, "shellStart", code));
            Err(code)
        };
        let Some(peer) = granted() else {
            return refused(shared.peers.get(id).map(|peer| peer.name).as_deref(), "notPermitted");
        };
        if register(shared, slot, id, MAX_SHELLS_PER_PEER, registered, Use::Shell).is_err() {
            return refused(Some(&peer.name), "busy");
        }
        // A grant that ended between the check and the listing would have missed the call that
        // closes the sessions. The grant is read again now that the session is listed.
        if granted().is_none() {
            return refused(Some(&peer.name), "notPermitted");
        }
        // The start is recorded before the other side hears `ok`, so no shell runs without its line in the log.
        let _ = shared.log.append(&Entry::new(Some(id), Some(&peer.name), "shellStart", "ok"));
        shared.handler.shell_started(id);
        Ok(Self { shared, id, name: peer.name })
    }
}

impl Drop for ShellSession<'_> {
    fn drop(&mut self) {
        let name = self.shared.peers.get(self.id).map_or_else(|| self.name.clone(), |peer| peer.name);
        self.shared.handler.shell_ended(self.id);
        let _ = self.shared.log.append(&Entry::new(Some(self.id), Some(&name), "shellEnd", "ok"));
    }
}

/// Keeps a shell session of the helper open: the helper runs the shell, and holds the connection until
/// it or the app ends it.
fn serve_shell(mut reader: BufReader<Dripped>, mut writer: LocalStream, registered: LocalStream, slot: &mut Slot, shared: &Shared, id: &str) {
    let _session = match ShellSession::begin(shared, slot, id, registered) {
        Ok(session) => session,
        Err(code) => {
            let _ = writer.write_all(error_line(code).as_bytes());
            return;
        }
    };
    let stream = &mut reader.get_mut().stream;
    if writer.write_all(b"{\"ok\":\"shell\"}\n").is_ok() {
        // The helper sends nothing during a session. The read ends when either side closes the socket.
        let _ = stream.set_read_timeout(None);
        let mut sink = [0u8; 256];
        while matches!(stream.read(&mut sink), Ok(count) if count > 0) {}
    }
}

/// Serves one session of a controller on a stream of the link that this device keeps open to it. No
/// helper stands between: the link came from this app itself, to the host whose key was bound at pairing.
fn control(shared: &Arc<Shared>, id: &str, stream: Duplex) {
    let (Ok(writer), Ok(registered)) = (stream.try_clone(), stream.try_clone()) else { return };
    let (mut writer, registered) = (writer.into_inner(), registered.into_inner());
    let limits = shared.limits;
    let _ = writer.set_write_timeout(Some(limits.write));
    let reply = |writer: &mut LocalStream, code: &str| {
        let _ = writer.write_all(error_line(code).as_bytes());
    };
    let live = shared.live.fetch_add(1, Ordering::SeqCst);
    let mut slot = Slot { shared: shared.clone(), id: None };
    if live >= MAX_CONNECTIONS {
        return reply(&mut writer, "busy");
    }
    if shared.stopped.load(Ordering::SeqCst) || shared.peers.get(id).is_none() {
        return reply(&mut writer, "notPaired");
    }
    let mut reader = BufReader::new(Dripped { stream, idle: limits.hello, line: limits.hello, began: None });
    let opening = match read_line(&mut reader, MAX_OPENING_LINE) {
        Ok(Some(line)) => Opening::parse(&line),
        Err(LineError::TooLong) => None,
        _ => return,
    };
    match opening {
        Some(Opening::Dispatch) => {
            if register(shared, &mut slot, id, MAX_PER_PEER, registered, Use::Requests).is_err() {
                return reply(&mut writer, "busy");
            }
            serve_requests(reader, writer, shared, id);
        }
        Some(Opening::Shell) => {
            let _session = match ShellSession::begin(shared, &mut slot, id, registered) {
                Ok(session) => session,
                Err(code) => return reply(&mut writer, code),
            };
            let _ = writer.set_write_timeout(Some(STREAM_WRITE));
            let buffered = reader.buffer().to_vec();
            let stream = reader.into_inner().stream;
            let _ = stream.set_read_timeout(None);
            let Ok(whole) = stream.try_clone() else { return reply(&mut writer, "shellUnavailable") };
            super::control_link::run_shell(&*shared.handler.shell_host(), Cursor::new(buffered).chain(stream), writer);
            // The thread that reads the input holds the stream until it ends.
            whole.end();
        }
        Some(Opening::Stream(name)) => serve_stream(reader, writer, registered, &mut slot, shared, id, (Some(name), Caller::Link)),
        _ => reply(&mut writer, "commandNotAllowed"),
    }
}

/// Who brought a session to this app.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Caller {
    /// The helper that sshd started, over the socket of the app. The kernel names it, and it is checked.
    Socket,
    /// The device at the other end of a link that this app opened itself, to the host key that pairing bound.
    Link,
}

/// Serves one link of a peer: to a provider server or the Pass-through of this device, or the link
/// of the hub that controls this device. It answers `ok` only while this peer has Control, and only
/// to this app's own program. The link to a service here carries one stream for each request or
/// tunnel of the peer (`super::mux`), and each is checked again and served on its own. The app ends
/// the link, and every stream in it, when its capability goes, when the peer is removed, when all access is
/// cut, or when it quits. Every refusal is a security event, and every stream an activity event,
/// with the server id and nothing else.
fn serve_stream(
    reader: BufReader<Dripped>,
    mut writer: LocalStream,
    registered: LocalStream,
    slot: &mut Slot,
    shared: &Arc<Shared>,
    id: &str,
    (name, caller): (Option<super::stream::StreamName>, Caller),
) {
    use super::stream::{Service, StreamName};
    let (used, refused) = match name {
        Some(StreamName::Link(Service::PassThrough)) => ("passThroughStream", "passThroughStreamRefused"),
        Some(StreamName::Link(Service::Screen)) => ("screenStream", "screenStreamRefused"),
        Some(StreamName::Link(Service::UseApplication)) => ("appMirrorStream", "appMirrorStreamRefused"),
        Some(StreamName::HubLink(_)) => ("", "hubChannelRefused"),
        _ => ("providerStream", "providerStreamRefused"),
    };
    let server = match &name {
        Some(StreamName::Link(Service::Provider(server))) => server.clone(),
        Some(StreamName::HubLink(service)) => service.argument(),
        _ => String::new(),
    };
    let refuse = |writer: &mut LocalStream, code: &str| refuse_stream(shared, writer, id, refused, &server, code);
    let Some(name) = name else {
        return refuse(&mut writer, "streamInvalid");
    };
    // The helper sends nothing before it hears `ok`.
    if !reader.buffer().is_empty() {
        return refuse(&mut writer, "badHello");
    }
    if caller == Caller::Socket {
        let key = shared.peers.get(id).map(|peer| peer.public_key).unwrap_or_default();
        match confirms(shared, &registered, askpass::Claim::Peer { id, key: &key }) {
            Ok(()) => {}
            Err("peerCaller") => return refuse(&mut writer, "streamCaller"),
            Err(code) => return refuse(&mut writer, code),
        }
    }
    // Providers covers the provider servers of this device, Pass-through its Pass-through, and
    // Screen its screen. The link of a hub comes only from a device whose level here grants Hub.
    let (linked, hub) = match &name {
        StreamName::Link(service) => (service.clone(), false),
        StreamName::HubLink(service) => (service.clone(), true),
    };
    if let Err(code) = granted_for(shared, id, &linked, hub) {
        return refuse(&mut writer, code);
    }
    let Ok(listed) = registered.try_clone() else { return refuse(&mut writer, "remoteUnavailable") };
    let (max, kind) = match linked {
        Service::Screen => (MAX_SCREENS_PER_PEER, Use::Screen),
        Service::UseApplication => (MAX_MIRRORS_PER_PEER, Use::Mirror),
        Service::Control => (MAX_STREAMS_PER_PEER, Use::Control),
        _ => (MAX_STREAMS_PER_PEER, Use::Stream),
    };
    if register(shared, slot, id, max, listed, kind).is_err() {
        return refuse(&mut writer, "busy");
    }
    // Access that went between the check and the listing would have missed the call that closes
    // the streams. It is read again now that the link is listed.
    if let Err(code) = granted_for(shared, id, &linked, hub) {
        return refuse(&mut writer, code);
    }
    let service = match name {
        StreamName::Link(service) => service,
        StreamName::HubLink(service) => {
            let serve = match shared.handler.hub_link(id, &service) {
                Ok(serve) => serve,
                Err(code) => return refuse(&mut writer, code),
            };
            if writer.write_all(b"{\"ok\":\"stream\"}\n").is_ok() {
                // The link of a hub carries many connections, and the hub logs each one it serves.
                serve(reader.into_inner().stream);
            }
            return;
        }
    };
    if writer.write_all(b"{\"ok\":\"stream\"}\n").is_err() {
        return;
    }
    let (owner, served) = (shared.clone(), id.to_owned());
    let accept: super::mux::Accept = Arc::new(move |stream| serve_link_stream(&owner, &served, &service, stream, used, refused));
    if let Ok(link) = super::mux::Link::start(reader.into_inner().stream.into_inner(), Some(accept)) {
        link.wait();
    }
}

/// The capability that a link needs, as the level of the peer grants it now, or for the screen
/// Screen, which only the person here sets. `hub` is the link of a hub to this device.
fn granted_for(shared: &Shared, id: &str, service: &super::stream::Service, hub: bool) -> Result<(), &'static str> {
    use super::stream::Service;
    let peer = shared.peers.get(id).ok_or("notPermitted")?;
    let capability = match service {
        Service::Control if hub && shared.handler.controls_held(id) => return Ok(()),
        Service::Control => return Err("notPermitted"),
        _ if hub => Capability::Hub,
        Service::PassThrough => Capability::PassThrough,
        Service::Provider(server) if shared.handler.keeps_provider_back(id, server) => return Err("notPermitted"),
        Service::Provider(_) => Capability::Providers,
        Service::Screen if peer.permissions.allows(Capability::Screen) => return Ok(()),
        Service::Screen => return Err("screenNotAllowed"),
        Service::UseApplication => Capability::UseApplications,
        // A bridged service reaches a device only on the link of its hub, which Hub covers above.
        Service::Bridged { .. } => return Err("notPermitted"),
    };
    if peer.permissions.allows(capability) {
        Ok(())
    } else if capability == Capability::UseApplications {
        Err("useApplicationsNotAllowed")
    } else {
        Err("notPermitted")
    }
}

/// Refuses a link or a stream: its error line, and a security event with the server id only.
fn refuse_stream(shared: &Shared, writer: &mut impl Write, id: &str, refused: &str, server: &str, code: &str) {
    let name = shared.peers.get(id).map(|peer| peer.name);
    let entry = Entry::new(Some(id), name.as_deref(), refused, code);
    let _ = shared.log.append(&if server.is_empty() { entry } else { entry.with_detail(server) });
    let _ = writer.write_all(error_line(code).as_bytes());
}

/// Serves one stream on the link of a peer to a service here: its capability again, the service on, one
/// status line, and then the request and its answer, or one tunnel.
fn serve_link_stream(shared: &Shared, id: &str, service: &super::stream::Service, mut stream: Duplex, used: &str, refused: &str) {
    use super::stream::Service;
    let server = match service {
        Service::Provider(server) => server.as_str(),
        Service::PassThrough | Service::Screen | Service::UseApplication | Service::Control | Service::Bridged { .. } => "",
    };
    if let Err(code) = granted_for(shared, id, service, false) {
        return refuse_stream(shared, &mut stream, id, refused, server, code);
    }
    let mut ok = serde_json::json!({ "ok": "stream" });
    let serve = match service {
        Service::Provider(server) => shared.handler.provider_stream(id, server),
        Service::PassThrough => shared.handler.pass_through_stream(id),
        Service::Screen => shared.handler.screen_stream(id).map(|screen| {
            if let Some(password) = screen.password {
                ok["password"] = password.into();
            }
            screen.serve
        }),
        Service::UseApplication => shared.handler.mirror_stream(id),
        // Names of a hub link only, which `StreamName::parse` keeps.
        Service::Control | Service::Bridged { .. } => Err("streamInvalid"),
    };
    let serve = match serve {
        Ok(serve) => serve,
        Err(code) => return refuse_stream(shared, &mut stream, id, refused, server, code),
    };
    let _ = stream.set_write_timeout(Some(STREAM_WRITE));
    if stream.write_all(format!("{ok}\n").as_bytes()).is_err() {
        return;
    }
    let name = shared.peers.get(id).map(|peer| peer.name);
    let entry = Entry::new(Some(id), name.as_deref(), used, "ok");
    let _ = shared.log.append(&if server.is_empty() { entry } else { entry.with_detail(server) });
    serve(stream);
}

/// Answers the passphrase of the device key, only to a caller that the kernel names as our own
/// program under our own ssh. A refusal is a security event.
fn serve_askpass(writer: &mut LocalStream, shared: &Shared, prompt: &str) {
    let caller = askpass::caller(&*shared.processes, writer);
    match shared.handler.askpass(caller.as_ref(), prompt) {
        Ok(passphrase) => {
            let line = Zeroizing::new(format!("{}\n", serde_json::json!({ "ok": passphrase.as_str() })));
            let _ = writer.write_all(line.as_bytes());
        }
        Err(code) => {
            let _ = shared.log.append(&Entry::new(None, None, "askpassRefused", code));
            let _ = writer.write_all(error_line(code).as_bytes());
        }
    }
}

/// Opens a terminal shell for this app's own program with a valid token, and relays it until the
/// program or the shell ends. It is listed under its device, so removing the device or stopping
/// the app ends it. A refusal is a security event.
fn serve_attach(reader: BufReader<Dripped>, mut writer: LocalStream, registered: LocalStream, slot: &mut Slot, shared: &Shared, attach: &AttachBody) {
    let refuse = |writer: &mut LocalStream, code: &str| {
        let _ = shared.log.append(&Entry::new(None, None, "shellAttachRefused", code));
        let _ = writer.write_all(error_line(code).as_bytes());
    };
    // The program sends nothing before it hears `ok`.
    if !reader.buffer().is_empty() {
        return refuse(&mut writer, "badHello");
    }
    if confirms(shared, &writer, askpass::Claim::Attach).is_err() {
        return refuse(&mut writer, "shellCaller");
    }
    let Ok(listed) = registered.try_clone() else { return refuse(&mut writer, "shellUnavailable") };
    if DeviceId::parse(&attach.peer).is_err() {
        return refuse(&mut writer, "shellTokenInvalid");
    }
    if register(shared, slot, &attach.peer, MAX_TERMINALS_PER_DEVICE, listed, Use::Terminal).is_err() {
        return refuse(&mut writer, "busy");
    }
    let serve = match shared.handler.attach(&attach.peer, &attach.token) {
        Ok(serve) => serve,
        Err(code) => return refuse(&mut writer, code),
    };
    if writer.write_all(format!("{}\n", super::attach::OPENED).as_bytes()).is_ok() {
        serve(reader.into_inner().stream);
    }
}

/// What the handler says of the process at the other end of `stream`, which the kernel names.
fn confirms(shared: &Shared, stream: &LocalStream, claim: askpass::Claim) -> Result<(), &'static str> {
    let caller = askpass::caller(&*shared.processes, stream);
    shared.handler.confirms(caller.as_ref(), claim)
}

/// Refuses a caller that is not the helper of the line it names, or whose session sshd accepted
/// with another key, as a security event of no device: `code` says which check did not confirm it.
fn refuse_caller(shared: &Shared, writer: &mut LocalStream, code: &str) {
    let _ = shared.log.append(&Entry::new(None, None, "appSocketRefused", code));
    let _ = writer.write_all(error_line(code).as_bytes());
}

fn connection(stream: LocalStream, mut slot: Slot) {
    // Only our own user may talk to the app. The socket mode already says so, and this checks it.
    if !peer_is_this_user(&stream) {
        return;
    }
    let shared = slot.shared.clone();
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let Ok(registered) = stream.try_clone() else {
        return;
    };
    let limits = shared.limits;
    let _ = writer.set_write_timeout(Some(limits.write));
    // The helper ends its writing with a half close, so the reads go through `Duplex`.
    let mut reader = BufReader::new(Dripped {
        stream: Duplex::new(stream),
        idle: limits.hello,
        line: limits.hello,
        began: None,
    });
    let reply = |writer: &mut LocalStream, code: &str| {
        let _ = writer.write_all(error_line(code).as_bytes());
    };

    let hello = match read_line(&mut reader, MAX_REQUEST_LINE) {
        Ok(Some(line)) => line,
        Err(LineError::TooLong) => return reply(&mut writer, "lineTooLong"),
        _ => return,
    };
    let Ok(Hello {
        hello: HelloBody { peer, pair, pair_held, shell, askpass, attach, stream },
    }) = serde_json::from_slice(&hello)
    else {
        return reply(&mut writer, "badHello");
    };
    // Both ways to pair come with the same key, and need the same caller.
    let pair = match (pair, pair_held) {
        (None, None) => None,
        (Some(true), None) => Some(Dialed::Here),
        (None, Some(true)) => Some(Dialed::There),
        _ => return reply(&mut writer, "badHello"),
    };
    if let Some(attach) = attach {
        if peer.is_some() || pair.is_some() || shell.is_some() || askpass.is_some() || stream.is_some() {
            return reply(&mut writer, "badHello");
        }
        return serve_attach(reader, writer, registered, &mut slot, &shared, &attach);
    }
    if let Some(prompt) = askpass {
        if peer.is_some() || pair.is_some() || shell.is_some() || stream.is_some() || prompt.len() > askpass::MAX_PROMPT {
            return reply(&mut writer, "badHello");
        }
        return serve_askpass(&mut writer, &shared, &prompt);
    }
    let id = match (peer, pair, shell) {
        (Some(peer), None, _) => match DeviceId::parse(&peer) {
            Ok(id) if shared.peers.get(id.as_str()).is_some() => id.as_str().to_owned(),
            _ => {
                if let Some(name) = &stream {
                    let refused = if name == "passthrough" { "passThroughStreamRefused" } else { "providerStreamRefused" };
                    let _ = shared.log.append(&Entry::new(None, None, refused, "notPaired"));
                }
                return reply(&mut writer, "notPaired");
            }
        },
        (None, Some(dialed), None) if stream.is_none() => {
            if let Err(code) = confirms(&shared, &registered, askpass::Claim::Pair) {
                return refuse_caller(&shared, &mut writer, code);
            }
            if register(&shared, &mut slot, PAIRING_CONNECTION, MAX_PAIRING, registered, Use::Requests).is_err() {
                return reply(&mut writer, "pairingBusy");
            }
            return serve_pairing(reader, writer, &shared, dialed);
        }
        _ => return reply(&mut writer, "badHello"),
    };
    if let Some(name) = stream {
        if shell.is_some() {
            return reply(&mut writer, "badHello");
        }
        return serve_stream(reader, writer, registered, &mut slot, &shared, &id, (super::stream::StreamName::parse(&name), Caller::Socket));
    }
    // A stream answers its own refusal above, as a refused stream.
    let key = shared.peers.get(&id).map(|peer| peer.public_key).unwrap_or_default();
    if let Err(code) = confirms(&shared, &registered, askpass::Claim::Peer { id: &id, key: &key }) {
        return refuse_caller(&shared, &mut writer, code);
    }
    if shell == Some(true) {
        return serve_shell(reader, writer, registered, &mut slot, &shared, &id);
    }
    if register(&shared, &mut slot, &id, MAX_PER_PEER, registered, Use::Requests).is_err() {
        return reply(&mut writer, "busy");
    }
    serve_requests(reader, writer, &shared, &id);
}

/// Answers the requests of a listed connection, one line each, until either side ends it. The peer is
/// looked up again for each one.
fn serve_requests(mut reader: BufReader<Dripped>, mut writer: LocalStream, shared: &Shared, id: &str) {
    let limits = shared.limits;
    let reply = |writer: &mut LocalStream, code: &str| {
        let _ = writer.write_all(error_line(code).as_bytes());
    };
    {
        let timed = reader.get_mut();
        timed.idle = limits.idle;
        timed.line = limits.line;
    }

    loop {
        let line = match read_line(&mut reader, MAX_DISPATCH_LINE) {
            Ok(Some(line)) => line,
            Err(LineError::TooLong) => return reply(&mut writer, "lineTooLong"),
            // The end of the input, an idle timeout, or a connection that was shut down.
            _ => return,
        };
        let envelope = serde_json::from_slice::<Envelope>(&line).map(|envelope| envelope.request);
        let name = envelope
            .as_ref()
            .map_or_else(|_| "unknown".to_owned(), command_name);
        // The peer is read now, not when the connection opened.
        let Some(peer) = shared.peers.get(id) else {
            let _ = shared
                .log
                .append_request(&Entry::new(Some(id), None, &name, "notPaired"));
            return reply(&mut writer, "notPaired");
        };
        let mut read = false;
        // The journal keeps only a name that this app knows, never what the device wrote (`journal`).
        let operation = crate::journal::Operation::named(&name);
        let mut running = None;
        let result = match envelope.map(serde_json::from_value::<Request>) {
            Ok(Ok(request)) => {
                // A chunk of a file is one of hundreds, so it never fills the log. Uploads and deletes are logged as events.
                read = request.is_read() || request.is_file_chunk();
                if request.is_file_chunk() {
                    LAST_CHUNK.store(super::now(), Ordering::Relaxed);
                }
                running = operation.map(|operation| crate::journal::begin(operation, "fromDevice", read));
                let origin = Origin::Remote(Permissions {
                    granted: peer.permissions.level.granted(),
                    screen: peer.permissions.screen,

                    files: peer
                        .files_grant
                        .as_ref()
                        .filter(|grant| grant.until.active(super::now()))
                        .map(|grant| grant.mode),
                    peer: PeerId::parse(id),
                });
                shared.handler.handle(origin, request)
            }
            _ => Err("badRequest"),
        };
        if let Some(running) = running {
            running.end(&result);
        }
        shared.peers.touch(id);
        let outcome = result.as_ref().map(|_| "ok").unwrap_or_else(|code| code);
        // A read that worked is not worth a line. Anything else is.
        if !(read && result.is_ok()) {
            let _ = shared
                .log
                .append_request(&Entry::new(Some(id), Some(&peer.name), &name, outcome));
        }
        let response = match result {
            Ok(value) => serde_json::to_string(&serde_json::json!({ "ok": value }))
                .ok()
                .filter(|text| text.len() < MAX_RESPONSE)
                .unwrap_or_else(|| error_line("responseTooLarge").trim_end().to_owned()),
            Err(code) => error_line(code).trim_end().to_owned(),
        };
        if writer
            .write_all(format!("{response}\n").as_bytes())
            .is_err()
        {
            return;
        }
    }
}

// The helper that sshd starts is at the other end of every test here, and only Unix devices are controlled.
#[cfg(all(test, unix))]
mod tests;
