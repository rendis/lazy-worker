//! The shell sessions: a real helper function, the real server, and `sh` in place of the login shell. The helper opens
//! its own terminal for it.

use super::*;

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
        let code = helper::shell::shell_session_with(
            &socket,
            &peer,
            theirs,
            Some(PathBuf::from("/bin/sh")),
            &crate::remote::wire::Output::new(output),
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
        let code = helper::shell::shell_session_with(
            &setup.socket,
            &DeviceId::parse(ID_A).unwrap(),
            std::io::empty(),
            Some(PathBuf::from("/bin/sh")),
            &crate::remote::wire::Output::new(sink.clone()),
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
    let code = helper::shell::shell_session_with(
        &setup.socket, &stranger, std::io::empty(), Some(PathBuf::from("/bin/sh")), &crate::remote::wire::Output::new(sink.clone()),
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
        let code = helper::shell::shell_session_with(
            &socket,
            &peer,
            theirs,
            Some(PathBuf::from("/bin/sh")),
            &crate::remote::wire::Output::new(Gone::default()),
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
