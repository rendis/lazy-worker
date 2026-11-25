//! How an `ssh` of this app gets the passphrase of the device key.
//!
//! The app starts `/usr/bin/ssh` with `SSH_ASKPASS` set to its own program and
//! `SSH_ASKPASS_REQUIRE=force`, and `LAZY_WORKER_ASKPASS` set to the path of its socket. When ssh
//! needs the passphrase it runs that program with the prompt as its only argument. The program sees
//! `LAZY_WORKER_ASKPASS`, sends the prompt to the app over the socket, and prints the answer.
//!
//! The app answers only when the kernel says who asks: the caller is this app's own program, its
//! parent is `/usr/bin/ssh`, and the parent of that ssh is the app itself. The prompt must be the
//! one that ssh shows for our key file. Anything else is refused and recorded in the security log.
//! There is no agent, so no socket signs for whoever reaches it.

use super::{device_key::Secret, procs};
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    time::Duration,
};

/// Names the app socket for the program that ssh runs. It is not a secret.
pub const SOCKET_ENV: &str = "LAZY_WORKER_ASKPASS";
/// The program that every `ssh` of this app runs. Nothing else may ask.
pub const SSH: &str = "/usr/bin/ssh";
/// The longest answer line that the program reads.
const MAX_ANSWER: usize = 4096;
/// The longest prompt that the app reads. ssh cuts the key path at 100 bytes.
pub const MAX_PROMPT: usize = 512;

/// Runs the program side when ssh started this program as its askpass. Returns its exit code.
pub fn run_if_requested() -> Option<i32> {
    let socket = std::env::var_os(SOCKET_ENV)?;
    let args: Vec<OsString> = std::env::args_os().collect();
    // ssh passes exactly one argument: the prompt.
    let [_, prompt] = args.as_slice() else { return Some(1) };
    Some(ask(Path::new(&socket), &prompt.to_string_lossy()))
}

/// Sends the prompt to the app and prints the passphrase that it answers. Prints nothing else.
fn ask(socket: &Path, prompt: &str) -> i32 {
    let Ok(mut stream) = super::helper::connect(socket) else { return 1 };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let hello = serde_json::json!({ "hello": { "askpass": prompt } });
    if stream.write_all(format!("{hello}\n").as_bytes()).is_err() {
        return 1;
    }
    let mut reader = BufReader::new(stream).take(MAX_ANSWER as u64);
    let mut line = zeroize::Zeroizing::new(String::new());
    if reader.read_line(&mut line).is_err() {
        return 1;
    }
    let Ok(answer) = serde_json::from_str::<serde_json::Value>(&line) else { return 1 };
    let Some(passphrase) = answer.get("ok").and_then(|value| value.as_str()) else { return 1 };
    let mut out = std::io::stdout();
    let written = out.write_all(passphrase.as_bytes()).and_then(|()| out.write_all(b"\n")).and_then(|()| out.flush());
    i32::from(written.is_err())
}

/// Sets the askpass of an `ssh` of this app. `socket` is the app socket.
pub fn configure(command: &mut Command, socket: &Path) {
    if let Some(program) = program() {
        command
            .env("SSH_ASKPASS", program)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env(SOCKET_ENV, socket);
    }
}

static PROGRAM: OnceLock<Option<PathBuf>> = OnceLock::new();

/// This app's own program, as the kernel names it. A test runs as the test harness, so the
/// end-to-end test names the built app program with `LAZY_WORKER_TEST_PROGRAM` instead.
pub fn program() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(path) = TEST_PROGRAM.lock().ok().and_then(|path| path.clone()) {
        return Some(path);
    }
    PROGRAM
        .get_or_init(|| std::env::current_exe().and_then(std::fs::canonicalize).ok())
        .clone()
}

#[cfg(test)]
pub static TEST_PROGRAM: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// The prompt that ssh shows for a key: `Enter passphrase for key '%.100s': `, with the path cut
/// at 100 bytes.
pub fn expected_prompt(key: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let bytes = key.as_os_str().as_bytes();
    let cut = &bytes[..bytes.len().min(100)];
    format!("Enter passphrase for key '{}': ", String::from_utf8_lossy(cut))
}

/// Who connected, as the kernel says: the process, its program, and the two processes above it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    pub program: PathBuf,
    pub parent_program: PathBuf,
    pub grandparent: i32,
}

/// The caller of a connection, or nothing when any part of it cannot be read.
pub fn caller(stream: &UnixStream) -> Option<Caller> {
    let pid = peer_pid(stream)?;
    let process = procs::info(pid)?;
    let parent = procs::info(process.ppid)?;
    Some(Caller {
        program: procs::program(pid)?,
        parent_program: procs::program(parent.pid)?,
        grandparent: parent.ppid,
    })
}

/// The program of the process at the other end of a connection.
pub fn caller_program(stream: &UnixStream) -> Option<PathBuf> {
    procs::program(peer_pid(stream)?)
}

/// Whether the caller is this app's program, run by `/usr/bin/ssh`, run by this app.
pub fn allowed(caller: &Caller, own_program: &Path, app_pid: i32) -> bool {
    caller.program == own_program && caller.parent_program == Path::new(SSH) && caller.grandparent == app_pid
}

/// The process at the other end of a Unix socket.
#[cfg(target_os = "macos")]
fn peer_pid(stream: &UnixStream) -> Option<i32> {
    use std::os::fd::AsRawFd;
    let mut pid: libc::pid_t = 0;
    let mut length = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
    // SAFETY: the descriptor is open for the whole call, and `pid` and `length` are valid for writes.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&mut pid as *mut libc::pid_t).cast(),
            &mut length,
        )
    };
    (result == 0 && pid > 0).then_some(pid)
}

#[cfg(not(target_os = "macos"))]
fn peer_pid(_stream: &UnixStream) -> Option<i32> {
    None
}

/// What the app answers to an askpass connection: the passphrase, or the reason it refuses.
/// `own` is this app's program and `app` its process id.
pub fn answer(
    caller: Option<&Caller>,
    own: Option<&Path>,
    app: i32,
    prompt: &str,
    key: &Path,
    passphrase: impl FnOnce() -> Option<Secret>,
) -> Result<Secret, &'static str> {
    let own = own.ok_or("askpassCaller")?;
    if !caller.is_some_and(|caller| allowed(caller, own, app)) {
        return Err("askpassCaller");
    }
    if prompt != expected_prompt(key) {
        return Err("askpassPrompt");
    }
    passphrase().ok_or("askpassNoKey")
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = "/Applications/Lazy Worker.app/Contents/MacOS/lazy-worker";

    fn good() -> Caller {
        Caller { program: PathBuf::from(OWN), parent_program: PathBuf::from(SSH), grandparent: 500 }
    }

    #[test]
    fn only_our_program_under_our_own_ssh_is_allowed() {
        assert!(allowed(&good(), Path::new(OWN), 500));
        let mut other_program = good();
        other_program.program = PathBuf::from("/tmp/evil");
        let mut other_ssh = good();
        other_ssh.parent_program = PathBuf::from("/opt/homebrew/bin/ssh");
        let mut other_parent = good();
        other_parent.grandparent = 501;
        for bad in [other_program, other_ssh, other_parent] {
            assert!(!allowed(&bad, Path::new(OWN), 500), "{bad:?}");
        }
    }

    #[test]
    fn the_prompt_is_the_one_ssh_shows_for_our_key_and_cuts_long_paths() {
        let key = Path::new("/Users/me/Library/Application Support/com.rendis.lazyworker/remote/id_ed25519");
        assert_eq!(
            expected_prompt(key),
            "Enter passphrase for key '/Users/me/Library/Application Support/com.rendis.lazyworker/remote/id_ed25519': "
        );
        let long = PathBuf::from(format!("/{}/id_ed25519", "a".repeat(120)));
        let prompt = expected_prompt(&long);
        assert_eq!(prompt.len(), "Enter passphrase for key '': ".len() + 100);
    }

    #[test]
    fn a_foreign_caller_or_a_foreign_prompt_gets_no_passphrase() {
        let key = Path::new("/k/id_ed25519");
        let secret = || Some(zeroize::Zeroizing::new("p".repeat(64)));
        let own = Some(Path::new(OWN));
        let me = 4242;
        let ours = Caller { grandparent: me, ..good() };
        let answer = |caller: Option<&Caller>, prompt: &str, passphrase: &dyn Fn() -> Option<Secret>| {
            answer(caller, own, me, prompt, key, passphrase)
        };
        assert_eq!(answer(None, &expected_prompt(key), &secret), Err("askpassCaller"));
        assert_eq!(answer(Some(&good()), &expected_prompt(key), &secret), Err("askpassCaller"));
        assert_eq!(super::answer(Some(&ours), None, me, &expected_prompt(key), key, secret), Err("askpassCaller"));
        for prompt in [
            "Are you sure you want to continue connecting (yes/no/[fingerprint])? ",
            "me@host's password: ",
            "Enter passphrase for key '/k/other': ",
            "",
        ] {
            assert_eq!(answer(Some(&ours), prompt, &secret), Err("askpassPrompt"), "{prompt}");
        }
        assert_eq!(answer(Some(&ours), &expected_prompt(key), &|| None), Err("askpassNoKey"));
        assert_eq!(answer(Some(&ours), &expected_prompt(key), &secret).unwrap().as_str(), "p".repeat(64));
    }
}
