//! The start of the helper under sshd, and its shell: a terminal of its own with the login shell of this user, which ends
//! with the grant. Only a device that others control has them.

use super::{
    super::{
        app_socket::{self, connect},
        identity::DeviceId,
        procs,
        terminal::{self, Frame},
        wire::{error_line, read_line, Opening, MAX_RESPONSE_LINE},
    },
    check_command, parse_args, read_opening, stream_session, Output, Role, ANSWER, EXIT_REFUSED,
};
use crate::platform::{pty::{self, Pty}, Duplex, ProcessId, Processes};
use std::{
    ffi::OsString,
    fs::File,
    io::{BufReader, IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command},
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
            shell_session(&socket, &peer, input, Some(system.user_session.login_shell()), &output, &*system.processes)
        }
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

/// The user's login shell, interactive. Nothing from the request reaches it. `shell_session_with`
/// puts it in its terminal.
fn shell_command(shell: &Path) -> Command {
    let mut command = crate::spawn::command(shell);
    command.args(["-l", "-i"]).env_remove("SSH_ORIGINAL_COMMAND");
    command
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
    let mut tracked = procs::Tracked::default();
    let mut scanned = Instant::now();
    tracked.scan(&processes.list_own(), ProcessId(child.id()));
    loop {
        if scanned.elapsed() >= SCAN_EVERY {
            tracked.scan(&processes.list_own(), ProcessId(child.id()));
            scanned = Instant::now();
        }
        // Look before the shell is reaped, while its jobs are still its children.
        if pty::ended(child) {
            break;
        }
        match closed.recv_timeout(Duration::from_millis(50)) {
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let me = ProcessId(std::process::id());
    let targets = tracked.targets(&processes.list_own(), ProcessId(child.id()), me, session);
    pty::end_group(child, kill_after, &targets)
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
    let mut command = build(&shell);
    command.env("TERM", TERM);
    let Ok((terminal, mut child)) = Pty::spawn(command, FIRST_SIZE.0, FIRST_SIZE.1) else { return fail("shellUnavailable") };
    let (Ok(keys), Ok(mut screen)) = (terminal.file(), terminal.file()) else {
        let _ = pty::end_group(&mut child, kill_after, &[]);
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
    drop(terminal);
    // The app records the end when this connection closes.
    let _ = writer.shutdown(std::net::Shutdown::Both);
    code
}

/// Copies the paced input of the other device into the terminal. Keys go in as they are, a resize
/// sets the size of the terminal, which signals the foreground job, and a fake key gets a small
/// answer and nothing else. Returns at the end of the input or at the first frame that breaks a rule.
fn relay_input(input: impl Read, mut terminal: File, output: &Output) {
    let mut input = BufReader::new(input);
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
            Ok(Some(Frame::Resize { rows, cols })) => pty::resize(&terminal, rows, cols),
            // Only paced input comes this way.
            Ok(Some(_)) | Ok(None) | Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::BufRead, os::unix::process::CommandExt, process::Stdio};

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
            if !crate::platform::process_exists(pid) {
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
        let shell = crate::platform::user_session().login_shell();
        assert!(shell.is_absolute() && shell.is_file());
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
