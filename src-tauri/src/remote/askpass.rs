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
//!
//! `verify` is the one check of every connection to the app socket, for each thing a caller can
//! claim to be (`Claim`).

use super::{device_key::Secret, procs, user_auth};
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

/// The sshd programs of the system. sshd runs a forced command under its session process:
/// `sshd-session` from OpenSSH 9.8, `sshd` itself before (macOS 12 to 14).
pub const SSHD: [&str; 2] = ["/usr/libexec/sshd-session", "/usr/sbin/sshd"];
/// How many processes above the caller are read. The helper sits at most a shell and a session
/// process below the sshd of the system.
const MAX_ANCESTORS: usize = 6;

/// One process above the caller, as the kernel says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ancestor {
    pub pid: i32,
    pub uid: u32,
    pub program: PathBuf,
}

/// Who connected, as the kernel says: its program, the arguments it was started with, the
/// `SSH_USER_AUTH` of the environment it was started with, and the processes above it, its parent
/// first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub user_auth: user_auth::Exposed,
    pub ancestors: Vec<Ancestor>,
}

/// What a connection to the app socket says it is. The kernel must confirm it (`verify`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim<'a> {
    /// The helper that the `authorized_keys` line of this peer runs: requests, a shell, or a link.
    /// `key` is the key stored for the peer, the one its line names.
    Peer { id: &'a str, key: &'a str },
    /// The helper that the pairing line runs, with the pairing key.
    Pair,
    /// The askpass of an `ssh` of this app.
    Askpass,
    /// A terminal shell of this app (`<app> shell <device id> <token>`). Its one-time token is the proof.
    Attach,
}

impl Claim<'_> {
    /// The code that a claim the kernel does not confirm answers.
    pub fn refusal(self) -> &'static str {
        match self {
            Claim::Peer { .. } | Claim::Pair => "peerCaller",
            Claim::Askpass => "askpassCaller",
            Claim::Attach => "shellCaller",
        }
    }
}

/// The caller of a connection, or nothing when any part of it cannot be read.
pub fn caller(stream: &UnixStream) -> Option<Caller> {
    let pid = peer_pid(stream)?;
    let mut ancestors = Vec::new();
    let (mut parent, _) = procs::owner(pid)?;
    while parent > 1 && ancestors.len() < MAX_ANCESTORS {
        let (above, uid) = procs::owner(parent)?;
        ancestors.push(Ancestor { pid: parent, uid, program: procs::program(parent)? });
        parent = above;
    }
    let user_auth = user_auth::Exposed::from_values(procs::environment(pid, user_auth::ENV));
    Some(Caller { program: procs::program(pid)?, args: procs::arguments(pid)?, user_auth, ancestors })
}

/// Whether the kernel confirms a claim. The caller always runs this app's own program `own`, and:
///
/// - for a peer or the pairing, it runs with exactly the arguments of the forced command of that
///   line (`remote --peer <id>` or `remote --pair`), inside an SSH session of the system's sshd.
///   Walking up from its parent, each process is ours (`ours`) until one of `sshd_uid` (root)
///   runs an `SSHD` program. A process of this user cannot put itself under a root process, so only
///   a login that sshd accepted gets there.
/// - for askpass, its parent is `/usr/bin/ssh`, and the parent of that ssh is this app (`app`).
/// - for a terminal shell, nothing more: the one-time token of the click proves the rest.
///
/// It cannot tell which key sshd accepted: `confirm` checks that. Nor can it stop a process that
/// writes into ours.
pub fn verify(caller: Option<&Caller>, claim: Claim, own: Option<&Path>, app: i32, ours: u32, sshd_uid: u32) -> bool {
    let (Some(caller), Some(own)) = (caller, own) else { return false };
    if caller.program != own {
        return false;
    }
    let args = |expected: &[&str]| caller.args.iter().map(OsString::as_os_str).eq(expected.iter().map(std::ffi::OsStr::new));
    let under_sshd = || {
        for ancestor in &caller.ancestors {
            if ancestor.uid == sshd_uid && SSHD.iter().any(|sshd| ancestor.program == Path::new(sshd)) {
                return true;
            }
            if ancestor.uid != ours {
                return false;
            }
        }
        false
    };
    match claim {
        Claim::Peer { id, .. } => args(&["remote", "--peer", id]) && under_sshd(),
        Claim::Pair => args(&["remote", "--pair"]) && under_sshd(),
        Claim::Askpass => {
            let mut above = caller.ancestors.iter();
            above.next().is_some_and(|ssh| ssh.program == Path::new(SSH)) && above.next().is_some_and(|parent| parent.pid == app)
        }
        Claim::Attach => true,
    }
}

/// Whether sshd accepted the key of the line that a peer or the pairing claims (`user_auth`), for a
/// caller that `verify` confirmed. `required` holds while our drop-in exposes it. Other claims have
/// no key.
pub fn confirm(caller: &Caller, claim: Claim, required: bool, read: impl FnOnce(&Path) -> Result<String, &'static str>) -> Result<(), &'static str> {
    let key = match claim {
        Claim::Peer { key, .. } => key,
        Claim::Pair => super::pairing_key::PUBLIC,
        Claim::Askpass | Claim::Attach => return Ok(()),
    };
    user_auth::confirm(&caller.user_auth, key, required, read)
}

/// `verify`, then `confirm`, for a connection to this app, against the sshd of the system, which
/// runs as root. It answers the code of the refusal.
pub fn check(stream: &UnixStream, claim: Claim) -> Result<(), &'static str> {
    check_with(stream, claim, 0, super::access::exposes_user_auth())
}

/// The same against an sshd of this user, as a test runs one, with our drop-in.
#[cfg(test)]
pub fn check_under(stream: &UnixStream, claim: Claim, sshd_uid: u32) -> Result<(), &'static str> {
    check_with(stream, claim, sshd_uid, true)
}

fn check_with(stream: &UnixStream, claim: Claim, sshd_uid: u32, required: bool) -> Result<(), &'static str> {
    // SAFETY: `getpid` takes no arguments.
    let app = unsafe { libc::getpid() };
    let caller = caller(stream);
    if !verify(caller.as_ref(), claim, program().as_deref(), app, super::our_uid(), sshd_uid) {
        return Err(claim.refusal());
    }
    caller.map_or(Err(claim.refusal()), |caller| confirm(&caller, claim, required, user_auth::read_file))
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
    if !verify(caller, Claim::Askpass, own, app, super::our_uid(), 0) {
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

    const ME: u32 = 501;

    fn above(pid: i32, uid: u32, program: &str) -> Ancestor {
        Ancestor { pid, uid, program: PathBuf::from(program) }
    }

    fn good() -> Caller {
        Caller { program: PathBuf::from(OWN), args: Vec::new(), user_auth: user_auth::Exposed::Absent, ancestors: vec![above(600, ME, SSH), above(500, ME, OWN)] }
    }

    fn allowed(caller: &Caller, app: i32) -> bool {
        verify(Some(caller), Claim::Askpass, Some(Path::new(OWN)), app, ME, 0)
    }

    #[test]
    fn only_our_program_under_our_own_ssh_is_allowed() {
        assert!(allowed(&good(), 500));
        let mut other_program = good();
        other_program.program = PathBuf::from("/tmp/evil");
        let mut other_ssh = good();
        other_ssh.ancestors[0].program = PathBuf::from("/opt/homebrew/bin/ssh");
        let mut other_parent = good();
        other_parent.ancestors[1].pid = 501;
        let mut alone = good();
        alone.ancestors.truncate(1);
        for bad in [other_program, other_ssh, other_parent, alone] {
            assert!(!allowed(&bad, 500), "{bad:?}");
        }
        assert!(!verify(None, Claim::Askpass, Some(Path::new(OWN)), 500, ME, 0));
        assert!(!verify(Some(&good()), Claim::Askpass, None, 500, ME, 0));
    }

    const PEER: &str = "0123456789abcdef0123456789abcdef";
    const OTHER: &str = "fedcba9876543210fedcba9876543210";
    const KEY: &str = crate::remote::peers::testing::KEY;
    const PEER_CLAIM: Claim<'static> = Claim::Peer { id: PEER, key: KEY };

    /// The helper as the forced command of a line runs it: under the user's session process of
    /// sshd, under the root one.
    fn helper(args: &[&str]) -> Caller {
        Caller {
            program: PathBuf::from(OWN),
            args: args.iter().map(OsString::from).collect(),
            user_auth: user_auth::Exposed::Absent,
            ancestors: vec![above(900, ME, SSHD[0]), above(899, 0, SSHD[0])],
        }
    }

    fn confirms(caller: &Caller, claim: Claim) -> bool {
        verify(Some(caller), claim, Some(Path::new(OWN)), 500, ME, 0)
    }

    #[test]
    fn a_peer_is_the_helper_of_its_own_line_inside_a_login_of_the_system_sshd() {
        let peer = helper(&["remote", "--peer", PEER]);
        assert!(confirms(&peer, PEER_CLAIM));
        // A login shell that did not exec the command, and the sshd of macOS 12 to 14.
        let mut shell = peer.clone();
        shell.ancestors.insert(0, above(901, ME, "/bin/bash"));
        let mut old = peer.clone();
        old.ancestors = vec![above(900, ME, SSHD[1]), above(899, 0, SSHD[1])];
        assert!(confirms(&shell, PEER_CLAIM) && confirms(&old, PEER_CLAIM));
        assert!(confirms(&helper(&["remote", "--pair"]), Claim::Pair));
    }

    #[test]
    fn a_forged_peer_hello_is_refused() {
        let peer = helper(&["remote", "--peer", PEER]);
        // The hello names another peer than the line's forced command.
        assert!(!confirms(&peer, Claim::Peer { id: OTHER, key: KEY }));
        assert!(!confirms(&peer, Claim::Pair));
        assert!(!confirms(&helper(&["remote", "--pair"]), PEER_CLAIM));
        for args in [&["remote", "--peer", PEER, "x"][..], &["remote", "--peer"], &[], &["shell", PEER, "t"]] {
            assert!(!confirms(&helper(args), PEER_CLAIM), "{args:?}");
        }
        // Another program, or ours started by a process of this user: a terminal, an sshd that the
        // user started, an sshd of the system put under a process of the user, or nothing above.
        let mut other = peer.clone();
        other.program = PathBuf::from("/tmp/evil");
        let mut terminal = peer.clone();
        terminal.ancestors = vec![above(700, ME, "/bin/zsh"), above(699, 0, "/usr/bin/login")];
        let mut own_sshd = peer.clone();
        own_sshd.ancestors = vec![above(900, ME, SSHD[0]), above(899, ME, SSHD[1]), above(898, ME, "/bin/zsh")];
        let mut hidden = peer.clone();
        hidden.ancestors = vec![above(700, ME, "/tmp/evil"), above(699, 0, "/sbin/launchd"), above(899, 0, SSHD[0])];
        let mut orphan = peer.clone();
        orphan.ancestors.clear();
        for bad in [other, terminal, own_sshd, hidden, orphan] {
            assert!(!confirms(&bad, PEER_CLAIM), "{bad:?}");
        }
        // A test names its own user as the one of its sshd, and only then is that sshd enough.
        let mut test = peer.clone();
        test.ancestors = vec![above(900, ME, SSHD[0]), above(899, ME, SSHD[1])];
        assert!(verify(Some(&test), PEER_CLAIM, Some(Path::new(OWN)), 500, ME, ME));
    }

    /// The kernel names this test process at the other end of a socket pair: its program, its
    /// arguments as it started, and the processes above it up to a root one.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_kernel_names_the_caller_with_its_arguments_and_ancestors() {
        let (one, _other) = UnixStream::pair().unwrap();
        let found = caller(&one).expect("the caller is read");
        assert_eq!(found.program, std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap());
        assert_eq!(found.args, std::env::args_os().skip(1).collect::<Vec<_>>());
        assert!(!found.ancestors.is_empty());
        assert_eq!(procs::owner(1).map(|(_, uid)| uid), Some(0), "a root process is read too");
        // This test runs in no SSH session.
        let own = found.program.clone();
        assert!(!verify(Some(&found), PEER_CLAIM, Some(&own), 0, super::super::our_uid(), 0));
    }

    /// A peer needs the key stored for it, the pairing the pairing key, and both a file when our
    /// drop-in exposes it. Askpass and a terminal shell have no key.
    #[test]
    fn sshd_must_have_accepted_the_key_of_the_claimed_line() {
        let pairing = crate::remote::pairing_key::PUBLIC;
        let mut peer = helper(&["remote", "--peer", PEER]);
        peer.user_auth = user_auth::Exposed::Path("/tmp/sshauth.AbC123dEf456GhI".into());
        let with = |key: &'static str| move |_: &Path| Ok(format!("publickey {key}\n"));
        assert_eq!(confirm(&peer, PEER_CLAIM, true, with(KEY)), Ok(()));
        assert_eq!(confirm(&peer, PEER_CLAIM, true, with(pairing)), Err("userAuthKey"));
        assert_eq!(confirm(&peer, Claim::Pair, true, with(pairing)), Ok(()));
        assert_eq!(confirm(&peer, Claim::Pair, true, with(KEY)), Err("userAuthKey"));
        let unread = |_: &Path| -> Result<String, &'static str> { panic!("no key to check") };
        assert_eq!(confirm(&peer, Claim::Askpass, true, unread), Ok(()));
        assert_eq!(confirm(&peer, Claim::Attach, true, unread), Ok(()));
        peer.user_auth = user_auth::Exposed::Absent;
        assert_eq!(confirm(&peer, PEER_CLAIM, true, unread), Err("userAuthMissing"));
        assert_eq!(confirm(&peer, Claim::Pair, true, unread), Err("userAuthMissing"));
        assert_eq!(confirm(&peer, PEER_CLAIM, false, unread), Ok(()));
    }

    #[test]
    fn a_terminal_shell_needs_our_program_only() {
        let mut terminal = helper(&["shell", PEER, "token"]);
        terminal.ancestors = vec![above(700, ME, "/bin/zsh")];
        assert!(confirms(&terminal, Claim::Attach));
        terminal.program = PathBuf::from("/tmp/evil");
        assert!(!confirms(&terminal, Claim::Attach));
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
        let mut ours = good();
        ours.ancestors[1].pid = me;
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
