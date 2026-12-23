//! A terminal of our own with a program inside it, for the shell that another device opens here.

use super::{process, signals::reset_signals};
use crate::platform::ProcessId;
use std::{
    fs::File,
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::process::{CommandExt, ExitStatusExt},
    },
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

/// The controlling side of a terminal. What the program prints is read from it, and the keys are written to it.
pub struct Pty(OwnedFd);

impl Pty {
    /// Starts `command` in a new terminal: its input, output, and error, and the controlling terminal of a new session that
    /// the program leads, so its jobs get the signals of the keys. The session starts with the default of every signal, as
    /// a login does, whatever this process inherited: a shell that starts with Ctrl-C ignored could never give it to its
    /// jobs. Only the program holds its side, so the terminal ends when the program and its jobs do.
    pub fn spawn(mut command: Command, rows: u16, cols: u16) -> io::Result<(Self, Child)> {
        let (mut controller, mut side) = (-1, -1);
        let mut size = window(rows, cols);
        // SAFETY: `openpty` writes two descriptors and reads the size, all of which outlive the call.
        if unsafe { libc::openpty(&mut controller, &mut side, std::ptr::null_mut(), std::ptr::null_mut(), &raw mut size) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `openpty` returned two new descriptors that nothing else owns.
        let (controller, side) = unsafe { (OwnedFd::from_raw_fd(controller), OwnedFd::from_raw_fd(side)) };
        for fd in [&controller, &side] {
            // SAFETY: `fcntl` sets a flag on a descriptor that this process owns.
            unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        }
        let stdio = || side.try_clone().map(Stdio::from);
        command.stdin(stdio()?).stdout(stdio()?).stderr(stdio()?);
        // SAFETY: the closure calls only `signal`, `sigprocmask`, `setsid` and `ioctl`, which are safe after fork.
        unsafe {
            command.pre_exec(|| {
                reset_signals();
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Ok((Self(controller), command.spawn()?))
    }

    /// One more handle of the terminal, to read what it prints or to write keys. Reading answers an error once the side of
    /// the program is closed.
    pub fn file(&self) -> io::Result<File> {
        self.0.try_clone().map(File::from)
    }
}

fn window(rows: u16, cols: u16) -> libc::winsize {
    libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 }
}

/// Sets the size of the terminal behind a handle, which signals the job in the foreground.
pub fn resize(terminal: &File, rows: u16, cols: u16) {
    let size = window(rows, cols);
    // SAFETY: `TIOCSWINSZ` reads one `winsize`, which outlives the call.
    unsafe { libc::ioctl(terminal.as_raw_fd(), libc::TIOCSWINSZ, &size) };
}

/// Whether a child ended. It is not reaped, so its jobs can still be found as its children.
pub fn ended(child: &Child) -> bool {
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut status: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: `waitid` with `WNOWAIT` only reads the state of our own child into `status`.
    let answered = unsafe { libc::waitid(libc::P_PID, child.id(), &mut status, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) } == 0;
    // SAFETY: a `status` of `waitid` holds the id of the child, or zero while it runs.
    answered && u32::try_from(unsafe { status.si_pid() }) == Ok(child.id())
}

/// Ends every process of the child's group, and each other process in `others`: hang up, then kill what is left after
/// `kill_after`. The child is reaped. Returns its exit code.
pub fn end_group(child: &mut Child, kill_after: Duration, others: &[ProcessId]) -> i32 {
    let Some(group) = process::pid_t(ProcessId(child.id())) else { return 1 };
    let signal_all = |signal: libc::c_int| {
        // SAFETY: `killpg` and `kill` take a process or group id and a signal number.
        unsafe { libc::killpg(group, signal) };
        for pid in others.iter().filter_map(|&pid| process::pid_t(pid)) {
            // SAFETY: as above.
            unsafe { libc::kill(pid, signal) };
        }
    };
    // SAFETY: signal 0 only checks that the group exists.
    let group_alive = || unsafe { libc::kill(-group, 0) == 0 };
    signal_all(libc::SIGHUP);
    let deadline = Instant::now() + kill_after;
    let mut code = None;
    loop {
        if code.is_none() {
            if let Ok(Some(status)) = child.try_wait() {
                code = Some(exit_code(status));
            }
        }
        if code.is_some() && !group_alive() && !others.iter().any(|&pid| process::exists(pid)) {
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

/// The code of a program that ended, as a shell reports it: its own code, or 128 and the signal.
fn exit_code(status: ExitStatus) -> i32 {
    status.code().or_else(|| status.signal().map(|signal| 128 + signal)).unwrap_or(1).clamp(0, 255)
}
