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

use crate::platform::LocalStream;
use super::{
    identity::DeviceId,
    our_uid, peer_is_this_user, procs,
    stream::StreamName,
    terminal::{self, Frame},
    wire::{error_line, read_line, LineError, Opening, MAX_DISPATCH_LINE, MAX_OPENING_LINE, MAX_RESPONSE_LINE, REMOTE_WORD},
};
use crate::platform::{Duplex, ProcessId, Processes};
use std::{
    ffi::OsString,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{FileTypeExt, MetadataExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

/// The bundle identifier in `tauri.conf.json`. A test keeps them equal.
pub const IDENTIFIER: &str = "com.rendis.lazyworker";

pub const EXIT_APP_NOT_RUNNING: i32 = 1;
pub const EXIT_REFUSED: i32 = 2;
pub const EXIT_TOO_LONG: i32 = 3;

/// Where the app socket is, from the home directory. The app config directory is its usual
/// place on macOS, and a path that is too long moves it to `/tmp/lw-<uid>`. See `super::socket_path`.
pub fn socket_path(home: &Path) -> PathBuf {
    super::socket_path(
        &home
            .join("Library/Application Support")
            .join(bundle_identifier())
            .join("remote"),
        our_uid(),
    )
}

/// The identifier of the bundle this program runs from, so a build with its own identifier (a test
/// build beside the installed app) finds its own app socket. sshd starts the helper outside Tauri, so it
/// reads the bundle's `Info.plist`. Anything that is not one of our identifiers falls back to `IDENTIFIER`.
pub fn bundle_identifier() -> String {
    #[cfg(target_os = "macos")]
    {
        let found = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.canonicalize().ok())
            .and_then(|exe| Some(exe.parent()?.parent()?.join("Info.plist")))
            .and_then(|plist| plist::Value::from_file(plist).ok())
            .and_then(|value| value.as_dictionary()?.get("CFBundleIdentifier")?.as_string().map(str::to_owned));
        if let Some(identifier) = found.filter(|identifier| is_ours(identifier)) {
            return identifier;
        }
    }
    IDENTIFIER.to_owned()
}

/// Our identifier, or ours with one lowercase suffix such as `.dev`. Nothing else can name a folder.
fn is_ours(identifier: &str) -> bool {
    identifier == IDENTIFIER
        || identifier.strip_prefix(IDENTIFIER).and_then(|rest| rest.strip_prefix('.')).is_some_and(|suffix| {
            !suffix.is_empty() && suffix.len() <= 16 && suffix.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// Runs the helper when the process was started as `remote ...`. Returns its exit code, or
/// nothing when this is an ordinary start. Call it first in `main`.
pub fn run_if_requested() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().collect();
    if args.get(1).is_none_or(|word| word != "remote") {
        return None;
    }
    let output = Output::new(std::io::stdout());
    let command = std::env::var("SSH_ORIGINAL_COMMAND").ok();
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|home| home.is_absolute());
    // SAFETY: `isatty` only reads the state of descriptor 0.
    let tty = unsafe { libc::isatty(0) } == 1;
    // The first line is read through this buffer, which then carries the rest of the input on.
    let mut input = BufReader::new(std::io::stdin());
    let opened = parse_args(&args[2..]).and_then(|role| {
        check_command(command.as_deref())?;
        let opening = read_opening(&role, tty, &mut input)?;
        Ok((role, opening))
    });
    Some(match (opened, home) {
        (Err(code), _) => {
            output.line(&error_line(code));
            EXIT_REFUSED
        }
        (Ok((Role::Peer(peer), Opening::Stream(name))), Some(home)) => {
            stream_session(&socket_path(&home), &peer, &name, input, &output)
        }
        (Ok((Role::Peer(peer), Opening::Shell)), Some(home)) => {
            let system = crate::platform::system();
            shell_session(&socket_path(&home), &peer, input, login_shell(), &output, &*system.processes)
        }
        (Ok((role, _)), Some(home)) => session(&socket_path(&home), &role, input, output),
        (Ok(_), None) => {
            output.line(&error_line("remoteUnavailable"));
            EXIT_REFUSED
        }
    })
}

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

/// Checks that the socket is ours before anything is sent to it: its directory is private and
/// ours, and the socket itself is ours and not a link.
fn check_socket(socket: &Path) -> Result<(), &'static str> {
    let missing = |error: std::io::Error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "appNotRunning"
        } else {
            "remoteUnavailable"
        }
    };
    let directory = socket.parent().ok_or("remoteUnavailable")?;
    let meta = fs::symlink_metadata(directory).map_err(missing)?;
    if !meta.is_dir() || meta.uid() != our_uid() || meta.mode() & 0o077 != 0 {
        return Err("remoteUnavailable");
    }
    let meta = fs::symlink_metadata(socket).map_err(missing)?;
    if !meta.file_type().is_socket() || meta.uid() != our_uid() {
        return Err("remoteUnavailable");
    }
    Ok(())
}

/// The first line for the app: who is on the other end.
fn hello(role: &Role) -> serde_json::Value {
    match role {
        Role::Peer(peer) => serde_json::json!({ "hello": { "peer": peer.as_str() } }),
        Role::Pair => serde_json::json!({ "hello": { "pair": true } }),
    }
}

/// The first line of a shell session. The app answers `ok` only while the shell is granted to this peer.
fn shell_hello(peer: &DeviceId) -> serde_json::Value {
    serde_json::json!({ "hello": { "peer": peer.as_str(), "shell": true } })
}

/// Opens the app socket after the checks that it is ours. The code and the exit code on failure.
pub(super) fn connect(socket: &Path) -> Result<LocalStream, (&'static str, i32)> {
    check_socket(socket).map_err(|code| (code, EXIT_APP_NOT_RUNNING))?;
    let stream = match LocalStream::connect(socket) {
        Ok(stream) => stream,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Err(("appNotRunning", EXIT_APP_NOT_RUNNING))
        }
        Err(_) => return Err(("remoteUnavailable", EXIT_APP_NOT_RUNNING)),
    };
    if !peer_is_this_user(&stream) {
        return Err(("remoteUnavailable", EXIT_APP_NOT_RUNNING));
    }
    Ok(stream)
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
        Err((code, exit)) => return fail(code, exit),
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
        Err((code, exit)) => return fail(code, exit),
    };
    let (Ok(mut writer), Ok(reader)) = (stream.try_clone(), stream.try_clone()) else {
        return fail("remoteUnavailable", EXIT_APP_NOT_RUNNING);
    };
    if writer.write_all(format!("{}\n", stream_hello(peer, name)).as_bytes()).is_err() {
        return fail("remoteUnavailable", EXIT_APP_NOT_RUNNING);
    }
    let _ = reader.set_read_timeout(Some(SHELL_ANSWER));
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

/// How long the shell group has to end after the first signal, before it is killed.
const KILL_AFTER: Duration = Duration::from_secs(3);
/// How long the app has to answer the shell hello.
const SHELL_ANSWER: Duration = Duration::from_secs(10);
/// The size of a new terminal, until the first resize frame.
const FIRST_SIZE: (u16, u16) = (24, 80);
/// The terminal type of the shell. It is fixed, so no text of the other device reaches the shell:
/// Terminal and iTerm both describe themselves this way.
const TERM: &str = "xterm-256color";
/// How long the last output of an ended shell may take to arrive before the exit code goes.
const DRAIN: Duration = Duration::from_secs(1);

/// The login shell of this user from the user database. It must be an absolute path to a file.
fn login_shell() -> Option<PathBuf> {
    // SAFETY: the entry and the buffer outlive the call, and the length is the buffer's own.
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    let mut buffer = vec![0 as libc::c_char; 8192];
    // SAFETY: as above. `geteuid` takes no arguments.
    let status = unsafe {
        libc::getpwuid_r(libc::geteuid(), &mut entry, buffer.as_mut_ptr(), buffer.len(), &mut found)
    };
    if status != 0 || found.is_null() || entry.pw_shell.is_null() {
        return None;
    }
    // SAFETY: a found entry has a shell text that ends with a zero inside the buffer.
    let text = unsafe { std::ffi::CStr::from_ptr(entry.pw_shell) }.to_str().ok()?;
    let path = PathBuf::from(text);
    (path.is_absolute() && path.is_file()).then_some(path)
}

/// The user's login shell, interactive. Nothing from the request reaches it. `shell_session_with`
/// puts it in its terminal.
fn shell_command(shell: &Path) -> Command {
    let mut command = crate::spawn::command(shell);
    command.args(["-l", "-i"]).env_remove("SSH_ORIGINAL_COMMAND");
    command
}

/// A new terminal: its controlling side, which the helper keeps, and the side of the shell.
fn open_terminal() -> Result<(OwnedFd, OwnedFd), &'static str> {
    let (mut controller, mut shell) = (-1, -1);
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    (size.ws_row, size.ws_col) = FIRST_SIZE;
    // SAFETY: `openpty` writes two descriptors and reads the size, all of which outlive the call.
    let opened = unsafe { libc::openpty(&mut controller, &mut shell, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) };
    if opened != 0 {
        return Err("shellUnavailable");
    }
    // SAFETY: `openpty` returned two new descriptors that nothing else owns.
    let (controller, shell) = unsafe { (OwnedFd::from_raw_fd(controller), OwnedFd::from_raw_fd(shell)) };
    for fd in [&controller, &shell] {
        // SAFETY: `fcntl` sets a flag on a descriptor that this process owns.
        unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    Ok((controller, shell))
}

/// Puts `command` in the terminal `side`: its input, output, and error, and the controlling
/// terminal of a new session that the shell leads, so its jobs get the signals of the keys. The
/// session starts with the default of every signal, as a login does, whatever the helper inherited:
/// a shell that starts with Ctrl-C ignored could never give it to its jobs.
fn in_terminal(command: &mut Command, side: &OwnedFd) -> Result<(), &'static str> {
    let stdio = || side.try_clone().map(Stdio::from).map_err(|_| "shellUnavailable");
    command.stdin(stdio()?).stdout(stdio()?).stderr(stdio()?).env("TERM", TERM);
    // SAFETY: the closure calls only `signal`, `sigprocmask`, `setsid` and `ioctl`, which are safe after fork.
    unsafe {
        command.pre_exec(|| {
            crate::platform::reset_signals();
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY.into(), 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(())
}

/// True while any process is in the group.
fn group_alive(group: i32) -> bool {
    // SAFETY: signal 0 only checks that the group exists.
    unsafe { libc::kill(-group, 0) == 0 }
}

/// Ends every process of the shell's group, and each other process in `targets`: hang up, then
/// kill what is left after `kill_after`. The child is reaped. Returns its exit code.
fn end_group(child: &mut Child, kill_after: Duration, targets: &[i32]) -> i32 {
    let Ok(group) = i32::try_from(child.id()) else { return 1 };
    let signal_all = |signal: libc::c_int| {
        // SAFETY: `killpg` and `kill` take a process or group id and a signal number.
        unsafe { libc::killpg(group, signal) };
        for &pid in targets {
            // SAFETY: as above.
            unsafe { libc::kill(pid, signal) };
        }
    };
    // SAFETY: signal 0 only checks that the process exists.
    let others_alive = || targets.iter().any(|&pid| unsafe { libc::kill(pid, 0) } == 0);
    signal_all(libc::SIGHUP);
    let deadline = Instant::now() + kill_after;
    let mut code = None;
    loop {
        if code.is_none() {
            if let Ok(Some(status)) = child.try_wait() {
                code = Some(exit_code(status));
            }
        }
        if code.is_some() && !group_alive(group) && !others_alive() {
            break;
        }
        if Instant::now() >= deadline {
            signal_all(libc::SIGKILL);
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    code.unwrap_or_else(|| child.wait().map_or(1, exit_code))
}

/// The code of a shell that ended, as a shell reports it: its own code, or 128 and the signal.
fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.code().or_else(|| status.signal().map(|signal| 128 + signal)).unwrap_or(1).clamp(0, 255)
}

/// How often a running session looks for the jobs that the shell started.
const SCAN_EVERY: Duration = Duration::from_secs(1);

/// Waits for the shell to exit or for `closed` to fire or hang up, and then ends the whole group,
/// every job that the shell started, and, with `session`, every process of that session. Returns
/// the exit code of the shell.
fn supervise(
    child: &mut Child,
    closed: &mpsc::Receiver<()>,
    kill_after: Duration,
    processes: &dyn Processes,
    session: Option<ProcessId>,
) -> i32 {
    let shell = i32::try_from(child.id()).unwrap_or(0);
    let mut tracked = procs::Tracked::default();
    let mut scanned = Instant::now();
    tracked.scan(&processes.list_own(), ProcessId(child.id()));
    loop {
        if scanned.elapsed() >= SCAN_EVERY {
            tracked.scan(&processes.list_own(), ProcessId(child.id()));
            scanned = Instant::now();
        }
        // Look before the shell is reaped, while its jobs are still its children.
        let mut status: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: `waitid` with `WNOWAIT` only reads the state of our own child into `status`.
        let exited = unsafe {
            libc::waitid(libc::P_PID, shell as libc::id_t, &mut status, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT)
        } == 0 && unsafe { status.si_pid() } == shell;
        if exited {
            break;
        }
        match closed.recv_timeout(Duration::from_millis(50)) {
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let me = ProcessId(std::process::id());
    let targets: Vec<i32> = tracked
        .targets(&processes.list_own(), ProcessId(child.id()), me, session)
        .into_iter()
        .filter_map(|pid| i32::try_from(pid.0).ok())
        .collect();
    end_group(child, kill_after, &targets)
}

/// Runs one shell session: asks the app, starts the login shell in a terminal of its own, relays
/// the frames of `input` and of the terminal, and ends it with the grant.
fn shell_session(
    socket: &Path,
    peer: &DeviceId,
    input: impl Read + Send + 'static,
    shell: Option<PathBuf>,
    output: &Output,
    processes: &dyn Processes,
) -> i32 {
    shell_session_with(socket, peer, input, shell, output, processes, KILL_AFTER, shell_command)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn shell_session_with(
    socket: &Path,
    peer: &DeviceId,
    input: impl Read + Send + 'static,
    shell: Option<PathBuf>,
    output: &Output,
    processes: &dyn Processes,
    kill_after: Duration,
    build: impl FnOnce(&Path) -> Command,
) -> i32 {
    let fail = |code: &str| {
        output.line(&error_line(code));
        EXIT_REFUSED
    };
    let stream = match connect(socket) {
        Ok(stream) => stream,
        Err((code, _)) => return fail(code),
    };
    let (Ok(mut writer), Ok(reader)) = (stream.try_clone(), stream.try_clone()) else {
        return fail("remoteUnavailable");
    };
    if writer.write_all(format!("{}\n", shell_hello(peer)).as_bytes()).is_err() {
        return fail("remoteUnavailable");
    }
    // The app answers at once, and only with `ok` while the grant lasts.
    let _ = reader.set_read_timeout(Some(SHELL_ANSWER));
    // The app may end the session with a half close, so the reads go through `Duplex`.
    let mut answers = BufReader::new(Duplex::new(reader));
    let answer = match read_line(&mut answers, MAX_RESPONSE_LINE) {
        Ok(Some(line)) => serde_json::from_slice::<serde_json::Value>(&line).ok(),
        _ => None,
    };
    let Some(answer) = answer else { return fail("remoteUnavailable") };
    if answer.get("ok").is_none() {
        // Only a word of ours goes on, never other text.
        let code = answer
            .get("error")
            .and_then(|code| code.as_str())
            .filter(|code| code.len() <= 48 && code.bytes().all(|byte| byte.is_ascii_alphanumeric()))
            .unwrap_or("remoteUnavailable");
        return fail(code);
    }
    let Some(shell) = shell else { return fail("shellUnavailable") };
    let _ = answers.get_ref().set_read_timeout(None);
    let Ok((controller, side)) = open_terminal() else { return fail("shellUnavailable") };
    let mut command = build(&shell);
    if in_terminal(&mut command, &side).is_err() {
        return fail("shellUnavailable");
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => return fail("shellUnavailable"),
    };
    // Only the shell holds its side now, so the terminal ends when the shell and its jobs do.
    drop(command);
    drop(side);
    let (Ok(keys), Ok(screen)) = (controller.try_clone(), controller.try_clone()) else {
        let _ = end_group(&mut child, kill_after, &[]);
        return fail("shellUnavailable");
    };
    output.line("{\"ok\":\"shell\"}\n");
    let (ended, closed) = mpsc::channel();
    // The end of the app connection is the end of the grant, of the device, or of the app.
    {
        let ended = ended.clone();
        thread::spawn(move || {
            let mut sink = [0u8; 256];
            while matches!(answers.read(&mut sink), Ok(count) if count > 0) {}
            let _ = ended.send(());
        });
    }
    // The frames of the other device. A frame that breaks a rule, or the end of the input, ends the shell.
    {
        let output = output.clone();
        thread::spawn(move || {
            relay_input(input, keys, &output);
            let _ = ended.send(());
        });
    }
    // What the shell prints, as data frames, until every holder of its side is gone. Once the
    // other device is gone the terminal is still read, and what it says dropped: a terminal that
    // nobody reads fills, and the kernel then holds the exit of the shell for good.
    let (printed, drained) = mpsc::channel();
    {
        let output = output.clone();
        thread::spawn(move || {
            let mut screen = fs::File::from(screen);
            let mut chunk = vec![0u8; terminal::MAX_DATA];
            let mut sending = true;
            loop {
                match screen.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(count) => {
                        if sending {
                            sending = output.raw(&Frame::Data(chunk[..count].to_vec()).encode());
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    // The terminal answers EIO once the shell's side is closed.
                    Err(_) => break,
                }
            }
            let _ = printed.send(());
        });
    }
    let code = supervise(&mut child, &closed, kill_after, processes, processes.own_session());
    let _ = drained.recv_timeout(DRAIN);
    output.raw(&Frame::Exit(code).encode());
    drop(controller);
    // The app records the end when this connection closes.
    let _ = writer.shutdown(std::net::Shutdown::Both);
    code
}

/// Copies the paced input of the other device into the terminal. Keys go in as they are, a resize
/// sets the size of the terminal, which signals the foreground job, and a fake key gets a small
/// answer and nothing else. Returns at the end of the input or at the first frame that breaks a rule.
fn relay_input(input: impl Read, keys: OwnedFd, output: &Output) {
    let mut input = BufReader::new(input);
    let mut terminal = fs::File::from(keys);
    loop {
        match Frame::read(&mut input) {
            Ok(Some(Frame::Keys(bytes))) if bytes.is_empty() => {
                if !output.raw(&Frame::Chaff.encode()) {
                    return;
                }
            }
            Ok(Some(Frame::Keys(bytes))) => {
                if terminal.write_all(&bytes).is_err() {
                    return;
                }
            }
            Ok(Some(Frame::Resize { rows, cols })) => {
                // SAFETY: the struct is plain data, so all zeros is a valid value.
                let mut size: libc::winsize = unsafe { std::mem::zeroed() };
                (size.ws_row, size.ws_col) = (rows, cols);
                // SAFETY: `TIOCSWINSZ` reads one `winsize`, which outlives the call.
                unsafe { libc::ioctl(terminal.as_raw_fd(), libc::TIOCSWINSZ, &size) };
            }
            // Only paced input comes this way.
            Ok(Some(_)) | Ok(None) | Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn only_our_identifiers_name_the_app_folder() {
        assert!(is_ours("com.rendis.lazyworker"));
        assert!(is_ours("com.rendis.lazyworker.dev"));
        for bad in ["com.rendis.lazyworker.", "com.rendis.lazyworker.Dev", "com.rendis.lazyworker.dev/..", "com.other.app",
            "com.rendis.lazyworkerx", "com.rendis.lazyworker.a.b"] {
            assert!(!is_ours(bad), "{bad}");
        }
        // A test binary has no bundle, so it uses the configured identifier.
        assert_eq!(bundle_identifier(), IDENTIFIER);
    }

    #[test]
    fn the_identifier_matches_the_bundle_configuration() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], IDENTIFIER);
    }

    #[test]
    fn the_socket_lives_in_the_app_config_directory() {
        assert_eq!(
            socket_path(Path::new("/Users/me")),
            Path::new(
                "/Users/me/Library/Application Support/com.rendis.lazyworker/remote/app.sock"
            )
        );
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
        fs::remove_dir_all(dir).unwrap();
    }

    use std::{io::BufRead, process::Stdio};

    /// A shell stand-in in its own group, with no terminal. It prints the id of a background `sleep`.
    fn group(script: &str) -> Command {
        let mut command = crate::spawn::command("/bin/sh");
        command
            .args(["-c", script])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .process_group(0);
        command
    }

    fn first_line(child: &mut Child) -> i32 {
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        line.trim().parse().unwrap()
    }

    fn gone(pid: i32) -> bool {
        for _ in 0..100 {
            // SAFETY: signal 0 only checks that the process exists.
            if unsafe { libc::kill(pid, 0) } != 0 {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn closing_the_session_hangs_up_the_whole_process_group() {
        let mut child = group("sleep 60 & echo $!; wait").spawn().unwrap();
        let sleeper = first_line(&mut child);
        let (end, closed) = mpsc::channel();
        end.send(()).unwrap();
        supervise(&mut child, &closed, Duration::from_secs(3), &*crate::platform::system().processes, None);
        assert!(gone(sleeper), "a process of the group is still running");
    }

    #[test]
    fn a_group_that_ignores_the_hangup_is_killed_after_the_wait() {
        let mut child = group("trap '' HUP; sleep 60 & echo $!; wait").spawn().unwrap();
        let sleeper = first_line(&mut child);
        let (end, closed) = mpsc::channel();
        // A connection that drops ends the session as well as a message does.
        drop(end);
        let started = Instant::now();
        supervise(&mut child, &closed, Duration::from_millis(400), &*crate::platform::system().processes, None);
        assert!(started.elapsed() >= Duration::from_millis(400), "killed before the wait ended");
        assert!(gone(sleeper));
    }

    #[test]
    fn a_shell_that_exits_takes_what_it_left_behind() {
        let mut child = group("sleep 60 & echo $!").spawn().unwrap();
        let sleeper = first_line(&mut child);
        let (_end, closed) = mpsc::channel();
        let system = crate::platform::system();
        assert_eq!(supervise(&mut child, &closed, Duration::from_secs(3), &*system.processes, None), 0);
        assert!(gone(sleeper));
        let mut failing = group("exit 7").spawn().unwrap();
        let (_end, closed) = mpsc::channel();
        assert_eq!(supervise(&mut failing, &closed, Duration::from_secs(3), &*system.processes, None), 7);
    }

    #[test]
    fn without_the_app_a_shell_answers_its_code_and_starts_nothing() {
        let sink = crate::remote::testing::Sink::default();
        let peer = DeviceId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let code = shell_session_with(
            Path::new("/nonexistent/app.sock"),
            &peer,
            std::io::empty(),
            Some(PathBuf::from("/bin/sh")),
            &Output::new(sink.clone()),
            &crate::platform::fake::Processes::default(),
            KILL_AFTER,
            |_| panic!("no shell may start"),
        );
        assert_eq!(code, EXIT_REFUSED);
        assert_eq!(sink.text(), "{\"error\":\"appNotRunning\"}\n");
    }

    #[test]
    fn the_login_shell_is_an_absolute_file_and_the_command_carries_no_request_text() {
        if let Some(path) = login_shell() {
            assert!(path.is_absolute() && path.is_file());
        }
        let command = shell_command(Path::new("/bin/zsh"));
        assert_eq!(command.get_program(), "/bin/zsh");
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["-l", "-i"]);
        let removed = command
            .get_envs()
            .any(|(name, value)| name == "SSH_ORIGINAL_COMMAND" && value.is_none());
        assert!(removed);
        assert_eq!(shell_hello(&DeviceId::parse("0123456789abcdef0123456789abcdef").unwrap()).to_string(),
            "{\"hello\":{\"peer\":\"0123456789abcdef0123456789abcdef\",\"shell\":true}}");
    }

    #[test]
    fn a_job_that_leaves_the_group_or_the_session_ends_with_the_shell() {
        // A shell with job control puts a background job in a group of its own, and `setsid` makes
        // a session of its own. Both stay children of the shell.
        for script in [
            "perl -e 'setpgrp(0, 0); sleep 60' & echo $!; wait",
            "perl -e 'use POSIX; POSIX::setsid(); sleep 60' & echo $!; wait",
            "nohup perl -e 'setpgrp(0, 0); $SIG{HUP} = \"IGNORE\"; sleep 60' >/dev/null 2>&1 & echo $!; wait",
        ] {
            let mut child = group(script).spawn().unwrap();
            let sleeper = first_line(&mut child);
            thread::sleep(Duration::from_millis(200));
            let (end, closed) = mpsc::channel();
            end.send(()).unwrap();
            supervise(&mut child, &closed, Duration::from_millis(400), &*crate::platform::system().processes, None);
            let survived = !gone(sleeper);
            if survived {
                // SAFETY: the test started this process.
                unsafe { libc::kill(sleeper, libc::SIGKILL) };
            }
            assert!(!survived, "{script}");
        }
    }
}
