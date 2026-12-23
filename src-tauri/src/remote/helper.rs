//! What runs when sshd starts `<app> remote --peer <id>` or `<app> remote --pair`.
//!
//! The remote command is always `lw`, so the process list shows nothing of what a session is for.
//! The first line of the session says it (`wire::Opening`), read with a bound and refused unless it
//! is one of the exact lines there.
//!
//! The helper relays bounded lines between its input and the app socket, and nothing else. It
//! starts before any window code, it passes nothing to a shell, and it prints no detail to stderr.
//! sshd never makes a terminal for us: no line of ours carries `pty`, and a session that comes with
//! one is refused. One exception is a shell (`{"op":"shell"}`): while the user at this device has
//! granted a full shell, the helper opens a terminal of its own (`openpty`), starts that user's own
//! login shell in it as the leader of a new session, and relays the frames of `super::terminal`
//! between ssh and that terminal. It ends the shell when the grant ends or the other side goes, and
//! sends its exit code. It never hands the shell any text from the request. The other exception is
//! a link (`{"op":"stream","name":"mux:<service>"}`, and `mux:hub:<service>`): while the peer has
//! Control here, the helper copies bytes between ssh and the app, which carries a link of many
//! streams on them (see `super::stream`).

#[cfg(unix)]
pub mod shell;

use super::{
    identity::DeviceId,
    app_socket::connect,
    stream::StreamName,
    wire::{error_line, read_line, LineError, Opening, MAX_DISPATCH_LINE, MAX_OPENING_LINE, MAX_RESPONSE_LINE, REMOTE_WORD},
};
use crate::platform::Duplex;
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

pub const EXIT_APP_NOT_RUNNING: i32 = 1;
pub const EXIT_REFUSED: i32 = 2;
pub const EXIT_TOO_LONG: i32 = 3;

/// Who the helper speaks for: a paired device, or a device that is pairing.
#[derive(Clone, Debug, PartialEq)]
pub enum Role {
    Peer(DeviceId),
    Pair,
}

/// The arguments after `remote`: exactly `--peer <id>` or exactly `--pair`.
pub fn parse_args(args: &[OsString]) -> Result<Role, &'static str> {
    match args {
        [flag, id] if flag == "--peer" => DeviceId::parse(id.to_str().ok_or("argumentsInvalid")?)
            .map(Role::Peer)
            .map_err(|_| "argumentsInvalid"),
        [flag] if flag == "--pair" => Ok(Role::Pair),
        _ => Err("argumentsInvalid"),
    }
}

/// The remote command: exactly `lw` for every role, so the process titles of sshd here never say
/// what a session is for. That comes in its first line (`read_opening`).
pub fn check_command(original: Option<&str>) -> Result<(), &'static str> {
    (original == Some(REMOTE_WORD)).then_some(()).ok_or("commandNotAllowed")
}

/// What the session is for, and whether its role may ask for it. It names it in its first line,
/// read with a bound: a dispatch, a link (`stream`), or a shell for a peer, a pairing for the
/// pairing key. A session that came with a terminal is refused: no line of ours lets sshd make one,
/// so such a session did not come from us. Anything else is refused before the app hears of it.
pub fn read_opening(role: &Role, tty: bool, input: &mut impl BufRead) -> Result<Opening, &'static str> {
    if tty {
        return Err("commandNotAllowed");
    }
    let opening = match read_line(input, MAX_OPENING_LINE) {
        Ok(Some(line)) => Opening::parse(&line),
        Ok(None) | Err(_) => None,
    };
    match (role, opening) {
        (Role::Peer(_), Some(opening @ (Opening::Dispatch | Opening::Stream(_) | Opening::Shell))) => Ok(opening),
        (Role::Pair, Some(Opening::Pair)) => Ok(Opening::Pair),
        _ => Err("commandNotAllowed"),
    }
}

/// The writer that the two relay threads share, so their lines never mix.
#[derive(Clone)]
pub struct Output(Arc<Mutex<Box<dyn Write + Send>>>);

impl Output {
    pub fn new(writer: impl Write + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(Box::new(writer))))
    }

    fn line(&self, line: &str) {
        let mut writer = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let _ = writer
            .write_all(line.as_bytes())
            .and_then(|()| writer.flush());
    }

    /// Bytes of a stream, as they came, at once.
    fn raw(&self, bytes: &[u8]) -> bool {
        let mut writer = self.0.lock().unwrap_or_else(|error| error.into_inner());
        writer.write_all(bytes).and_then(|()| writer.flush()).is_ok()
    }

    fn bytes(&self, line: &[u8]) {
        let mut writer = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let _ = writer
            .write_all(line)
            .and_then(|()| writer.write_all(b"\n"))
            .and_then(|()| writer.flush());
    }
}

/// The first line for the app: who is on the other end.
fn hello(role: &Role) -> serde_json::Value {
    match role {
        Role::Peer(peer) => serde_json::json!({ "hello": { "peer": peer.as_str() } }),
        Role::Pair => serde_json::json!({ "hello": { "pair": true } }),
    }
}

/// Relays between `input` and the app socket until one side ends. Returns the exit code.
pub fn session(
    socket: &Path,
    role: &Role,
    input: impl Read + Send + 'static,
    output: Output,
) -> i32 {
    let fail = |code: &str, exit: i32| {
        output.line(&error_line(code));
        exit
    };
    let stream = match connect(socket) {
        Ok(stream) => stream,
        Err(code) => return fail(code, EXIT_APP_NOT_RUNNING),
    };
    let (Ok(mut writer), Ok(reader)) = (stream.try_clone(), stream.try_clone()) else {
        return fail("remoteUnavailable", EXIT_APP_NOT_RUNNING);
    };
    let hello = format!("{}\n", hello(role));
    if writer.write_all(hello.as_bytes()).is_err() {
        return fail("remoteUnavailable", EXIT_APP_NOT_RUNNING);
    }

    // The input side may block on a terminal that never ends, so it is left behind when the app ends the session.
    let too_long = Arc::new(Mutex::new(false));
    {
        let (output, too_long) = (output.clone(), too_long.clone());
        thread::spawn(move || {
            let mut input = BufReader::new(input);
            loop {
                match read_line(&mut input, MAX_DISPATCH_LINE) {
                    Ok(Some(mut line)) => {
                        line.push(b'\n');
                        if writer.write_all(&line).is_err() {
                            break;
                        }
                    }
                    Err(LineError::TooLong) => {
                        *too_long.lock().unwrap_or_else(|error| error.into_inner()) = true;
                        output.line(&error_line("lineTooLong"));
                        let _ = writer.shutdown(std::net::Shutdown::Both);
                        return;
                    }
                    Ok(None) | Err(LineError::Io) => break,
                }
            }
            // The end of the input ends the session. The app answers what is pending, then closes.
            let _ = writer.shutdown(std::net::Shutdown::Write);
        });
    }

    // The app may end the session with a half close, so the reads go through `Duplex`.
    let mut responses = BufReader::new(Duplex::new(reader));
    loop {
        match read_line(&mut responses, MAX_RESPONSE_LINE) {
            Ok(Some(line)) => output.bytes(&line),
            Ok(None) | Err(LineError::Io) => break,
            Err(LineError::TooLong) => {
                output.line(&error_line("responseTooLong"));
                return EXIT_TOO_LONG;
            }
        }
    }
    if *too_long.lock().unwrap_or_else(|error| error.into_inner()) {
        EXIT_TOO_LONG
    } else {
        0
    }
}

/// How long the app has to answer the first line of a link or of a shell.
const ANSWER: Duration = Duration::from_secs(10);

/// The first line of a stream session. The app answers `ok` only while the grant covers that name.
fn stream_hello(peer: &DeviceId, name: &StreamName) -> serde_json::Value {
    serde_json::json!({ "hello": { "peer": peer.as_str(), "stream": name.argument() } })
}

/// Runs one stream: asks the app, passes its status line on, and then copies bytes both ways
/// until either side closes. The app ends it when the grant ends. Nothing is read or changed here.
pub(crate) fn stream_session(
    socket: &Path,
    peer: &DeviceId,
    name: &StreamName,
    input: impl Read + Send + 'static,
    output: &Output,
) -> i32 {
    let fail = |code: &str, exit: i32| {
        output.line(&error_line(code));
        exit
    };
    let stream = match connect(socket) {
        Ok(stream) => stream,
        Err(code) => return fail(code, EXIT_APP_NOT_RUNNING),
    };
    let (Ok(mut writer), Ok(reader)) = (stream.try_clone(), stream.try_clone()) else {
        return fail("remoteUnavailable", EXIT_APP_NOT_RUNNING);
    };
    if writer.write_all(format!("{}\n", stream_hello(peer, name)).as_bytes()).is_err() {
        return fail("remoteUnavailable", EXIT_APP_NOT_RUNNING);
    }
    let _ = reader.set_read_timeout(Some(ANSWER));
    // The app may end the session with a half close, so the reads go through `Duplex`.
    let mut answers = BufReader::new(Duplex::new(reader));
    let answer = match read_line(&mut answers, MAX_RESPONSE_LINE) {
        Ok(Some(line)) => serde_json::from_slice::<serde_json::Value>(&line).ok(),
        _ => None,
    };
    let Some(answer) = answer else { return fail("remoteUnavailable", EXIT_REFUSED) };
    if answer.get("ok").and_then(|ok| ok.as_str()) != Some("stream") {
        // Only a word of ours goes on, never other text.
        let code = answer
            .get("error")
            .and_then(|code| code.as_str())
            .filter(|code| code.len() <= 48 && code.bytes().all(|byte| byte.is_ascii_alphanumeric()))
            .unwrap_or("remoteUnavailable");
        return fail(code, EXIT_REFUSED);
    }
    output.line("{\"ok\":\"stream\"}\n");
    let _ = answers.get_ref().set_read_timeout(None);
    // The input may block on a pipe that never ends, so it is left behind when the app ends the stream.
    thread::spawn(move || {
        let mut input = input;
        let mut chunk = vec![0u8; 16 * 1024];
        while let Ok(read) = input.read(&mut chunk) {
            if read == 0 || writer.write_all(&chunk[..read]).is_err() {
                break;
            }
        }
        // The end of the request. The answer goes on.
        let _ = writer.shutdown(std::net::Shutdown::Write);
    });
    if !answers.buffer().is_empty() && !output.raw(answers.buffer()) {
        return 0;
    }
    let mut stream = answers.into_inner();
    let mut chunk = vec![0u8; 16 * 1024];
    while let Ok(read) = stream.read(&mut chunk) {
        if read == 0 || !output.raw(&chunk[..read]) {
            break;
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn only_peer_with_a_valid_id_or_pair_alone_is_accepted() {
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            parse_args(&args(&["--peer", id])).unwrap(),
            Role::Peer(DeviceId::parse(id).unwrap())
        );
        assert_eq!(parse_args(&args(&["--pair"])).unwrap(), Role::Pair);
        for bad in [
            args(&["--pair", id]),
            args(&["--pair", "--peer", id]),
            args(&["--peer", id, "--pair"]),
            args(&["--pair", "--pair"]),
            args(&["--Pair"]),
            args(&[]),
            args(&["--peer"]),
            args(&["--peer", "short"]),
            args(&["--peer", "0123456789ABCDEF0123456789ABCDEF"]),
            args(&["--peer", id, "extra"]),
            args(&["--shell", id]),
            args(&[id]),
        ] {
            assert_eq!(parse_args(&bad).err(), Some("argumentsInvalid"), "{bad:?}");
        }
    }

    #[test]
    fn the_remote_command_is_lw_alone_and_every_old_word_is_refused() {
        assert_eq!(check_command(Some("lw")), Ok(()));
        for other in [
            None,
            Some(""),
            Some("lw "),
            Some(" lw"),
            Some("LW"),
            Some("lw\n"),
            Some("lw; id"),
            Some("lw lw"),
            // The words of older builds name the service, so they are gone.
            Some("dispatch"),
            Some("pair"),
            Some("shell"),
            Some("stream mux:passthrough"),
            Some("stream mux:hub:passthrough"),
            Some("{\"op\":\"dispatch\"}"),
            Some("bash"),
        ] {
            assert_eq!(check_command(other), Err("commandNotAllowed"), "{other:?}");
        }
    }

    #[test]
    fn a_peer_opens_dispatch_a_link_or_a_shell_and_a_pairing_only_pair() {
        use std::io::Cursor;
        let peer = Role::Peer(DeviceId::parse("0123456789abcdef0123456789abcdef").unwrap());
        let open = |role: &Role, tty: bool, input: &str| read_opening(role, tty, &mut Cursor::new(input.as_bytes().to_vec()));
        let link = |name: &str| Opening::Stream(StreamName::parse(name).unwrap());
        assert_eq!(open(&peer, false, "{\"op\":\"dispatch\"}\n"), Ok(Opening::Dispatch));
        assert_eq!(open(&peer, false, "{\"op\":\"stream\",\"name\":\"mux:provider:p-0a1b2c3d4e5f\"}\n"), Ok(link("mux:provider:p-0a1b2c3d4e5f")));
        assert_eq!(open(&peer, false, "{\"op\":\"stream\",\"name\":\"mux:hub:passthrough\"}\n"), Ok(link("mux:hub:passthrough")));
        assert_eq!(open(&Role::Pair, false, "{\"op\":\"pair\"}\n"), Ok(Opening::Pair));
        assert_eq!(open(&peer, false, "{\"op\":\"shell\"}\n"), Ok(Opening::Shell));
        // sshd never makes a terminal for a line of ours, so a session with one is refused, whatever it says.
        for line in ["", "{\"op\":\"shell\"}\n", "{\"op\":\"dispatch\"}\n"] {
            assert_eq!(open(&peer, true, line), Err("commandNotAllowed"), "{line}");
        }
        assert_eq!(open(&Role::Pair, true, "{\"op\":\"pair\"}\n"), Err("commandNotAllowed"));
        // Each role refuses what the other opens. The pairing key never reaches a link or a shell.
        for line in ["{\"op\":\"dispatch\"}\n", "{\"op\":\"shell\"}\n", "{\"op\":\"stream\",\"name\":\"mux:passthrough\"}\n"] {
            assert_eq!(open(&Role::Pair, false, line), Err("commandNotAllowed"), "{line}");
        }
        assert_eq!(open(&peer, false, "{\"op\":\"pair\"}\n"), Err("commandNotAllowed"));
        let long = format!("{{\"op\":\"stream\",\"name\":\"mux:provider:{}\"}}\n", "a".repeat(400));
        for role in [&peer, &Role::Pair] {
            for bad in [
                "", "\n", "dispatch\n", "pair\n", "shell\n", "stream mux:passthrough\n", "{\"op\":\"Dispatch\"}\n",
                "{\"op\":\"dispatch\",\"x\":1}\n", "{\"op\":\"stream\",\"name\":\"mux:provider:../x\"}\n",
                "{\"op\":\"stream\",\"name\":\"mux:hub:screen\"}\n", "{\"op\":\"exec\",\"command\":\"id\"}\n", long.as_str(),
            ] {
                assert_eq!(open(role, false, bad), Err("commandNotAllowed"), "{role:?} {bad:?}");
            }
        }
        // The rest of the input stays for the session.
        let mut input = Cursor::new(b"{\"op\":\"dispatch\"}\n{\"request\":1}\n".to_vec());
        assert_eq!(read_opening(&peer, false, &mut input), Ok(Opening::Dispatch));
        assert_eq!(read_line(&mut input, 64).unwrap().unwrap(), b"{\"request\":1}");
    }

    #[test]
    fn the_hello_names_the_peer_or_the_pairing() {
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            hello(&Role::Peer(DeviceId::parse(id).unwrap())).to_string(),
            format!("{{\"hello\":{{\"peer\":\"{id}\"}}}}")
        );
        assert_eq!(
            hello(&Role::Pair).to_string(),
            "{\"hello\":{\"pair\":true}}"
        );
    }

    #[test]
    fn without_the_app_the_helper_answers_app_not_running() {
        let dir = super::super::testing::scratch("helper-none");
        let sink = crate::remote::testing::Sink::default();
        let peer = Role::Peer(DeviceId::parse("0123456789abcdef0123456789abcdef").unwrap());
        let code = session(
            &dir.join("remote/app.sock"),
            &peer,
            std::io::empty(),
            Output::new(sink.clone()),
        );
        assert_eq!(code, EXIT_APP_NOT_RUNNING);
        assert_eq!(sink.text(), "{\"error\":\"appNotRunning\"}\n");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
