//! The start of the helper under sshd, and its shell: a terminal of its own with the login shell of this user, which ends
//! with the grant. Only a device that others control has them.

use super::{
    super::{
        app_socket::{self, connect},
        identity::DeviceId,
        procs,
        terminal::{self, Frame},
        wire::{error_line, read_line, Opening, Output, MAX_RESPONSE_LINE},
    },
    check_command, parse_args, read_opening, stream_session, Role, ANSWER, EXIT_REFUSED,
};
use crate::platform::{Duplex, ProcessId, Processes};
use std::{
    ffi::OsString,
    fs,
    io::{BufReader, IsTerminal, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// Runs the helper when the process was started as `remote ...`. Returns its exit code, or
/// nothing when this is an ordinary start. Call it first in `main`.
pub fn run_if_requested() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().collect();
    if args.get(1).is_none_or(|word| word != "remote") {
        return None;
    }
    let output = Output::new(std::io::stdout());
    let command = std::env::var("SSH_ORIGINAL_COMMAND").ok();
    let socket = app_socket::own_socket();
    let tty = std::io::stdin().is_terminal();
    // The first line is read through this buffer, which then carries the rest of the input on.
    let mut input = BufReader::new(std::io::stdin());
    let opened = parse_args(&args[2..]).and_then(|role| {
        check_command(command.as_deref())?;
        let opening = read_opening(&role, tty, &mut input)?;
        Ok((role, opening))
    });
    Some(match (opened, socket) {
        (Err(code), _) => {
            output.line(&error_line(code));
            EXIT_REFUSED
        }
        (Ok((Role::Peer(peer), Opening::Stream(name))), Some(socket)) => {
            stream_session(&socket, &peer, &name, input, &output)
        }
        (Ok((Role::Peer(peer), Opening::Shell)), Some(socket)) => {
            let system = crate::platform::system();
            shell_session(&socket, &peer, input, login_shell(), &output, &*system.processes)
        }
        (Ok((Role::Pair, Opening::PairHeld)), Some(socket)) => super::session(&socket, &Role::PairHeld, input, output),
        (Ok((role, _)), Some(socket)) => super::session(&socket, &role, input, output),
        (Ok(_), None) => {
            output.line(&error_line("remoteUnavailable"));
            EXIT_REFUSED
        }
    })
}

/// The first line of a shell session. The app answers `ok` only while the shell is granted to this peer.
fn shell_hello(peer: &DeviceId) -> serde_json::Value {
    serde_json::json!({ "hello": { "peer": peer.as_str(), "shell": true } })
}

/// How long the shell group has to end after the first signal, before it is killed.
const KILL_AFTER: Duration = Duration::from_secs(3);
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
        Err(code) => return fail(code),
    };
    let (Ok(mut writer), Ok(reader)) = (stream.try_clone(), stream.try_clone()) else {
        return fail("remoteUnavailable");
    };
    if writer.write_all(format!("{}\n", shell_hello(peer)).as_bytes()).is_err() {
        return fail("remoteUnavailable");
    }
    // The app answers at once, and only with `ok` while the grant lasts.
    let _ = reader.set_read_timeout(Some(ANSWER));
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
