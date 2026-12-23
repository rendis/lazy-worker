//! Controlling a device that no other one can dial, over a link that it keeps open itself.
//!
//! Some systems have no SSH server that this app can use without an administrator and an open port, such
//! as Windows. There the device that is controlled dials: it opens one link over its own SSH to the device
//! that controls it (`mux:hub:control`, `super::hub`), and opens it again after a cut. The controller
//! holds that link (`super::hub_channels`) and opens one stream in it for each session it needs. A session
//! starts with the same first line as one over SSH (`wire::Opening`), and then it is the same: request
//! lines, or the frames of a shell (`super::terminal`).
//!
//! Who is who does not change with who dials. The device that is controlled knows its controller by the
//! host key that pairing bound, and serves each session with the checks of the app socket
//! (`Server::serve_control`): the peer and its level on every request, and the grant for a shell. The
//! controller knows the device by the key that logs in. A device keeps the link only for a peer, so a
//! device whose person never gave control sends nothing.

use super::{
    client::{End, Pipes},
    hub_channels::HubChannels,
    terminal::{self, Frame},
    wire::{error_line, Opening, Output},
};
use crate::{
    platform::{HostedShell, ShellHost},
    providers::StreamEnd,
};
use std::{
    io::{BufReader, Read, Write},
    sync::{mpsc, Arc},
    thread,
    time::Duration,
};

/// The size of a new terminal, until the first resize frame.
const FIRST_SIZE: (u16, u16) = (24, 80);
/// How often a shell is asked whether it ended.
const LOOK: Duration = Duration::from_millis(50);
/// How long the last output of an ended shell may take to arrive before the exit code goes.
const DRAIN: Duration = Duration::from_secs(1);

struct StreamOver(Arc<dyn StreamEnd>);

impl End for StreamOver {
    fn close(&self) {
        self.0.close();
    }

    /// A stream ends without a word only with its link, so the device went out of reach.
    fn reason(&self) -> &'static str {
        "sshUnreachable"
    }
}

/// Opens one session on the device `device`, in the link that it keeps open here.
pub fn open(channels: &HubChannels, device: &str, opening: &Opening) -> Result<Pipes, &'static str> {
    let stream = channels.open_control(device)?;
    let mut writer = stream.writer;
    let end = Arc::new(StreamOver(stream.end));
    if writer.write_all(opening.line().as_bytes()).is_err() {
        end.close();
        return Err("sshUnreachable");
    }
    Ok(Pipes { reader: stream.reader, writer, end })
}

/// Runs the shell of the person here for a session whose grant the caller holds: says `ok`, relays the
/// frames of `input` and of the terminal, and ends everything the shell started when either side ends.
pub fn run_shell(host: &dyn ShellHost, input: impl Read + Send + 'static, output: impl Write + Send + 'static) {
    let output = Output::new(output);
    let HostedShell { keys, mut screen, control } = match host.open(FIRST_SIZE.0, FIRST_SIZE.1) {
        Ok(shell) => shell,
        Err(_) => return output.line(&error_line("shellUnavailable")),
    };
    output.line(&format!("{}\n", super::attach::OPENED));
    let (ended, closed) = mpsc::channel::<()>();
    {
        let (output, control) = (output.clone(), control.clone());
        thread::spawn(move || {
            relay_input(input, keys, &output, &|rows, cols| control.resize(rows, cols));
            let _ = ended.send(());
        });
    }
    // The terminal is read to its end also when the other device is gone: one that nobody reads can hold
    // the end of its shell.
    let (printed, drained) = mpsc::channel::<()>();
    {
        let output = output.clone();
        thread::spawn(move || {
            let mut chunk = vec![0u8; terminal::MAX_DATA];
            let mut sending = true;
            loop {
                match screen.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(count) => sending = sending && output.raw(&Frame::Data(chunk[..count].to_vec()).encode()),
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = printed.send(());
        });
    }
    let code = loop {
        if let Some(code) = control.exited(LOOK) {
            break code;
        }
        if closed.try_recv() != Err(mpsc::TryRecvError::Empty) {
            break 1;
        }
    };
    control.end();
    let _ = drained.recv_timeout(DRAIN);
    output.raw(&Frame::Exit(code).encode());
}

/// Copies the paced input of the other device into the terminal. Keys go in as they are, and a fake key
/// gets a small answer and nothing else. Returns at the end of the input or at the first frame that
/// breaks a rule.
pub(super) fn relay_input(input: impl Read, mut keys: impl Write, output: &Output, resize: &dyn Fn(u16, u16)) {
    let mut input = BufReader::new(input);
    loop {
        match Frame::read(&mut input) {
            Ok(Some(Frame::Keys(bytes))) if bytes.is_empty() => {
                if !output.raw(&Frame::Chaff.encode()) {
                    return;
                }
            }
            Ok(Some(Frame::Keys(bytes))) => {
                if keys.write_all(&bytes).and_then(|()| keys.flush()).is_err() {
                    return;
                }
            }
            Ok(Some(Frame::Resize { rows, cols })) => resize(rows, cols),
            // Only paced input comes this way.
            Ok(Some(_)) | Ok(None) | Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        capabilities::Level,
        dispatch::{authorize, Origin, Request},
        platform::{fake, LocalStream},
        preferences::Preferences,
        remote::{
            attach::Opened,
            client::{Clients, Transport},
            controlled::Controlled,
            destination::Destination,
            identity::DeviceId,
            log::Log,
            mux,
            now,
            pairing::Pairing,
            peers::{testing::peer, testing::ID_A, testing::ID_B, Peers},
            server::{Handler, Server},
            stream::Service,
            testing::scratch,
        },
    };
    use serde_json::{json, Value};
    use std::sync::Mutex;

    /// The app of the controlled device: its own permission check, and a shell of a test.
    struct Device(Arc<fake::ShellHost>);

    impl Handler for Device {
        fn handle(&self, origin: Origin, request: Request) -> Result<Value, &'static str> {
            authorize(origin, &request, &Preferences::default())?;
            Ok(json!("done"))
        }

        fn shell_host(&self) -> Arc<dyn ShellHost> {
            self.0.clone()
        }

        fn pass_through_stream(&self, _: &str) -> Result<crate::remote::server::StreamServe, &'static str> {
            Ok(Box::new(|mut stream| {
                let mut asked = [0u8; 4];
                if stream.read_exact(&mut asked).is_ok() {
                    let _ = stream.write_all(&asked.to_ascii_uppercase());
                }
            }))
        }

        fn hub_link(&self, _: &str, _: &Service) -> Result<crate::remote::server::StreamServe, &'static str> {
            Ok(Box::new(|mut stream| {
                let _ = stream.write_all(b"held");
            }))
        }
    }

    /// The controlled device `ID_B` and its controller `ID_A`, with a link between them that the first one opened.
    struct Rig {
        server: Arc<Server>,
        peers: Arc<Peers>,
        log: Arc<Log>,
        channels: Arc<HubChannels>,
        shells: Arc<fake::ShellHost>,
        link: Mutex<Option<Arc<mux::Link>>>,
    }

    /// The transport of the controller: every session is a stream of the held link.
    struct Held(Arc<HubChannels>);

    impl Transport for Held {
        fn open(&self, device: &Controlled) -> Result<Pipes, &'static str> {
            open(&self.0, &device.id, &Opening::Dispatch)
        }
    }

    impl Rig {
        fn new(label: &str) -> Self {
            let dir = scratch(label);
            crate::platform::make_private(&dir).unwrap();
            let peers = Arc::new(Peers::open(dir.join("peers.json")).unwrap());
            peers.insert(peer(ID_A, "Studio")).unwrap();
            peers.set_permissions(ID_A, Level::from_legacy(true, false, false, false)).unwrap();
            let log = Arc::new(Log::open(dir.join("log.jsonl")).unwrap());
            let pairing = Arc::new(Pairing::new(peers.clone(), log.clone(), Err("helperPathInvalid"), Arc::new(|| Err("unsupported"))));
            let shells = Arc::new(fake::ShellHost::default());
            let processes = Arc::new(fake::Processes::default());
            let server = Server::start(dir.join("a.sock"), peers.clone(), log.clone(), pairing, Device(shells.clone()), processes).unwrap();
            let rig = Self { server: Arc::new(server), peers, log, channels: Arc::new(HubChannels::new(None)), shells, link: Mutex::default() };
            rig.dial();
            rig
        }

        /// The controlled device opens its link, as `hub::run_link` does over its SSH.
        fn dial(&self) {
            let (here, there) = LocalStream::pair().unwrap();
            let channels = self.channels.clone();
            thread::spawn(move || channels.hold(ID_B, Service::Control, there));
            let server = self.server.clone();
            let accept: mux::Accept = Arc::new(move |mut stream| {
                if stream.write_all(b"{\"ok\":\"stream\"}\n").is_ok() {
                    server.serve_control(ID_A, stream);
                }
            });
            *self.link.lock().unwrap() = Some(mux::Link::start(here, Some(accept)).unwrap());
            until("the link is up", || self.channels.ready(ID_B, &Service::Control));
        }

        fn clients(&self) -> Clients {
            Clients::with_limits(Held(self.channels.clone()), crate::test_support::WAIT_BOUND, Duration::ZERO)
        }

        fn shell(&self) -> Result<Opened, &'static str> {
            Opened::on(open(&self.channels, ID_B, &Opening::Shell)?)
        }

        fn logged(&self, request: &str, outcome: &str) -> bool {
            self.log.read().iter().any(|entry| entry.request == request && entry.outcome == outcome)
        }
    }

    fn until(what: &str, check: impl Fn() -> bool) {
        let bound = std::time::Instant::now() + crate::test_support::WAIT_BOUND;
        while !check() {
            assert!(std::time::Instant::now() < bound, "timed out: {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn device() -> Controlled {
        let destination = Destination::new("me", "pc.local", None).unwrap();
        Controlled::new(&DeviceId::parse(ID_B).unwrap(), "PC", crate::devices::Kind::Desktop, &destination, 1).unwrap()
    }

    fn statuses() -> Value {
        json!({ "command": "getStatuses" })
    }

    #[test]
    fn a_request_goes_through_the_link_of_the_device_and_the_level_there_rules_each_one() {
        let rig = Rig::new("control-requests");
        let clients = rig.clients();
        assert_eq!(clients.call(&device(), &statuses()), Ok(json!("done")));
        // The level is read on every request, on the same open session.
        rig.peers.set_permissions(ID_A, Level::custom([])).unwrap();
        assert_eq!(clients.call(&device(), &statuses()), Err("notPermitted"));
        rig.peers.remove(ID_A).unwrap();
        assert_eq!(clients.call(&device(), &statuses()), Err("notPaired"));
        rig.server.stop();
    }

    #[test]
    fn a_cut_link_is_out_of_reach_at_once_and_works_again_when_the_device_dials_again() {
        let rig = Rig::new("control-cut");
        let clients = rig.clients();
        clients.call(&device(), &statuses()).unwrap();
        rig.link.lock().unwrap().take().unwrap().close();
        until("the link is gone", || !rig.channels.ready(ID_B, &Service::Control));
        assert_eq!(clients.call(&device(), &statuses()), Err("sshUnreachable"));
        rig.dial();
        assert_eq!(clients.call(&device(), &statuses()), Ok(json!("done")));
        rig.server.stop();
    }

    #[test]
    fn the_services_of_both_sides_go_through_the_link_with_their_own_capability() {
        let rig = Rig::new("control-services");
        let layout = crate::remote::Layout::open(&scratch("control-services-app"), &std::env::temp_dir()).unwrap();
        let channels = rig.channels.clone();
        let streams = crate::remote::stream::SshStreams::new(layout, Box::new(move |_| Ok(crate::remote::route::Route::Held(channels.clone()))));
        let read = |mut stream: crate::providers::DeviceStream| {
            let mut text = Vec::new();
            let _ = stream.writer.write_all(b"ping");
            let _ = stream.reader.read_to_end(&mut text);
            String::from_utf8(text).unwrap()
        };
        // The controller uses the internet of the device, while the person there allows it.
        rig.peers.set_permissions(ID_A, Level::custom([])).unwrap();
        assert!(read(streams.open_service(ID_B, &Service::PassThrough).unwrap()).contains("notPermitted"));
        rig.peers.set_permissions(ID_A, Level::custom([crate::capabilities::Capability::PassThrough])).unwrap();
        assert!(read(streams.open_service(ID_B, &Service::PassThrough).unwrap()).ends_with("PING"));
        // The controller shares its own internet with the device, which needs Hub there. It sends nothing before the answer.
        let shared = || {
            let mut text = String::new();
            let _ = streams.open_link(ID_B, &Service::PassThrough).unwrap().reader.read_to_string(&mut text);
            text
        };
        assert!(shared().contains("notPermitted"));
        rig.peers.set_permissions(ID_A, Level::custom([crate::capabilities::Capability::Hub])).unwrap();
        assert_eq!(shared(), "{\"ok\":\"stream\"}\nheld");
        streams.stop();
        rig.server.stop();
    }

    #[test]
    fn a_link_whose_device_left_without_a_word_ends_and_one_that_answers_stays() {
        let channels = Arc::new(HubChannels::new(None).beating(Duration::from_millis(20), Duration::from_millis(300)));
        let hold = |there: LocalStream| {
            let channels = channels.clone();
            thread::spawn(move || channels.hold(ID_B, Service::Control, there))
        };
        let (here, there) = LocalStream::pair().unwrap();
        let beats = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let accept: mux::Accept = {
            let beats = beats.clone();
            Arc::new(move |mut stream| {
                beats.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = stream.write_all(b"{\"ok\":\"stream\"}\n");
            })
        };
        let held = hold(there);
        let link = mux::Link::start(here, Some(accept)).unwrap();
        until("it is asked again and again", || beats.load(std::sync::atomic::Ordering::SeqCst) > 5);
        assert!(channels.ready(ID_B, &Service::Control));
        link.close();
        held.join().unwrap();

        // Nobody reads this end, and it stays open: a device that lost its network.
        let (_silent, there) = LocalStream::pair().unwrap();
        let held = hold(there);
        until("the link is up", || channels.ready(ID_B, &Service::Control));
        held.join().unwrap();
        assert!(!channels.ready(ID_B, &Service::Control));
    }

    #[test]
    fn a_shell_needs_its_grant_relays_both_ways_and_ends_with_the_grant() {
        let rig = Rig::new("control-shell");
        assert_eq!(rig.shell().err(), Some("notPermitted"));
        assert!(rig.logged("shellStart", "notPermitted"));
        rig.peers.set_shell(ID_A, Some(crate::devices::ShellUntil::At(now() + 600))).unwrap();

        // A shell that exits by itself gives its code after its last output.
        let run = |opened: Opened| {
            let (mine, app) = LocalStream::pair().unwrap();
            thread::spawn(move || opened.serve(crate::platform::Duplex::new(app)));
            mine
        };
        let mut terminal = run(rig.shell().unwrap());
        terminal.set_read_timeout(Some(crate::test_support::WAIT_BOUND)).unwrap();
        terminal.write_all(&Frame::Resize { rows: 40, cols: 120 }.encode()).unwrap();
        terminal.write_all(&Frame::Data(b"hi exit\r".to_vec()).encode()).unwrap();
        let mut shown = Vec::new();
        let code = loop {
            match Frame::read(&mut terminal).unwrap() {
                Some(Frame::Data(bytes)) => shown.extend(bytes),
                Some(Frame::Exit(code)) => break code,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!((shown.as_slice(), code), (&b"HI EXIT\r"[..], 7));
        until("the size arrives", || rig.shells.sizes.all().contains(&(40, 120)));
        until("the end is logged", || rig.logged("shellEnd", "ok"));

        // One that is open ends with its grant.
        rig.shells.ended.store(false, std::sync::atomic::Ordering::SeqCst);
        let mut terminal = run(rig.shell().unwrap());
        rig.peers.set_shell(ID_A, None).unwrap();
        rig.server.close_shell(ID_A);
        while !matches!(Frame::read(&mut terminal), Ok(None) | Err(_)) {}
        until("the shell is ended", || rig.shells.ended.load(std::sync::atomic::Ordering::SeqCst));
        rig.server.stop();
    }

    #[test]
    fn a_session_of_another_kind_is_refused() {
        let rig = Rig::new("control-kind");
        let mut pipes = open(&rig.channels, ID_B, &Opening::Pair).unwrap();
        let mut line = String::new();
        pipes.reader.read_to_string(&mut line).unwrap();
        assert_eq!(line, "{\"error\":\"commandNotAllowed\"}\n");
        rig.server.stop();
    }
}
