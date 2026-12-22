use crate::platform::LocalStream;
use super::*;
use crate::{
    dispatch::authorize,
    preferences::Preferences,
    remote::{
        helper,
        peers::testing::{peer, ID_A, ID_B},
        testing::Sink,
    },
};
use std::{io::BufRead, sync::atomic::AtomicU32};
use crate::{
    devices::Kind,
    remote::{
        authorized_keys::AuthorizedKeys,
        pake::{testing::HOST_KEY, Own},
        peers::{testing::KEY, PeerPermissions},
    },
};

/// A handler that runs the dispatcher's own permission check, then answers without an app.
/// Each server has its own switches, so no test sees what another one turns off.
#[derive(Clone, Default)]
struct Fake {
    /// True while the Pass-through of the fake device is off.
    pass_through_off: Arc<AtomicBool>,
    /// True while Screen Sharing of the fake device is off.
    screen_off: Arc<AtomicBool>,
}

impl Handler for Fake {
    fn handle(&self, origin: Origin, request: Request) -> Result<Value, &'static str> {
        authorize(origin, &request, &Preferences::default())?;
        Ok(serde_json::json!("done"))
    }

    /// The helper runs in this test process, not as the app's program.
    fn confirms(&self, _: Option<&askpass::Caller>, _: askpass::Claim) -> Result<(), &'static str> {
        Ok(())
    }

    /// A gateway stand-in: `/slow` streams a chunk every 50 ms until the stream is cut, and any
    /// other path answers `ok` at once.
    fn provider_stream(&self, _peer: &str, server: &str) -> Result<StreamServe, &'static str> {
        if server == "p-missing" {
            return Err("providerInvalid");
        }
        if server == "p-off" {
            return Err("providerOff");
        }
        Ok(Box::new(|mut stream: crate::platform::Duplex| {
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte), Ok(1)) {
                head.push(byte[0]);
            }
            if head.starts_with(b"GET /slow ") {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
                for _ in 0..200 {
                    if stream.write_all(b"data: tick\n\n").is_err() {
                        return;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            } else {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            }
        }))
    }

    /// A Screen Sharing stand-in: it greets as a VNC server does, then sends a frame every 50 ms
    /// until it is cut.
    fn screen_stream(&self, _peer: &str) -> Result<StreamServe, &'static str> {
        if self.screen_off.load(Ordering::SeqCst) {
            return Err("screenOff");
        }
        Ok(Box::new(|mut stream: crate::platform::Duplex| {
            let _ = stream.write_all(b"RFB 003.008\n");
            for _ in 0..200 {
                if stream.write_all(b"frame ").is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }))
    }

    /// An application stand-in: it sends a chunk every 50 ms until it is cut.
    fn mirror_stream(&self, _peer: &str) -> Result<StreamServe, &'static str> {
        Ok(Box::new(|mut stream: crate::platform::Duplex| {
            let _ = stream.write_all(b"app ");
            for _ in 0..200 {
                if stream.write_all(b"picture ").is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }))
    }

    /// A Pass-through stand-in: a tunnel that sends a tick every 50 ms until it is cut.
    fn pass_through_stream(&self, _peer: &str) -> Result<StreamServe, &'static str> {
        if self.pass_through_off.load(Ordering::SeqCst) {
            return Err("passThroughOff");
        }
        Ok(Box::new(|mut stream: crate::platform::Duplex| {
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte), Ok(1)) {
                head.push(byte[0]);
            }
            let _ = stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n");
            for _ in 0..200 {
                if stream.write_all(b"tick ").is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }))
    }
}

struct Setup {
    dir: PathBuf,
    socket: PathBuf,
    peers: Arc<Peers>,
    log: Arc<Log>,
    pairing: Arc<Pairing>,
    fake: Fake,
    server: Server,
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.server.stop();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// The directory is short and in `/tmp`, because a socket path has a hard limit.
fn setup(_label: &str) -> Setup {
    setup_with(LIMITS)
}

fn setup_with(limits: Limits) -> Setup {
    let fake = Fake::default();
    setup_handler(limits, fake.clone(), fake)
}

/// A handler with the app's own check of the caller.
struct Checked;

impl Handler for Checked {
    fn handle(&self, _: Origin, _: Request) -> Result<Value, &'static str> {
        Ok(serde_json::json!("done"))
    }
}

fn setup_handler(limits: Limits, handler: impl Handler, fake: Fake) -> Setup {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let dir = PathBuf::from(format!(
        "/tmp/lw-t-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    crate::platform::make_private(&dir).unwrap();
    let peers = Arc::new(Peers::open(dir.join("peers.json")).unwrap());
    let log = Arc::new(Log::open(dir.join("log.jsonl")).unwrap());
    let socket = dir.join("app.sock");
    let host_key_file = dir.join("host.pub");
    fs::write(&host_key_file, format!("{HOST_KEY}\n")).unwrap();
    let pairing = Arc::new(Pairing::for_test(
        peers.clone(),
        log.clone(),
        AuthorizedKeys::new(dir.clone(), PathBuf::from("/Applications/L.app/lw")),
        Arc::new(|| {
            Ok(Own {
                id: DeviceId::parse(ID_B).unwrap(),
                name: "Studio".into(),
                kind: Kind::Desktop,
                public_key: KEY.into(),
            })
        }),
        host_key_file,
        Duration::from_secs(600),
    ));
    let server = Server::start_with(
        socket.clone(),
        peers.clone(),
        log.clone(),
        pairing.clone(),
        handler,
        crate::platform::system().processes,
        limits,
    )
    .unwrap();
    Setup {
        dir,
        socket,
        peers,
        log,
        pairing,
        fake,
        server,
    }
}

impl Setup {
    fn connect(&self, peer: &str) -> (LocalStream, BufReader<LocalStream>) {
        let stream = LocalStream::connect(&self.socket).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream.try_clone().unwrap();
        writeln!(writer, "{}", serde_json::json!({"hello": {"peer": peer}})).unwrap();
        (stream, reader)
    }

    fn pair(&self, id: &str, control: bool, actions: bool) {
        self.peers.insert(peer(id, "Studio")).unwrap();
        self.peers
            .set_permissions(id, crate::capabilities::Level::from_legacy(control, false, actions, false))
            .unwrap();
    }
}

fn ask(stream: &mut LocalStream, reader: &mut BufReader<LocalStream>, request: Value) -> Value {
    writeln!(stream, "{}", serde_json::json!({ "request": request })).unwrap();
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap_or(Value::Null)
}

fn at_end(reader: &mut BufReader<LocalStream>) -> bool {
    let mut rest = String::new();
    matches!(reader.read_line(&mut rest), Ok(0) | Err(_))
}

fn status() -> Value {
    serde_json::json!({"command": "getStatuses"})
}

/// A link opened through the real helper's stream mode in this process, as ssh carries it: the
/// first line of the app, the link when that line said `ok`, and the exit code of the helper.
struct Linked {
    line: String,
    link: Option<Arc<crate::remote::mux::Link>>,
    code: std::sync::mpsc::Receiver<i32>,
}

fn link_to(setup: &Setup, id: &str, name: crate::remote::stream::StreamName) -> Linked {
    let (ours, theirs) = LocalStream::pair().unwrap();
    let output = helper::Output::new(theirs.try_clone().unwrap());
    let (socket, peer) = (setup.socket.clone(), DeviceId::parse(id).unwrap());
    let (done, code) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = done.send(helper::stream_session(&socket, &peer, &name, theirs, &output));
    });
    ours.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while (&ours).read(&mut byte).is_ok_and(|read| read == 1) {
        line.push(byte[0]);
        if byte[0] == b'\n' {
            break;
        }
    }
    let line = String::from_utf8(line).unwrap();
    let link = (line == "{\"ok\":\"stream\"}\n").then(|| crate::remote::mux::Link::start(ours, None).unwrap());
    Linked { line, link, code }
}

fn provider_link(setup: &Setup, id: &str, server: &str) -> Linked {
    link_to(setup, id, crate::remote::stream::StreamName::parse(&format!("mux:provider:{server}")).unwrap())
}

/// One stream on a link: it sends `request`, and a thread keeps what comes back.
fn on_link(link: &crate::remote::mux::Link, request: &[u8]) -> (Sink, crate::platform::Duplex) {
    let mut stream = link.open().unwrap();
    stream.write_all(request).unwrap();
    let sink = Sink::default();
    let (mut kept, mut reader) = (sink.clone(), stream.try_clone().unwrap());
    thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        while let Ok(read) = reader.read(&mut chunk) {
            if read == 0 {
                break;
            }
            let _ = kept.write_all(&chunk[..read]);
        }
    });
    (sink, stream)
}

/// The whole answer of one stream, which the app ends.
fn answer(link: &crate::remote::mux::Link, request: &[u8]) -> String {
    let mut stream = link.open().unwrap();
    stream.write_all(request).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut text = String::new();
    let _ = stream.read_to_string(&mut text);
    text
}

fn wait_for(sink: &Sink, text: &str) {
    let deadline = Instant::now() + crate::test_support::WAIT_BOUND;
    while !sink.text().contains(text) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
}

fn set_control(setup: &Setup, id: &str, control: bool) {
    setup.peers.set_permissions(id, crate::capabilities::Level::from_legacy(control, false, false, false)).unwrap();
}

fn refusals(setup: &Setup) -> Vec<(String, Option<String>)> {
    setup
        .log
        .read()
        .into_iter()
        .filter(|entry| entry.request == "providerStreamRefused")
        .map(|entry| (entry.outcome, entry.detail))
        .collect()
}

/// This test process is no helper of any line: every hello that names a paired peer, or the
/// pairing, is refused before it reaches the dispatcher, and each refusal is a security event.
#[test]
fn a_forged_hello_from_a_local_process_is_refused() {
    let setup = setup_handler(LIMITS, Checked, Fake::default());
    setup.pair(ID_A, true, true);
    let said = |hello: Value| {
        let mut stream = LocalStream::connect(&setup.socket).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        writeln!(stream, "{hello}").unwrap();
        // A request right after the hello gets no answer of its own. The helper of a stream
        // sends nothing before it hears `ok`. The app may refuse and close before it arrives, so its
        // write may fail: the refusal is already on its way.
        if hello["hello"].get("stream").is_none() {
            let _ = writeln!(stream, "{}", serde_json::json!({"request": status()}));
        }
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        line
    };
    let peer = "{\"error\":\"peerCaller\"}\n";
    assert_eq!(said(serde_json::json!({"hello": {"peer": ID_A}})), peer);
    assert_eq!(said(serde_json::json!({"hello": {"peer": ID_A, "shell": true}})), peer);
    assert_eq!(said(serde_json::json!({"hello": {"pair": true}})), peer);
    assert!(said(serde_json::json!({"hello": {"peer": ID_A, "stream": "mux:passthrough"}})).contains("streamCaller"));
    let logged: Vec<String> = setup.log.read().into_iter().filter(|entry| entry.request == "appSocketRefused").map(|entry| entry.outcome).collect();
    assert!(!logged.is_empty() && logged.iter().all(|outcome| outcome == "peerCaller"), "{logged:?}");
    assert!(setup.log.read().iter().all(|entry| entry.request != "appSocketRefused" || entry.peer.is_none()));
}

#[test]
fn a_stream_needs_control_now_and_a_server_that_exists_and_is_on() {
    let setup = setup("stream-grant");
    setup.pair(ID_A, false, true);
    let request = b"POST /anthropic/v1/messages HTTP/1.1\r\n\r\n";
    let refused = |server: &str| {
        let linked = provider_link(&setup, ID_A, server);
        (linked.code.recv_timeout(crate::test_support::WAIT_BOUND).unwrap(), linked.line)
    };
    // Pairing, and Actions, are not Control.
    assert_eq!(refused("p-kimi"), (helper::EXIT_REFUSED, "{\"error\":\"notPermitted\"}\n".into()));
    assert_eq!(refused("p-kimi").1, "{\"error\":\"notPermitted\"}\n");
    assert_eq!(refused("p-kimi").1, "{\"error\":\"notPermitted\"}\n");
    set_control(&setup, ID_A, true);
    let linked = provider_link(&setup, ID_A, "p-kimi");
    let link = linked.link.expect("the link opens with Control");
    assert_eq!(answer(&link, request), "{\"ok\":\"stream\"}\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
    assert_eq!(answer(&link, request), "{\"ok\":\"stream\"}\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
    // Control is checked again on every stream of the link.
    set_control(&setup, ID_A, false);
    assert_eq!(answer(&link, request), "{\"error\":\"notPermitted\"}\n");
    set_control(&setup, ID_A, true);
    // A server that this device does not have.
    let missing = provider_link(&setup, ID_A, "p-missing").link.unwrap();
    assert_eq!(answer(&missing, request), "{\"error\":\"providerInvalid\"}\n");
    // A server whose gateway is off here serves nobody.
    let off = provider_link(&setup, ID_A, "p-off").link.unwrap();
    assert_eq!(answer(&off, request), "{\"error\":\"providerOff\"}\n");
    assert!(off.is_up(), "a refused stream leaves its link up");
    // An unknown device gets nothing either.
    assert_eq!(refused_for(&setup, ID_B), "{\"error\":\"notPaired\"}\n");
    let logged = refusals(&setup);
    // Repeats within a minute are one line with a count, so a device cannot flood the security file.
    let counted: Vec<u32> = setup.log.read().into_iter().filter(|entry| entry.outcome == "notPermitted").map(|entry| entry.count).collect();
    assert_eq!(counted, [4], "{logged:?}");
    assert!(logged.contains(&("notPermitted".into(), Some("p-kimi".into()))));
    assert!(logged.contains(&("providerInvalid".into(), Some("p-missing".into()))));
    assert!(logged.contains(&("providerOff".into(), Some("p-off".into()))));
    assert!(logged.contains(&("notPaired".into(), None)));
    // Each stream served is an activity event.
    let started: u32 = setup.log.read().into_iter().filter(|entry| entry.request == "providerStream").map(|entry| entry.count).sum();
    assert_eq!(started, 2);
    assert!(!setup.log.read().iter().any(|entry| entry.request == "passThroughStream"));
}

#[test]
fn a_hub_link_comes_only_from_the_device_that_controls_this_one() {
    use crate::remote::stream::{Service, StreamName};
    let setup = setup("stream-hub");
    setup.pair(ID_A, false, true);
    let refused = |id: &str| {
        let linked = link_to(&setup, id, StreamName::HubLink(Service::PassThrough));
        (linked.code.recv_timeout(crate::test_support::WAIT_BOUND).unwrap(), linked.line)
    };
    // Pairing, and Actions, are not Control, and an unknown device gets nothing.
    assert_eq!(refused(ID_A), (helper::EXIT_REFUSED, "{\"error\":\"notPermitted\"}\n".into()));
    assert_eq!(refused(ID_B).1, "{\"error\":\"notPaired\"}\n");
    // With Control, the app decides; this one holds no links.
    set_control(&setup, ID_A, true);
    assert_eq!(refused(ID_A).1, "{\"error\":\"hubUnavailable\"}\n");
    let logged: Vec<(String, Option<String>)> = setup
        .log
        .read()
        .into_iter()
        .filter(|entry| entry.request == "hubChannelRefused")
        .map(|entry| (entry.outcome, entry.detail))
        .collect();
    assert!(logged.contains(&("notPermitted".into(), Some("passthrough".into()))), "{logged:?}");
    assert!(logged.contains(&("hubUnavailable".into(), Some("passthrough".into()))), "{logged:?}");
    assert!(!setup.log.read().iter().any(|entry| entry.request == "passThroughStream" || entry.request == "providerStream"));
}

#[test]
fn a_pass_through_stream_needs_control_and_the_pass_through_on_and_losing_control_cuts_it() {
    use crate::remote::stream::{Service, StreamName};
    let setup = setup("stream-pass");
    setup.pair(ID_A, false, true);
    let request = b"CONNECT api.anthropic.com:443 HTTP/1.1\r\nHost: api.anthropic.com:443\r\n\r\n";
    let pass_through = || link_to(&setup, ID_A, StreamName::Link(Service::PassThrough));
    // Pairing, and Actions, are not Control.
    let refused = pass_through();
    assert_eq!((refused.code.recv_timeout(crate::test_support::WAIT_BOUND).unwrap(), refused.line), (helper::EXIT_REFUSED, "{\"error\":\"notPermitted\"}\n".into()));
    set_control(&setup, ID_A, true);
    let linked = pass_through();
    let link = linked.link.unwrap();
    // Off means off for everyone.
    setup.fake.pass_through_off.store(true, Ordering::SeqCst);
    assert_eq!(answer(&link, request), "{\"error\":\"passThroughOff\"}\n");
    setup.fake.pass_through_off.store(false, Ordering::SeqCst);
    let (mut requests, mut answers) = setup.connect(ID_A);
    let (sink, _stream) = on_link(&link, request);
    wait_for(&sink, "tick");
    assert!(sink.text().starts_with("{\"ok\":\"stream\"}\nHTTP/1.1 200 Connection Established\r\n\r\ntick"), "{}", sink.text());
    // Losing Control cuts the link and its open tunnel, and the other requests of the device go on.
    set_control(&setup, ID_A, false);
    setup.server.close_links(ID_A);
    assert_eq!(linked.code.recv_timeout(crate::test_support::WAIT_BOUND), Ok(0), "the helper ended with the link");
    // In this process the input thread of the helper stays, as ssh's input would, so this end closes here.
    link.close();
    assert_eq!(ask(&mut requests, &mut answers, serde_json::json!({"command": "getSession"})), serde_json::json!({"ok": "done"}));
    let log = setup.log.read();
    let refused: Vec<_> = log.iter().filter(|entry| entry.request == "passThroughStreamRefused").map(|entry| entry.outcome.as_str()).collect();
    assert!(refused.contains(&"notPermitted") && refused.contains(&"passThroughOff"), "{refused:?}");
    assert_eq!(log.iter().filter(|entry| entry.request == "passThroughStream").count(), 1);
    assert!(log.iter().all(|entry| entry.detail.is_none()), "a Pass-through stream logs no target");
}

#[test]
fn a_screen_link_needs_screen_in_the_level_on_every_stream_and_losing_screen_cuts_it() {
    use crate::capabilities::{Capability, Level};
    use crate::remote::stream::{Service, StreamName};
    let setup = setup("stream-screen");
    setup.pair(ID_A, false, true);
    // Screen is a capability of the level: Custom with it or without it.
    let permit = |control: bool, screen: bool| {
        let level = Level::from_legacy(control, false, false, false);
        setup.peers.set_permissions(ID_A, if screen { level.with(Capability::Screen) } else { level }).unwrap();
    };
    let screen = || link_to(&setup, ID_A, StreamName::Link(Service::Screen));
    // A level without Screen, as pairing grants by default, is refused.
    let refused = screen();
    assert_eq!((refused.code.recv_timeout(crate::test_support::WAIT_BOUND).unwrap(), refused.line), (helper::EXIT_REFUSED, "{\"error\":\"screenNotAllowed\"}\n".into()));
    // Full control grants every capability, Screen included.
    setup.peers.set_permissions(ID_A, Level::Full).unwrap();
    let full = screen();
    full.link.expect("Full control opens the screen").close();
    permit(false, true);
    let linked = screen();
    let link = linked.link.expect("the link opens with Screen");
    // Screen Sharing off there is refused on the stream.
    setup.fake.screen_off.store(true, Ordering::SeqCst);
    assert_eq!(answer(&link, b""), "{\"error\":\"screenOff\"}\n");
    setup.fake.screen_off.store(false, Ordering::SeqCst);
    let (sink, _stream) = on_link(&link, b"");
    wait_for(&sink, "frame");
    assert!(sink.text().starts_with("{\"ok\":\"stream\"}\nRFB 003.008\nframe"), "{}", sink.text());
    // Screen is checked again on every stream.
    permit(true, false);
    assert_eq!(answer(&link, b""), "{\"error\":\"screenNotAllowed\"}\n");
    setup.peers.remove(ID_A).unwrap();
    assert_eq!(answer(&link, b""), "{\"error\":\"notPermitted\"}\n");
    setup.pair(ID_A, false, true);
    permit(true, true);

    // Losing Screen ends the screen link and its open stream. A provider link of the device stays.
    let provider = provider_link(&setup, ID_A, "p-kimi").link.unwrap();
    permit(true, false);
    setup.server.close_screens(ID_A);
    assert_eq!(linked.code.recv_timeout(crate::test_support::WAIT_BOUND), Ok(0), "the helper ended with the link");
    // In this process the input thread of the helper stays, as ssh's input would, so this end closes here.
    link.close();
    assert!(answer(&provider, b"POST /anthropic/v1/messages HTTP/1.1\r\n\r\n").ends_with("ok"));
    let log = setup.log.read();
    let refused: Vec<_> = log.iter().filter(|entry| entry.request == "screenStreamRefused").map(|entry| entry.outcome.as_str()).collect();
    for code in ["notPermitted", "screenNotAllowed", "screenOff"] {
        assert!(refused.contains(&code), "{code} {refused:?}");
    }
    assert_eq!(log.iter().filter(|entry| entry.request == "screenStream").map(|entry| entry.count).sum::<u32>(), 1);
    assert!(log.iter().filter(|entry| entry.request.starts_with("screen")).all(|entry| entry.detail.is_none()), "a screen logs nothing of what it carries");
}

#[test]
fn an_application_link_needs_use_applications_on_every_stream_and_losing_it_cuts_only_that_link() {
    use crate::capabilities::{Capability, Level};
    use crate::remote::stream::{Service, StreamName};
    let setup = setup("stream-app");
    setup.pair(ID_A, false, true);
    let permit = |control: bool, use_applications: bool| {
        let level = Level::from_legacy(control, false, false, false);
        setup.peers.set_permissions(ID_A, if use_applications { level.with(Capability::UseApplications) } else { level }).unwrap();
    };
    let app = || link_to(&setup, ID_A, StreamName::Link(Service::UseApplication));
    // Pairing alone, and Screen alone, do not reach an application.
    permit(true, false);
    let refused = app();
    assert_eq!((refused.code.recv_timeout(crate::test_support::WAIT_BOUND).unwrap(), refused.line), (helper::EXIT_REFUSED, "{\"error\":\"useApplicationsNotAllowed\"}\n".into()));
    // Full control grants every capability, this one included.
    setup.peers.set_permissions(ID_A, Level::Full).unwrap();
    app().link.expect("Full control opens the link").close();
    permit(false, true);
    let linked = app();
    let link = linked.link.expect("the link opens with Use applications");
    let (sink, _stream) = on_link(&link, b"");
    wait_for(&sink, "picture");
    assert!(sink.text().starts_with("{\"ok\":\"stream\"}\napp picture"), "{}", sink.text());
    // The capability is checked again on every stream.
    permit(true, false);
    assert_eq!(answer(&link, b""), "{\"error\":\"useApplicationsNotAllowed\"}\n");
    permit(true, true);

    // Losing it ends the application link and its open stream. A provider link of the device stays.
    let provider = provider_link(&setup, ID_A, "p-kimi").link.unwrap();
    permit(true, false);
    setup.server.close_mirrors(ID_A);
    assert_eq!(linked.code.recv_timeout(crate::test_support::WAIT_BOUND), Ok(0), "the helper ended with the link");
    link.close();
    assert!(answer(&provider, b"POST /anthropic/v1/messages HTTP/1.1\r\n\r\n").ends_with("ok"));
    let log = setup.log.read();
    assert!(log.iter().any(|entry| entry.request == "appMirrorStreamRefused" && entry.outcome == "useApplicationsNotAllowed"));
    assert!(log.iter().filter(|entry| entry.request == "appMirrorStream").map(|entry| entry.count).sum::<u32>() >= 1);
    assert!(log.iter().filter(|entry| entry.request.starts_with("appMirror")).all(|entry| entry.detail.is_none()), "a mirror logs nothing of what it carries");
}

fn refused_for(setup: &Setup, id: &str) -> String {
    let linked = provider_link(setup, id, "p-kimi");
    linked.code.recv_timeout(crate::test_support::WAIT_BOUND).unwrap();
    linked.line
}

#[test]
fn a_bad_stream_hello_is_refused_and_logged_without_content() {
    let setup = setup("stream-hello");
    setup.pair(ID_A, true, true);
    let hello = |body: Value| {
        let mut stream = LocalStream::connect(&setup.socket).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        writeln!(stream, "{}", serde_json::json!({ "hello": body })).unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        line
    };
    assert!(hello(serde_json::json!({"peer": ID_A, "stream": "mux:provider:../../key"})).contains("streamInvalid"));
    assert!(hello(serde_json::json!({"peer": ID_A, "stream": "shell"})).contains("streamInvalid"));
    // A single stream is no name now: one link carries them all.
    assert!(hello(serde_json::json!({"peer": ID_A, "stream": "provider:p-kimi"})).contains("streamInvalid"));
    assert!(hello(serde_json::json!({"peer": ID_A, "stream": "mux:provider:p-kimi", "shell": true})).contains("badHello"));
    assert!(hello(serde_json::json!({"pair": true, "stream": "mux:provider:p-kimi"})).contains("badHello"));
    // Bytes before the answer are refused: the helper waits for `ok`.
    let mut early = LocalStream::connect(&setup.socket).unwrap();
    early.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let line = format!("{}\nPOST / HTTP/1.1\r\n\r\n", serde_json::json!({"hello": {"peer": ID_A, "stream": "mux:provider:p-kimi"}}));
    early.write_all(line.as_bytes()).unwrap();
    let mut answer = String::new();
    BufReader::new(early).read_line(&mut answer).unwrap();
    assert!(answer.contains("badHello") || answer.contains("notPermitted"), "{answer}");
    let text = serde_json::to_string(&setup.log.read()).unwrap();
    assert!(!text.contains("../../key") && !text.contains("POST"), "{text}");
}

#[test]
fn losing_control_cuts_an_open_stream_and_leaves_the_rest_of_the_device_open() {
    let setup = setup("stream-cut");
    setup.pair(ID_A, true, true);
    let (mut requests, mut answers) = setup.connect(ID_A);
    let linked = provider_link(&setup, ID_A, "p-kimi");
    let link = linked.link.unwrap();
    let (sink, _stream) = on_link(&link, b"GET /slow HTTP/1.1\r\n\r\n");
    wait_for(&sink, "data: tick");
    assert!(sink.text().starts_with("{\"ok\":\"stream\"}\nHTTP/1.1 200 OK"), "{}", sink.text());
    set_control(&setup, ID_A, false);
    setup.server.close_links(ID_A);
    assert_eq!(linked.code.recv_timeout(crate::test_support::WAIT_BOUND), Ok(0), "the helper ended with the link");
    // In this process the input thread of the helper stays, as ssh's input would, so this end closes here.
    link.close();
    thread::sleep(Duration::from_millis(100));
    let ticks = sink.text().matches("data: tick").count();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(sink.text().matches("data: tick").count(), ticks, "nothing comes after the cut");
    // The requests of the device that pairing allows go on.
    assert_eq!(ask(&mut requests, &mut answers, serde_json::json!({"command": "getSession"})), serde_json::json!({"ok": "done"}));
}

#[test]
fn a_device_holds_only_a_few_links_at_once_and_many_streams_on_one() {
    let setup = setup("stream-busy");
    setup.pair(ID_A, true, true);
    let mut open: Vec<Linked> = (0..MAX_STREAMS_PER_PEER).map(|_| provider_link(&setup, ID_A, "p-kimi")).collect();
    assert!(open.iter().all(|linked| linked.link.is_some()));
    let refused = provider_link(&setup, ID_A, "p-kimi");
    assert_eq!(refused.code.recv_timeout(crate::test_support::WAIT_BOUND), Ok(helper::EXIT_REFUSED));
    assert_eq!(refused.line, "{\"error\":\"busy\"}\n");
    // One link carries many more streams than that.
    let link = open[0].link.clone().unwrap();
    let streams: Vec<(Sink, crate::platform::Duplex)> = (0..2 * MAX_STREAMS_PER_PEER).map(|_| on_link(&link, b"GET /slow HTTP/1.1\r\n\r\n")).collect();
    for (sink, _) in &streams {
        wait_for(sink, "data: tick");
        assert!(sink.text().starts_with("{\"ok\":\"stream\"}\nHTTP/1.1 200 OK"), "{}", sink.text());
    }
    // Removing the device ends every link it has, and every stream in them.
    setup.peers.remove(ID_A).unwrap();
    setup.server.close_peer(ID_A);
    for linked in open.drain(..) {
        assert_eq!(linked.code.recv_timeout(crate::test_support::WAIT_BOUND), Ok(0));
    }
    link.close();
}

#[test]
fn a_removed_or_downgraded_peer_loses_access_on_the_same_open_connection() {
    let setup = setup("revoke");
    setup.pair(ID_A, true, false);
    let (mut stream, mut reader) = setup.connect(ID_A);
    assert_eq!(
        ask(&mut stream, &mut reader, status()),
        serde_json::json!({"ok": "done"})
    );
    assert!(setup.server.connected().contains(ID_A));
    // Requests only the local webview may send.
    for local in [
        serde_json::json!({"command": "getDevices"}),
        serde_json::json!({"command": "saveProxyApps", "args": {"apps": []}}),
    ] {
        assert_eq!(
            ask(&mut stream, &mut reader, local),
            serde_json::json!({"error": "localOnly"})
        );
    }
    // Actions are off for this peer.
    let launch = serde_json::json!({"command": "launchProxyApp", "args": {"id": "claude-app"}});
    assert_eq!(
        ask(&mut stream, &mut reader, launch),
        serde_json::json!({"ok": "done"})
    );

    setup
        .peers
        .set_permissions(ID_A, crate::capabilities::Level::from_legacy(false, false, false, false))
        .unwrap();
    assert_eq!(
        ask(&mut stream, &mut reader, status()),
        serde_json::json!({"error": "notPermitted"})
    );
    setup
        .peers
        .set_permissions(ID_A, crate::capabilities::Level::from_legacy(true, false, false, false))
        .unwrap();
    assert_eq!(
        ask(&mut stream, &mut reader, status()),
        serde_json::json!({"ok": "done"})
    );

    setup.peers.remove(ID_A).unwrap();
    assert_eq!(
        ask(&mut stream, &mut reader, status()),
        serde_json::json!({"error": "notPaired"})
    );
    assert!(at_end(&mut reader));

    let log = setup.log.read();
    assert_eq!(log[0].outcome, "notPaired");
    assert_eq!(log[0].name, None);
    // Refused reads are logged, and so are the changes that worked.
    assert_eq!(log[1].outcome, "notPermitted");
    assert_eq!(log[1].name.as_deref(), Some("Studio"));
    assert!(log
        .iter()
        .all(|entry| entry.request.chars().all(|c| c.is_ascii_alphanumeric())));
    assert!(setup.peers.get(ID_A).is_none());
}

#[test]
fn the_applications_permission_of_a_peer_reaches_the_dispatcher_on_every_request() {
    let setup = setup("apps-permission");
    setup.pair(ID_A, true, false);
    let (mut stream, mut reader) = setup.connect(ID_A);
    let list = serde_json::json!({"command": "listApplications"});
    let open = serde_json::json!({"command": "openApplication", "args": {"bundleId": "com.apple.Safari"}});
    // Control alone is refused.
    assert_eq!(ask(&mut stream, &mut reader, list.clone()), serde_json::json!({"error": "notPermitted"}));
    // Applications alone is enough, and it is read from the saved peer on the next request.
    setup.peers.set_permissions(ID_A, crate::capabilities::Level::from_legacy(false, true, false, false)).unwrap();
    assert_eq!(ask(&mut stream, &mut reader, list.clone()), serde_json::json!({"ok": "done"}));
    assert_eq!(ask(&mut stream, &mut reader, open), serde_json::json!({"ok": "done"}));
    assert_eq!(ask(&mut stream, &mut reader, status()), serde_json::json!({"error": "notPermitted"}));
    setup.peers.set_permissions(ID_A, crate::capabilities::Level::from_legacy(true, false, true, false)).unwrap();
    assert_eq!(ask(&mut stream, &mut reader, list), serde_json::json!({"error": "notPermitted"}));
    // A refused read is logged. A read that worked is not, and opening an application always is.
    let outcomes: Vec<_> = setup.log.read().iter().map(|e| (e.request.clone(), e.outcome.clone())).collect();
    // The two refused lists share one line with a count.
    assert_eq!(setup.log.read().iter().map(|entry| entry.count).sum::<u32>(), 4);
    assert_eq!(outcomes.len(), 3);
    assert!(outcomes.contains(&("openApplication".to_owned(), "ok".to_owned())));
}

#[test]
fn the_files_grant_of_a_peer_reaches_the_dispatcher_on_every_request_and_chunks_are_not_logged() {
    use crate::devices::{FilesGrant, FilesMode, FilesScope, ShellUntil};
    let setup = setup("files-permission");
    setup.pair(ID_A, true, false);
    let (mut stream, mut reader) = setup.connect(ID_A);
    let list = serde_json::json!({"command": "listFiles", "args": {"root": "r", "path": ""}});
    let chunk = serde_json::json!({"command": "writeFileChunk", "args": {"uploadId": "x", "offset": 0, "data": "AA=="}});
    let grant = |mode, until| FilesGrant { scope: FilesScope::Disk, folders: vec![], mode, until };
    // Control alone reaches no file.
    assert_eq!(ask(&mut stream, &mut reader, list.clone()), serde_json::json!({"error": "notPermitted"}));
    // Read only: a read passes, and a write does not.
    setup.peers.set_files(ID_A, Some(grant(FilesMode::Read, ShellUntil::OFF))).unwrap();
    assert_eq!(ask(&mut stream, &mut reader, list.clone()), serde_json::json!({"ok": "done"}));
    assert_eq!(ask(&mut stream, &mut reader, chunk.clone()), serde_json::json!({"error": "notPermitted"}));
    // Read and write passes both, and the grant is read again on the same connection.
    setup.peers.set_files(ID_A, Some(grant(FilesMode::ReadWrite, ShellUntil::OFF))).unwrap();
    assert_eq!(ask(&mut stream, &mut reader, chunk.clone()), serde_json::json!({"ok": "done"}));
    // A grant that has ended refuses at once, with no tick needed.
    setup.peers.set_files(ID_A, Some(grant(FilesMode::ReadWrite, ShellUntil::At(1)))).unwrap();
    assert_eq!(ask(&mut stream, &mut reader, list.clone()), serde_json::json!({"error": "notPermitted"}));
    setup.peers.set_files(ID_A, None).unwrap();
    assert_eq!(ask(&mut stream, &mut reader, chunk), serde_json::json!({"error": "notPermitted"}));
    // Chunks that worked left no line. Only the refusals did.
    let log = setup.log.read();
    assert!(log.iter().all(|entry| entry.outcome == "notPermitted"), "{log:?}");
}

#[test]
fn a_successful_read_is_not_logged_but_a_refused_read_and_a_change_are() {
    let setup = setup("noise");
    setup.pair(ID_A, true, false);
    let (mut stream, mut reader) = setup.connect(ID_A);
    ask(&mut stream, &mut reader, status());
    assert!(setup.log.read().is_empty());
    ask(
        &mut stream,
        &mut reader,
        serde_json::json!({"command": "getDevices"}),
    );
    let theme = serde_json::json!({"command": "setTheme", "args": {"theme": "dark"}});
    assert_eq!(
        ask(&mut stream, &mut reader, theme),
        serde_json::json!({"ok": "done"})
    );
    let log = setup.log.read();
    assert_eq!(log.len(), 2);
    assert_eq!(
        (log[0].request.as_str(), log[0].outcome.as_str()),
        ("setTheme", "ok")
    );
    assert_eq!(
        (log[1].request.as_str(), log[1].outcome.as_str()),
        ("getDevices", "localOnly")
    );
}

#[test]
fn closing_a_peer_ends_its_connection_at_once() {
    let setup = setup("close");
    setup.pair(ID_A, true, false);
    setup.pair(ID_B, true, false);
    let (mut a, mut a_reader) = setup.connect(ID_A);
    let (mut b, mut b_reader) = setup.connect(ID_B);
    ask(&mut a, &mut a_reader, status());
    ask(&mut b, &mut b_reader, status());
    assert_eq!(setup.server.connected().len(), 2);
    setup.server.close_peer(ID_A);
    assert!(at_end(&mut a_reader));
    assert_eq!(
        ask(&mut b, &mut b_reader, status()),
        serde_json::json!({"ok": "done"})
    );
    setup.server.close_all();
    assert!(at_end(&mut b_reader));
    // The registry empties when the threads end.
    for _ in 0..50 {
        if setup.server.connected().is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(setup.server.connected().is_empty());
}

#[test]
fn an_unknown_or_malformed_hello_is_refused() {
    let setup = setup("hello");
    setup.pair(ID_A, true, false);
    for hello in [ID_B, "short", "../../etc"] {
        let (_stream, mut reader) = setup.connect(hello);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), r#"{"error":"notPaired"}"#, "{hello}");
        assert!(at_end(&mut reader));
    }
    for raw in [
        "not json\n",
        "{\"request\":{}}\n",
        "{\"hello\":{\"peer\":\"x\"},\"more\":1}\n",
        "{\"hello\":{}}\n",
        "{\"hello\":{\"pair\":false}}\n",
        "{\"hello\":{\"peer\":\"x\",\"pair\":true}}\n",
    ] {
        let mut stream = LocalStream::connect(&setup.socket).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), r#"{"error":"badHello"}"#, "{raw}");
    }
    assert!(setup.server.connected().is_empty());
}

#[test]
fn a_bad_request_is_answered_and_the_session_goes_on() {
    let setup = setup("bad");
    setup.pair(ID_A, true, false);
    let (mut stream, mut reader) = setup.connect(ID_A);
    let unknown = serde_json::json!({"command": "formatDisk"});
    assert_eq!(
        ask(&mut stream, &mut reader, unknown),
        serde_json::json!({"error": "badRequest"})
    );
    stream.write_all(b"{\"nothing\":1}\n").unwrap();
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), r#"{"error":"badRequest"}"#);
    assert_eq!(
        ask(&mut stream, &mut reader, status()),
        serde_json::json!({"ok": "done"})
    );
    // The arguments of a request never reach the log.
    let secret =
        serde_json::json!({"command": "setProxyServer", "args": {"server": "secret-host:1"}});
    ask(&mut stream, &mut reader, secret);
    setup.log.flush();
    let raw = fs::read_to_string(setup.dir.join("log.jsonl")).unwrap();
    assert!(raw.contains("setProxyServer") && !raw.contains("secret-host"));
}

#[test]
fn an_oversize_line_ends_the_session() {
    let setup = setup("big");
    setup.pair(ID_A, true, false);
    let (mut stream, mut reader) = setup.connect(ID_A);
    assert_eq!(
        ask(&mut stream, &mut reader, status()),
        serde_json::json!({"ok": "done"})
    );
    let mut big = vec![b'a'; MAX_DISPATCH_LINE + 1];
    big.push(b'\n');
    let _ = stream.write_all(&big);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), r#"{"error":"lineTooLong"}"#);
    assert!(at_end(&mut reader));
}

#[test]
fn the_socket_is_private_and_a_stale_one_of_ours_is_replaced() {
    let setup = setup("stale");
    assert_eq!(crate::platform::file_mode(&setup.socket).unwrap(), 0o600);
    let again = Server::start(
        setup.socket.clone(),
        setup.peers.clone(),
        setup.log.clone(),
        setup.pairing.clone(),
        Fake::default(),
        crate::platform::system().processes,
    );
    assert!(again.is_ok(), "the old socket file is replaced");
    again.unwrap().stop();
    // A file that is not a socket is never removed.
    let other = setup.dir.join("other.sock");
    fs::write(&other, "x").unwrap();
    let busy = Server::start(
        other.clone(),
        setup.peers.clone(),
        setup.log.clone(),
        setup.pairing.clone(),
        Fake::default(),
        crate::platform::system().processes,
    );
    assert_eq!(busy.err(), Some("socketPathBusy"));
    assert_eq!(fs::read_to_string(other).unwrap(), "x");
}

#[test]
fn a_path_that_is_too_long_stops_the_server() {
    let setup = setup("long");
    let long = setup.dir.join("x".repeat(100)).join("app.sock");
    let result = Server::start(
        long,
        setup.peers.clone(),
        setup.log.clone(),
        setup.pairing.clone(),
        Fake::default(),
        crate::platform::system().processes,
    );
    assert_eq!(result.err(), Some("socketPathTooLong"));
}

#[test]
fn a_directory_that_others_can_read_is_refused() {
    let setup = setup("mode");
    let open = setup.dir.join("open");
    fs::create_dir(&open).unwrap();
    crate::platform::open_to_everyone(&open).unwrap();
    let result = Server::start(
        open.join("a.sock"),
        setup.peers.clone(),
        setup.log.clone(),
        setup.pairing.clone(),
        Fake::default(),
        crate::platform::system().processes,
    );
    assert_eq!(result.err(), Some("remoteDirInvalid"));
}

#[test]
fn connections_past_the_cap_are_turned_away() {
    // The held connections never say hello. A long hello limit keeps a slow machine from closing them first.
    let setup = setup_with(Limits { hello: Duration::from_secs(10 * 60), ..LIMITS });
    // Connections that have not said hello yet count too. Each one waits until the server counted it:
    // the listen backlog can be shorter than the cap, so a slow accept thread can refuse a later connect.
    let deadline = Instant::now() + crate::test_support::WAIT_BOUND;
    let held: Vec<_> = (0..MAX_CONNECTIONS)
        .map(|count| {
            let stream = LocalStream::connect(&setup.socket).unwrap();
            while setup.server.shared.live.load(Ordering::SeqCst) <= count {
                assert!(Instant::now() < deadline, "the server did not count the held connections");
                thread::sleep(Duration::from_millis(1));
            }
            stream
        })
        .collect();
    let over = LocalStream::connect(&setup.socket).unwrap();
    // The test sends nothing. The server never reads, and a close with unread input can reset the
    // connection on macOS before the answer is read. A busy machine can also make the server close
    // first, and then socket options fail with EINVAL, so only the timeout is skipped.
    let _ = over.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(over);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), r#"{"error":"busy"}"#);
    drop(held);
}

#[test]
fn one_peer_may_hold_only_a_few_connections_and_others_are_not_affected() {
    let setup = setup("per-peer");
    setup.pair(ID_A, true, false);
    setup.pair(ID_B, true, false);
    let mut held = Vec::new();
    for _ in 0..MAX_PER_PEER {
        let (mut stream, mut reader) = setup.connect(ID_A);
        assert_eq!(
            ask(&mut stream, &mut reader, status()),
            serde_json::json!({"ok": "done"})
        );
        held.push((stream, reader));
    }
    let (_stream, mut reader) = setup.connect(ID_A);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), r#"{"error":"busy"}"#);
    let (mut other, mut other_reader) = setup.connect(ID_B);
    assert_eq!(
        ask(&mut other, &mut other_reader, status()),
        serde_json::json!({"ok": "done"})
    );
    // A closed connection frees its place.
    let (first, first_reader) = held.remove(0);
    drop((first, first_reader));
    for _ in 0..50 {
        if setup.server.shared.lock().open.values().filter(|open| open.peer == ID_A).count()
            < MAX_PER_PEER
        {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let (mut again, mut again_reader) = setup.connect(ID_A);
    assert_eq!(
        ask(&mut again, &mut again_reader, status()),
        serde_json::json!({"ok": "done"})
    );
}

#[test]
fn a_slow_drip_of_one_request_line_is_cut_but_an_idle_connection_is_not() {
    let setup = setup_with(Limits {
        line: Duration::from_millis(400),
        idle: Duration::from_secs(5),
        ..LIMITS
    });
    setup.pair(ID_A, true, false);
    let (mut stream, mut reader) = setup.connect(ID_A);
    assert_eq!(
        ask(&mut stream, &mut reader, status()),
        serde_json::json!({"ok": "done"})
    );
    // Quiet between lines is fine.
    thread::sleep(Duration::from_millis(700));
    assert_eq!(
        ask(&mut stream, &mut reader, status()),
        serde_json::json!({"ok": "done"})
    );
    // One byte at a time, never finishing the line.
    let started = Instant::now();
    for byte in b"{\"request\":{\"command\":\"getStatuses\"" {
        if stream.write_all(&[*byte]).is_err() {
            break;
        }
        thread::sleep(Duration::from_millis(60));
    }
    assert!(at_end(&mut reader));
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[test]
fn the_line_clock_starts_at_the_first_byte_and_stops_at_the_end_mark() {
    let at = Instant::now();
    let later = at + Duration::from_secs(1);
    assert_eq!(line_began(None, b"", at), None);
    assert_eq!(line_began(None, b"abc", at), Some(at));
    assert_eq!(line_began(Some(at), b"def", later), Some(at));
    assert_eq!(line_began(Some(at), b"end\n", later), None);
    assert_eq!(line_began(Some(at), b"end\nnext", later), Some(later));
    assert_eq!(line_began(None, b"one\ntwo\n", later), None);
}

/// The helper and the server together, with a byte stream in place of sshd.
#[test]
fn the_helper_relays_requests_and_answers_over_the_socket() {
    let setup = setup("relay");
    setup.pair(ID_A, true, false);
    let sink = Sink::default();
    let input = format!(
        "{}\n{}\n",
        serde_json::json!({"request": status()}),
        serde_json::json!({"request": {"command": "getDevices"}})
    );
    let id = helper::Role::Peer(DeviceId::parse(ID_A).unwrap());
    let code = helper::session(
        &setup.socket,
        &id,
        std::io::Cursor::new(input.into_bytes()),
        helper::Output::new(sink.clone()),
    );
    assert_eq!(code, 0);
    assert_eq!(
        sink.text(),
        "{\"ok\":\"done\"}\n{\"error\":\"localOnly\"}\n"
    );
}

#[test]
fn the_helper_ends_with_an_error_for_an_oversize_line_and_for_an_unknown_peer() {
    let setup = setup("relay-bad");
    setup.pair(ID_A, true, false);
    let id = helper::Role::Peer(DeviceId::parse(ID_A).unwrap());
    let sink = Sink::default();
    let mut big = vec![b'a'; MAX_DISPATCH_LINE + 1];
    big.push(b'\n');
    let code = helper::session(
        &setup.socket,
        &id,
        std::io::Cursor::new(big),
        helper::Output::new(sink.clone()),
    );
    assert_eq!(code, helper::EXIT_TOO_LONG);
    assert!(sink.text().contains("lineTooLong"));

    let stranger = helper::Role::Peer(DeviceId::parse(ID_B).unwrap());
    let sink = Sink::default();
    let code = helper::session(
        &setup.socket,
        &stranger,
        std::io::Cursor::new(Vec::new()),
        helper::Output::new(sink.clone()),
    );
    assert_eq!(code, 0);
    assert_eq!(sink.text(), "{\"error\":\"notPaired\"}\n");
}

/// Connects as a device that is pairing, and sends the lines.
fn pairing_talk(setup: &Setup, lines: &[&str]) -> Vec<String> {
    let mut stream = LocalStream::connect(&setup.socket).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    writeln!(stream, "{{\"hello\":{{\"pair\":true}}}}").unwrap();
    for line in lines {
        writeln!(stream, "{line}").unwrap();
    }
    let mut answers = Vec::new();
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        answers.push(line.trim().to_owned());
        line.clear();
    }
    answers
}

#[test]
fn a_pair_hello_is_served_only_while_a_window_is_open() {
    let setup = setup("pair-hello");
    assert_eq!(
        pairing_talk(&setup, &[]),
        [r#"{"error":"pairingClosed"}"#]
    );
    setup
        .pairing
        .open(PeerPermissions::default())
        .unwrap();
    // The session runs, and a line that is not a start message ends it.
    assert_eq!(
        pairing_talk(&setup, &["{\"request\":{}}"]),
        [r#"{"error":"badMessage"}"#]
    );
    // A pairing connection is not a device, and no peer is needed for it.
    assert!(setup.server.connected().is_empty());
    setup.pairing.close().unwrap();
    assert_eq!(
        pairing_talk(&setup, &[]),
        [r#"{"error":"pairingClosed"}"#]
    );
}

#[test]
fn a_silent_pairing_client_is_cut_and_frees_the_slot() {
    let setup = setup_with(Limits {
        start: Duration::from_millis(300),
        ..LIMITS
    });
    setup
        .pairing
        .open(PeerPermissions::default())
        .unwrap();
    let stream = LocalStream::connect(&setup.socket).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut writer = stream.try_clone().unwrap();
    writeln!(writer, "{{\"hello\":{{\"pair\":true}}}}").unwrap();
    // A second pairing connection is turned away while the first one holds the slot.
    thread::sleep(Duration::from_millis(100));
    assert_eq!(pairing_talk(&setup, &[]), [r#"{"error":"pairingBusy"}"#]);
    let started = Instant::now();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), r#"{"error":"pairingFailed"}"#);
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(at_end(&mut reader));
    // The slot is free at once: the next client is served, and a bad line ends it.
    assert_eq!(
        pairing_talk(&setup, &["{\"request\":{}}"]),
        [r#"{"error":"badMessage"}"#]
    );
}

#[test]
fn a_pairing_session_ends_when_the_server_stops() {
    let setup = setup("pair-stop");
    setup
        .pairing
        .open(PeerPermissions::default())
        .unwrap();
    let stream = LocalStream::connect(&setup.socket).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut writer = stream.try_clone().unwrap();
    writeln!(writer, "{{\"hello\":{{\"pair\":true}}}}").unwrap();
    thread::sleep(Duration::from_millis(300));
    assert_eq!(setup.server.connected().len(), 1);
    setup.server.close_all();
    let mut reader = BufReader::new(stream);
    assert!(at_end(&mut reader));
}

/// A controller that reaches the app socket through the real helper, in this process.
fn controller(setup: &Setup, peer: &str) -> (crate::remote::client::Clients, Arc<AtomicUsize>) {
    let opened = Arc::new(AtomicUsize::new(0));
    let clients = crate::remote::client::Clients::with_limits(
        crate::remote::client::testing::HelperTransport {
            socket: setup.socket.clone(),
            peer: peer.to_owned(),
            opened: opened.clone(),
        },
        Duration::from_secs(5),
        Duration::from_millis(150),
    );
    (clients, opened)
}

fn target() -> crate::remote::controlled::Controlled {
    crate::remote::controlled::testing::device(ID_B, "Studio")
}

#[test]
fn the_client_gets_answers_and_refusals_from_the_real_helper_and_server() {
    let setup = setup("client-round");
    setup.pair(ID_A, true, false);
    let (clients, opened) = controller(&setup, ID_A);
    assert_eq!(clients.call(&target(), &status()), Ok(serde_json::json!("done")));
    assert!(clients.connected(&target().id));
    // The refusals of the target reach the controller as they are.
    assert_eq!(
        clients.call(&target(), &serde_json::json!({"command": "getDevices"})),
        Err("localOnly")
    );
    let launch = serde_json::json!({"command": "setSeenVersion", "args": {"version": null}});
    assert_eq!(clients.call(&target(), &launch), Ok(serde_json::json!("done")));
    let own_command = serde_json::json!({"command": "getViewer"});
    assert_eq!(clients.call(&target(), &own_command), Err("localOnly"));
    assert_eq!(opened.load(Ordering::SeqCst), 1, "one link carried all of it");
    // Unknown words and bad requests come back as codes of ours.
    assert_eq!(
        clients.call(&target(), &serde_json::json!({"command": "nope"})),
        Err("badRequest")
    );
}

#[test]
fn a_paired_device_with_no_permission_may_ask_who_answers_and_nothing_else() {
    let setup = setup("client-session");
    setup.pair(ID_A, false, false);
    let (clients, _) = controller(&setup, ID_A);
    assert_eq!(
        clients.call(&target(), &serde_json::json!({"command": "getSession"})),
        Ok(serde_json::json!("done"))
    );
    assert_eq!(clients.call(&target(), &status()), Err("notPermitted"));
}

#[test]
fn an_unknown_device_cannot_even_ask_who_answers() {
    let setup = setup("client-unknown");
    let (clients, _) = controller(&setup, ID_A);
    assert_eq!(
        clients.call(&target(), &serde_json::json!({"command": "getSession"})),
        Err("notPaired")
    );
    assert!(!clients.connected(&target().id));
}

#[test]
fn a_server_that_stops_ends_the_session_and_the_next_call_after_the_wait_reconnects() {
    let setup = setup("client-restart");
    setup.pair(ID_A, true, false);
    let (clients, opened) = controller(&setup, ID_A);
    assert!(clients.call(&target(), &status()).is_ok());
    setup.server.stop();
    // The app is gone, so the retry reaches a helper that says so.
    let ended = clients.call(&target(), &status());
    assert_eq!(ended, Err("appNotRunning"));
    assert!(!clients.connected(&target().id));
    let links = opened.load(Ordering::SeqCst);
    assert_eq!(links, 2, "one retry for that request and no more");
    // Inside the wait there is no new link.
    assert_eq!(clients.call(&target(), &status()), Err("appNotRunning"));
    assert_eq!(opened.load(Ordering::SeqCst), links);
    // The app starts again, and the next call after the wait works.
    let again = Server::start(
        setup.socket.clone(),
        setup.peers.clone(),
        setup.log.clone(),
        setup.pairing.clone(),
        Fake::default(),
        crate::platform::system().processes,
    )
    .unwrap();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(clients.call(&target(), &status()), Ok(serde_json::json!("done")));
    assert!(clients.connected(&target().id));
    again.stop();
}

#[test]
fn a_peer_that_is_removed_ends_the_session_of_the_client() {
    let setup = setup("client-removed");
    setup.pair(ID_A, true, false);
    let (clients, _) = controller(&setup, ID_A);
    assert!(clients.call(&target(), &status()).is_ok());
    setup.peers.remove(ID_A).unwrap();
    setup.server.close_peer(ID_A);
    assert_eq!(clients.call(&target(), &status()), Err("notPaired"));
}

// The shell sessions: a real helper function, the real server, and `sh` in place of the login shell.
// The helper opens its own terminal for it.

fn grant_shell(setup: &Setup, id: &str, until: crate::devices::ShellUntil) {
    setup.pair(id, true, false);
    setup.peers.set_shell(id, Some(until)).unwrap();
}

/// A shell session of the helper on a thread: what it printed, its exit code when it ends, and
/// the input of the other device, which stays open while the test holds it.
struct ShellRun {
    sink: Sink,
    result: std::sync::mpsc::Receiver<i32>,
    input: LocalStream,
}

fn run_shell(setup: &Setup, id: &str, build: impl FnOnce(&std::path::Path) -> std::process::Command + Send + 'static) -> ShellRun {
    let (socket, peer) = (setup.socket.clone(), DeviceId::parse(id).unwrap());
    let sink = Sink::default();
    let (done, result) = std::sync::mpsc::channel();
    let (input, theirs) = LocalStream::pair().unwrap();
    let output = sink.clone();
    thread::spawn(move || {
        let code = helper::shell_session_with(
            &socket,
            &peer,
            theirs,
            Some(PathBuf::from("/bin/sh")),
            &helper::Output::new(output),
            &*crate::platform::system().processes,
            Duration::from_millis(500),
            build,
        );
        let _ = done.send(code);
    });
    ShellRun { sink, result, input }
}

/// The stand-in shell writes the id of its `sleep` to the file.
fn start_shell(setup: &Setup, id: &str, pids: &std::path::Path) -> ShellRun {
    let pids = pids.to_path_buf();
    run_shell(setup, id, move |_| {
        let mut command = crate::spawn::command("/bin/sh");
        command.args(["-c", &format!("sleep 60 & echo $! > '{}'; wait", pids.display())]);
        command
    })
}

/// The frames that the helper sent after its first line, and that line.
fn frames_of(sink: &Sink) -> (String, Vec<crate::remote::terminal::Frame>) {
    let bytes = sink.0.lock().unwrap().clone();
    let Some(end) = bytes.iter().position(|&byte| byte == b'\n') else { return (String::new(), Vec::new()) };
    let mut rest = std::io::Cursor::new(bytes[end + 1..].to_vec());
    let mut frames = Vec::new();
    while let Ok(Some(frame)) = crate::remote::terminal::Frame::read(&mut rest) {
        frames.push(frame);
    }
    (String::from_utf8_lossy(&bytes[..=end]).into_owned(), frames)
}

/// What the shell printed so far.
fn screen(sink: &Sink) -> String {
    let bytes: Vec<u8> = frames_of(sink).1.into_iter().flat_map(|frame| match frame {
        crate::remote::terminal::Frame::Data(bytes) => bytes,
        _ => Vec::new(),
    }).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn wait_for_screen(sink: &Sink, text: &str) {
    let until = Instant::now() + crate::test_support::WAIT_BOUND;
    while !screen(sink).contains(text) {
        assert!(Instant::now() < until, "{text:?} never came: {:?}", screen(sink));
        thread::sleep(Duration::from_millis(10));
    }
}

fn type_keys(input: &mut LocalStream, text: &[u8]) {
    for chunk in text.chunks(crate::remote::terminal::MAX_KEYS) {
        input.write_all(&crate::remote::terminal::Frame::Keys(chunk.to_vec()).encode()).unwrap();
    }
}

/// The process id after `marker=` on the screen. The echo of the typed line shows `$!` there.
fn number_after(sink: &Sink, marker: &str) -> i32 {
    wait_for_screen(sink, marker);
    let until = Instant::now() + crate::test_support::WAIT_BOUND;
    loop {
        let text = screen(sink);
        let found = text.match_indices(marker).find_map(|(at, _)| {
            let digits: String = text[at + marker.len()..].chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        });
        if let Some(pid) = found {
            return pid;
        }
        assert!(Instant::now() < until, "no number after {marker}: {text:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// `ps` says `+` for a process in the foreground group of its terminal.
fn in_foreground(pid: i32) -> bool {
    let out = crate::spawn::command("/bin/ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).contains('+')
}

/// A shell with job control and no startup files of the user.
fn bash(_: &std::path::Path) -> std::process::Command {
    let mut command = crate::spawn::command("/bin/bash");
    command.args(["--noprofile", "--norc", "-i"]).env("PS1", "$ ").env_remove("PROMPT_COMMAND");
    command
}

#[test]
fn the_helper_runs_the_shell_in_a_terminal_of_its_own_with_job_control_signals_and_size() {
    use crate::{devices::ShellUntil, remote::terminal::Frame};
    let setup = setup("shell-pty");
    grant_shell(&setup, ID_A, ShellUntil::OFF);
    let mut shell = run_shell(&setup, ID_A, bash);
    wait_for_screen(&shell.sink, "$ ");
    assert_eq!(frames_of(&shell.sink).0, "{\"ok\":\"shell\"}\n");
    // It is a terminal, with the type that the helper sets and the size that a resize sends.
    shell.input.write_all(&Frame::Resize { rows: 41, cols: 132 }.encode()).unwrap();
    type_keys(&mut shell.input, b"tty -s && echo is-$TERM-$(stty size | tr ' ' x)\n");
    wait_for_screen(&shell.sink, "is-xterm-256color-41x132");
    // A fake key changes nothing and gets one small answer.
    shell.input.write_all(&Frame::Keys(Vec::new()).encode()).unwrap();
    let until = Instant::now() + crate::test_support::WAIT_BOUND;
    while !frames_of(&shell.sink).1.contains(&Frame::Chaff) {
        assert!(Instant::now() < until, "no answer to a fake key");
        thread::sleep(Duration::from_millis(10));
    }
    // Job control: a job in the background comes to the foreground, and Ctrl-C reaches it.
    type_keys(&mut shell.input, b"sleep 60 & echo job=$!\n");
    let job = number_after(&shell.sink, "job=");
    assert!(!in_foreground(job), "a background job is not in the foreground");
    type_keys(&mut shell.input, b"fg\n");
    let until = Instant::now() + crate::test_support::WAIT_BOUND;
    while !in_foreground(job) {
        assert!(Instant::now() < until, "fg did not bring the job forward");
        thread::sleep(Duration::from_millis(10));
    }
    type_keys(&mut shell.input, b"\x03");
    assert!(process_gone(job), "Ctrl-C did not reach the foreground job");
    type_keys(&mut shell.input, b"echo after-$?\n");
    wait_for_screen(&shell.sink, "after-130");
    // Its exit code comes back as the last frame.
    type_keys(&mut shell.input, b"exit 7\n");
    assert_eq!(shell.result.recv_timeout(crate::test_support::WAIT_BOUND).unwrap(), 7);
    assert_eq!(frames_of(&shell.sink).1.last(), Some(&Frame::Exit(7)));
}

#[test]
fn a_frame_that_breaks_a_rule_or_the_end_of_the_input_ends_the_shell() {
    use crate::{devices::ShellUntil, remote::terminal::Frame};
    for ending in ["data", "exit", "garbage", "close"] {
        let setup = setup("shell-bad");
        grant_shell(&setup, ID_A, ShellUntil::OFF);
        let pids = setup.dir.join("pids");
        let mut shell = start_shell(&setup, ID_A, &pids);
        let sleeping = sleeper(&pids);
        match ending {
            // Only paced input comes from the other device.
            "data" => shell.input.write_all(&Frame::Data(b"id\n".to_vec()).encode()).unwrap(),
            "exit" => shell.input.write_all(&Frame::Exit(0).encode()).unwrap(),
            "garbage" => shell.input.write_all(&[9, 0, 1, 0]).unwrap(),
            _ => shell.input.shutdown(std::net::Shutdown::Both).unwrap(),
        }
        let code = shell.result.recv_timeout(crate::test_support::WAIT_BOUND).unwrap_or_else(|_| panic!("{ending}: the helper did not end"));
        assert_eq!(code, crate::platform::HANGUP_EXIT, "{ending}");
        assert!(process_gone(sleeping), "{ending}: the shell group is still running");
    }
}

fn sleeper(pids: &PathBuf) -> i32 {
    for _ in 0..200 {
        if let Some(pid) = fs::read_to_string(pids).ok().and_then(|text| text.trim().parse().ok()) {
            return pid;
        }
        thread::sleep(Duration::from_millis(25));
    }
    panic!("the shell did not start");
}

fn process_gone(pid: i32) -> bool {
    for _ in 0..200 {
        if !crate::platform::process_exists(pid) {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    false
}

fn shell_open(setup: &Setup) -> bool {
    setup.server.shared.lock().open.values().any(|open| open.kind == Use::Shell)
}

#[test]
fn the_helper_refuses_a_shell_without_an_active_grant_and_starts_nothing() {
    use crate::devices::ShellUntil;
    let setup = setup("shell-refused");
    setup.pair(ID_A, true, true);
    for until in [None, Some(ShellUntil::At(1))] {
        setup.peers.set_shell(ID_A, until).unwrap();
        let sink = Sink::default();
        let code = helper::shell_session_with(
            &setup.socket,
            &DeviceId::parse(ID_A).unwrap(),
            std::io::empty(),
            Some(PathBuf::from("/bin/sh")),
            &helper::Output::new(sink.clone()),
            &crate::platform::fake::Processes::default(),
            Duration::from_secs(1),
            |_| panic!("no shell may start"),
        );
        assert_eq!(code, helper::EXIT_REFUSED);
        assert_eq!(sink.text(), "{\"error\":\"notPermitted\"}\n");
    }
    assert!(!shell_open(&setup));
    let log = setup.log.read();
    assert!(log.iter().all(|entry| entry.request == "shellStart" && entry.outcome == "notPermitted"));
    assert_eq!((log.len(), log[0].count), (1, 2), "two refusals, one line");
    // A device that is not paired gets nothing either.
    let stranger = DeviceId::parse(ID_B).unwrap();
    let sink = Sink::default();
    let code = helper::shell_session_with(
        &setup.socket, &stranger, std::io::empty(), Some(PathBuf::from("/bin/sh")), &helper::Output::new(sink.clone()),
        &crate::platform::fake::Processes::default(), Duration::from_secs(1), |_| panic!("no shell may start"),
    );
    assert_eq!(code, helper::EXIT_REFUSED);
}

#[test]
fn the_pairing_hello_cannot_ask_for_a_shell() {
    let setup = setup("shell-pair");
    for hello in [
        serde_json::json!({"hello": {"pair": true, "shell": true}}),
        serde_json::json!({"hello": {"shell": true}}),
        serde_json::json!({"hello": {"peer": ID_A, "pair": true, "shell": true}}),
    ] {
        let stream = LocalStream::connect(&setup.socket).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        writeln!(&stream, "{hello}").unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        assert_eq!(line, "{\"error\":\"badHello\"}\n", "{hello}");
    }
    assert!(!shell_open(&setup));
}

#[test]
fn a_shell_runs_while_the_grant_lasts_and_each_way_to_end_it_ends_the_session() {
    use crate::devices::ShellUntil;
    for ending in ["revoke", "cut", "remove", "stop"] {
        let setup = setup("shell-ends");
        grant_shell(&setup, ID_A, ShellUntil::OFF);
        let pids = setup.dir.join("pids");
        let shell = start_shell(&setup, ID_A, &pids);
        let sleeping = sleeper(&pids);
        assert!(shell_open(&setup), "{ending}");
        // A shell is not a connection that makes the device show as connected.
        assert!(!setup.server.connected().contains(ID_A));
        match ending {
            "revoke" => {
                setup.peers.set_shell(ID_A, None).unwrap();
                setup.server.close_shell(ID_A);
            }
            "cut" => {
                setup.peers.clear().unwrap();
                setup.server.close_all();
            }
            "remove" => {
                setup.peers.remove(ID_A).unwrap();
                setup.server.close_peer(ID_A);
            }
            _ => setup.server.stop(),
        }
        shell.result.recv_timeout(crate::test_support::WAIT_BOUND).unwrap_or_else(|_| panic!("{ending}: the helper did not end"));
        assert!(process_gone(sleeping), "{ending}: the shell group is still running");
        // The shell's code goes to the other device as the last frame.
        assert_eq!(frames_of(&shell.sink).1.last(), Some(&crate::remote::terminal::Frame::Exit(crate::platform::HANGUP_EXIT)), "{ending}");
        for _ in 0..100 {
            if setup.log.read().iter().any(|entry| entry.request == "shellEnd") {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        let events: Vec<_> = setup.log.read().iter().rev().map(|entry| (entry.request.clone(), entry.outcome.clone())).collect();
        assert_eq!(
            events,
            [("shellStart".to_owned(), "ok".to_owned()), ("shellEnd".to_owned(), "ok".to_owned())],
            "{ending}"
        );
    }
}

/// The other end of the ssh session that is gone: the first line goes, then every write fails.
#[derive(Clone, Default)]
struct Gone(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl std::io::Write for Gone {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A shell that keeps printing after the other device is gone fills its terminal. Ending it must
/// still end the helper: a terminal that nobody reads holds the exit of the shell for good.
#[test]
fn a_shell_whose_output_nobody_reads_still_ends() {
    use crate::devices::ShellUntil;
    let setup = setup("shell-unread");
    grant_shell(&setup, ID_A, ShellUntil::OFF);
    let (socket, peer) = (setup.socket.clone(), DeviceId::parse(ID_A).unwrap());
    let (done, result) = std::sync::mpsc::channel();
    let (input, theirs) = LocalStream::pair().unwrap();
    thread::spawn(move || {
        let code = helper::shell_session_with(
            &socket,
            &peer,
            theirs,
            Some(PathBuf::from("/bin/sh")),
            &helper::Output::new(Gone::default()),
            &*crate::platform::system().processes,
            Duration::from_millis(500),
            |_| {
                let mut command = crate::spawn::command("/bin/sh");
                command.args(["-c", "trap '' HUP; while :; do echo 0123456789abcdef0123456789abcdef; done"]);
                command
            },
        );
        let _ = done.send(code);
    });
    // The terminal fills while nobody reads it, then the other device goes.
    thread::sleep(Duration::from_millis(500));
    drop(input);
    result.recv_timeout(crate::test_support::WAIT_BOUND).expect("the helper ended");
}

#[test]
fn revoking_a_shell_leaves_the_other_connections_of_the_device_open() {
    use crate::devices::ShellUntil;
    let setup = setup("shell-keeps");
    grant_shell(&setup, ID_A, ShellUntil::OFF);
    let (mut stream, mut reader) = setup.connect(ID_A);
    assert_eq!(ask(&mut stream, &mut reader, status()), serde_json::json!({"ok": "done"}));
    let pids = setup.dir.join("pids");
    let shell = start_shell(&setup, ID_A, &pids);
    let sleeping = sleeper(&pids);
    setup.server.close_shell(ID_A);
    shell.result.recv_timeout(crate::test_support::WAIT_BOUND).unwrap();
    assert!(process_gone(sleeping));
    assert_eq!(ask(&mut stream, &mut reader, status()), serde_json::json!({"ok": "done"}));
}
