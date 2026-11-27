//! Signs in to Claude with `claude setup-token` and takes the token it prints straight into memory.
//!
//! The program is a terminal app: it needs a terminal, opens the browser, and prints a long-lived
//! token (`sk-ant-oat01-…`) when the person approves. It runs here in a pseudo-terminal of 1000
//! columns, so the token stays on one line. The output is read only to find the token: it is never
//! shown, logged, or kept, and every buffer that held it is wiped.

use super::keys::Secret;
use std::time::Duration;

/// How long the person has to approve in the browser.
pub const TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// The variables that the program gets from this process. `PATH` and `TERM` are set apart.
const KEPT: [&str; 6] = ["HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG"];
const PREFIX: &[u8] = b"sk-ant-oat01-";
/// Shorter than any real token, longer than a sample of the prefix in a help text.
const MIN_BODY: usize = 20;
/// The most output read. The token comes in the first few kilobytes.
const MAX_OUTPUT: usize = 256 * 1024;

#[cfg(unix)]
pub use unix::capture;

#[cfg(not(unix))]
pub fn capture(_program: &std::path::Path, _args: &[&str], _path: &std::ffi::OsStr, _timeout: Duration) -> Result<Secret, &'static str> {
    Err("claudeSignInUnsupported")
}

/// Marks a sign-in in progress, so only one runs at a time.
pub struct Busy(());

impl Busy {
    pub fn take() -> Result<Self, &'static str> {
        use std::sync::atomic::Ordering;
        BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| {
                CANCEL.store(false, Ordering::Release);
                Self(())
            })
            .map_err(|_| "claudeSignInBusy")
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.store(false, std::sync::atomic::Ordering::Release);
    }
}

static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Set by `cancel`, read by the sign-in that runs. A new sign-in clears it.
static CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Ends the sign-in that runs, if any: it stops waiting, ends the program, and answers
/// `claudeSignInCancelled`. Closing the browser tab does not end `claude setup-token`.
pub fn cancel() {
    if BUSY.load(std::sync::atomic::Ordering::Acquire) {
        CANCEL.store(true, std::sync::atomic::Ordering::Release);
    }
}

fn cancelled() -> bool {
    CANCEL.load(std::sync::atomic::Ordering::Acquire)
}

/// Drops the escape sequences of a terminal: CSI (`ESC [ … final`), OSC (`ESC ] … BEL` or `ESC \`),
/// and the others (`ESC`, intermediate bytes, a final byte).
fn strip_ansi(input: &[u8], output: &mut Vec<u8>) {
    output.clear();
    let mut index = 0;
    while index < input.len() {
        if input[index] != 0x1b {
            output.push(input[index]);
            index += 1;
            continue;
        }
        match input.get(index + 1) {
            Some(b'[') => {
                index += 2;
                while index < input.len() && !(0x40..=0x7e).contains(&input[index]) {
                    index += 1;
                }
                index += 1;
            }
            Some(b']') => {
                index += 2;
                while index < input.len() {
                    if input[index] == 0x07 {
                        index += 1;
                        break;
                    }
                    if input[index] == 0x1b && input.get(index + 1) == Some(&b'\\') {
                        index += 2;
                        break;
                    }
                    index += 1;
                }
            }
            // `ESC`, intermediate bytes, then a final one, such as `ESC ( B`.
            _ => {
                index += 1;
                while index < input.len() && (0x20..=0x2f).contains(&input[index]) {
                    index += 1;
                }
                index += 1;
            }
        }
    }
}

fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

/// The first whole token in the text. One at the very end counts only when `ended`, because more of
/// it may still come.
fn find_token(text: &[u8], ended: bool) -> Option<&[u8]> {
    let mut from = 0;
    while let Some(offset) = text[from..].windows(PREFIX.len()).position(|window| window == PREFIX) {
        let start = from + offset;
        let starts_clean = start == 0 || !is_token_byte(text[start - 1]);
        let length = text[start..].iter().take_while(|&&byte| is_token_byte(byte)).count();
        let end = start + length;
        if starts_clean && length >= PREFIX.len() + MIN_BODY && (end < text.len() || ended) {
            return Some(&text[start..end]);
        }
        from = start + 1;
    }
    None
}

#[cfg(unix)]
mod unix {
    use super::{cancelled, find_token, strip_ansi, Secret, KEPT, MAX_OUTPUT};
    use std::{
        env,
        ffi::OsStr,
        fs::File,
        io::Read,
        os::fd::{AsRawFd, FromRawFd, OwnedFd},
        os::unix::process::CommandExt,
        path::Path,
        process::{Child, Command, Stdio},
        thread,
        time::{Duration, Instant},
    };
    use zeroize::Zeroizing;

    /// Runs `program` in a pseudo-terminal of its own until it prints a token, ends without one
    /// (`claudeSignInFailed`), or `timeout` passes (`claudeSignInTimedOut`). The program and its
    /// group end in every case.
    pub fn capture(program: &Path, args: &[&str], path: &OsStr, timeout: Duration) -> Result<Secret, &'static str> {
        let (master, slave) = open_pty()?;
        let stdio = || slave.try_clone().map(Stdio::from).map_err(|_| "claudeSignInFailed");
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .envs(KEPT.iter().filter_map(|name| env::var_os(name).map(|value| (name, value))))
            .env("PATH", path)
            .env("TERM", "xterm-256color")
            .stdin(stdio()?)
            .stdout(stdio()?)
            .stderr(stdio()?);
        // SAFETY: the closure calls only `setsid` and `ioctl`, which are safe after fork.
        unsafe {
            command.pre_exec(|| {
                // A session of its own, with the pseudo-terminal on stdin as its controlling terminal.
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let spawned = command.spawn();
        // The master reads an end only once no copy of the slave is open here.
        drop(command);
        drop(slave);
        let mut child = spawned.map_err(|_| "claudeSignInFailed")?;
        let result = read_token(&master, &mut child, Instant::now() + timeout);
        end_group(&mut child, master);
        result
    }

    fn open_pty() -> Result<(File, File), &'static str> {
        let (mut master, mut slave) = (-1, -1);
        let mut size = libc::winsize { ws_row: 50, ws_col: 1000, ws_xpixel: 0, ws_ypixel: 0 };
        // SAFETY: the pointers are to live locals, and the name and settings may be null.
        let status = unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) };
        if status != 0 {
            return Err("claudeSignInFailed");
        }
        // SAFETY: `openpty` returned two new descriptors that nothing else owns.
        let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        for fd in [&master, &slave] {
            // SAFETY: `fcntl` on a descriptor this function owns.
            unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        }
        Ok((File::from(master), File::from(slave)))
    }

    fn read_token(master: &File, child: &mut Child, deadline: Instant) -> Result<Secret, &'static str> {
        // Room for all of it up front, so no copy stays behind in a freed allocation.
        let mut output = Zeroizing::new(Vec::with_capacity(MAX_OUTPUT));
        let mut text = Zeroizing::new(Vec::new());
        let mut chunk = Zeroizing::new([0u8; 4096]);
        let mut exited_at = None;
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err("claudeSignInTimedOut");
            }
            if cancelled() {
                return Err("claudeSignInCancelled");
            }
            if exited_at.is_none() && matches!(child.try_wait(), Ok(Some(_))) {
                exited_at = Some(now);
            }
            // After the program ends, a process it left may still hold the terminal: read what is
            // there for a moment, then stop.
            if exited_at.is_some_and(|at| now.duration_since(at) > Duration::from_millis(500)) {
                return found(&mut text, &output, true);
            }
            let wait = deadline.saturating_duration_since(now).min(Duration::from_millis(200));
            let mut poll = libc::pollfd { fd: master.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one live `pollfd`.
            let ready = unsafe { libc::poll(&mut poll, 1, wait.as_millis() as libc::c_int) };
            if ready <= 0 {
                continue;
            }
            let room = MAX_OUTPUT.saturating_sub(output.len()).min(chunk.len());
            if room == 0 {
                return found(&mut text, &output, true);
            }
            match (&*master).read(&mut chunk[..room]) {
                // macOS answers EIO, and Linux 0, once the terminal has no other end.
                Ok(0) | Err(_) => return found(&mut text, &output, true),
                Ok(count) => output.extend_from_slice(&chunk[..count]),
            }
            if let Ok(token) = found(&mut text, &output, false) {
                return Ok(token);
            }
        }
    }

    fn found(text: &mut Vec<u8>, output: &[u8], ended: bool) -> Result<Secret, &'static str> {
        // `strip_ansi` only shrinks, so `text` never grows into a new allocation that keeps a copy.
        if text.capacity() < output.len() {
            text.reserve_exact(output.len() - text.len());
        }
        strip_ansi(output, text);
        find_token(text, ended)
            .map(|token| Secret::new(token.to_vec()))
            .ok_or("claudeSignInFailed")
    }

    /// Hangs up the program's session group, kills what is left after a moment, and reaps it. The
    /// terminal is read and dropped meanwhile: macOS holds a process that ends with output still in
    /// the terminal until that output is read.
    fn end_group(child: &mut Child, master: File) {
        let Ok(group) = i32::try_from(child.id()) else { return };
        // SAFETY: `killpg` takes a group id and a signal number. The child leads its own session.
        unsafe { libc::killpg(group, libc::SIGHUP) };
        // SAFETY: as above.
        unsafe { libc::killpg(group, libc::SIGTERM) };
        // SAFETY: `fcntl` on a descriptor this function owns.
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
        let mut chunk = Zeroizing::new([0u8; 4096]);
        let deadline = Instant::now() + Duration::from_secs(2);
        while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
            while matches!((&master).read(&mut chunk[..]), Ok(count) if count > 0) {}
            thread::sleep(Duration::from_millis(20));
        }
        drop(master);
        // SAFETY: as above.
        unsafe { libc::killpg(group, libc::SIGKILL) };
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{ffi::OsStr, fs, os::unix::fs::PermissionsExt, path::PathBuf, time::Instant};

    /// The sign-in state is global, so the tests that run a sign-in or take `Busy` run one at a time.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    const TOKEN: &str = "sk-ant-oat01-Abc_DEF-123ghiJKL456mnoPQR789stu_VWX-yz0";

    fn script(name: &str, body: &str) -> (PathBuf, PathBuf) {
        let directory = std::env::temp_dir().join(format!("lw-sign-in-{}-{name}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("fake-claude");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        (directory, path)
    }

    fn run(name: &str, body: &str, timeout: Duration) -> Result<Secret, &'static str> {
        let _serial = serial();
        let (directory, path) = script(name, body);
        let result = capture(&path, &["setup-token"], OsStr::new("/usr/bin:/bin"), timeout);
        fs::remove_dir_all(directory).unwrap();
        result
    }

    #[test]
    fn the_token_is_taken_whole_from_styled_output_and_the_program_ends() {
        let body = format!(
            "[ \"$1\" = setup-token ] || exit 3\n\
             [ -t 0 ] && [ -t 1 ] || exit 4\n\
             [ \"$(stty size)\" = \"50 1000\" ] || exit 5\n\
             printf '\\033]0;Claude\\007\\033[?25l\\033[1mYour token:\\033[22m sk-ant-oat01-short\\r\\n'\n\
             printf '\\033[32m{}\\033[39m\\r\\n\\033[2K'\n\
             sleep 30",
            TOKEN
        );
        let started = Instant::now();
        let token = run("styled", &body, Duration::from_secs(20)).expect("token");
        assert_eq!(token.as_str(), Some(TOKEN));
        assert!(started.elapsed() < Duration::from_secs(10), "the program ends once the token is read");
    }

    #[test]
    fn a_token_split_across_writes_and_one_at_the_end_are_whole() {
        let (head, tail) = TOKEN.split_at(20);
        let body = format!("printf '%s' '{head}'; sleep 0.3; printf '%s' '{tail}'");
        assert_eq!(run("split", &body, Duration::from_secs(20)).expect("token").as_str(), Some(TOKEN));
    }

    #[test]
    fn a_program_that_ends_without_a_token_fails() {
        assert_eq!(run("none", "printf 'Login cancelled\\r\\n'; exit 1", Duration::from_secs(20)).err(), Some("claudeSignInFailed"));
    }

    #[test]
    fn a_program_that_never_prints_a_token_times_out_and_is_killed() {
        let _serial = serial();
        let (directory, path) = script("slow", "trap '' HUP TERM\necho $$ > \"$(dirname \"$0\")/pid\"\nwhile :; do sleep 1; done");
        let started = Instant::now();
        let result = capture(&path, &[], OsStr::new("/usr/bin:/bin"), Duration::from_secs(2));
        assert_eq!(result.err(), Some("claudeSignInTimedOut"));
        assert!(started.elapsed() < Duration::from_secs(6));
        let pid: i32 = fs::read_to_string(directory.join("pid")).unwrap().trim().parse().unwrap();
        // SAFETY: signal 0 only checks that the process exists.
        assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "the program is gone");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_cancel_ends_a_waiting_sign_in_and_its_program() {
        let _serial = serial();
        let (directory, path) = script("cancel", "echo $$ > \"$(dirname \"$0\")/pid\"\nwhile :; do sleep 1; done");
        let busy = Busy::take().expect("free");
        let canceller = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(500));
            cancel();
        });
        let started = Instant::now();
        let result = capture(&path, &[], OsStr::new("/usr/bin:/bin"), Duration::from_secs(30));
        canceller.join().unwrap();
        assert_eq!(result.err(), Some("claudeSignInCancelled"));
        assert!(started.elapsed() < Duration::from_secs(5));
        let pid: i32 = fs::read_to_string(directory.join("pid")).unwrap().trim().parse().unwrap();
        // SAFETY: signal 0 only checks that the process exists.
        assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "the program is gone");
        drop(busy);
        // The next sign-in starts clean.
        drop(Busy::take().expect("free"));
        assert!(!cancelled());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_second_sign_in_waits_for_the_first() {
        let _serial = serial();
        let first = Busy::take().expect("free");
        assert_eq!(Busy::take().err(), Some("claudeSignInBusy"));
        drop(first);
        assert!(Busy::take().is_ok());
    }

    #[test]
    fn escapes_are_dropped_and_only_a_clean_token_counts() {
        let mut text = Vec::new();
        strip_ansi(b"\x1b[1;32mA\x1b]8;;http://x\x1b\\B\x1b(BC", &mut text);
        assert_eq!(text, b"ABC");
        assert_eq!(find_token(format!("x{TOKEN} ").as_bytes(), false), None, "glued to other text");
        assert_eq!(find_token(TOKEN.as_bytes(), false), None, "more may come");
        assert_eq!(find_token(TOKEN.as_bytes(), true), Some(TOKEN.as_bytes()));
    }
}
