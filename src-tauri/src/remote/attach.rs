//! A terminal shell on a device that this one controls.
//!
//! A terminal is not the app, so it never gets the passphrase of the device key. When the person
//! clicks Open in Terminal or Copy command, the app makes a token that works once and for a short
//! time, and the terminal runs `<app> shell <device id> <token>`. That program sends the token over
//! the app socket. The app checks the token, and that the kernel names the caller as its own
//! program, opens the master of one shell session itself (it logs in through `askpass`), and answers
//! the ssh arguments that attach to that master. The program runs `/usr/bin/ssh` with them in the
//! terminal and keeps the socket open. When the socket closes, the app closes that master.
//!
//! A token only comes from a click of the person here, so another program of this user cannot open
//! a shell on its own. It is in the arguments of a process, which other users can read in the
//! process list, but only this user reaches the app socket, and it works once.

use super::identity::DeviceId;
use std::{
    collections::HashMap,
    ffi::OsString,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

/// The first word of the program mode.
pub const WORD: &str = "shell";
/// What the program mode says to a line without a valid device and token. A test looks for this
/// text in the built program to know that it has this mode.
pub const REFUSED: &str = "open the shell from Lazy Worker.";
/// How long a token from Open in Terminal waits for its terminal.
pub const OPEN_FOR: Duration = Duration::from_secs(120);
/// How long a token from Copy command waits for the person to paste it.
pub const COPY_FOR: Duration = Duration::from_secs(600);
/// The most tokens that wait at once. The oldest goes first.
const MAX_TOKENS: usize = 16;
/// The longest answer line: the ssh arguments.
const MAX_ANSWER: u64 = 64 * 1024;

/// A token: 32 lowercase hexadecimal characters.
fn valid_token(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The tokens that wait for their terminal.
#[derive(Default)]
pub struct Tokens(Mutex<HashMap<String, (String, Instant)>>);

impl Tokens {
    /// A new token for `peer`, valid for `ttl`.
    pub fn issue(&self, peer: &DeviceId, ttl: Duration) -> Result<String, &'static str> {
        let token = super::identity::random_id()?.as_str().to_owned();
        let mut map = self.0.lock().map_err(|_| "shellUnavailable")?;
        let now = Instant::now();
        map.retain(|_, (_, until)| *until > now);
        while map.len() >= MAX_TOKENS {
            let Some(oldest) = map.iter().min_by_key(|(_, (_, until))| *until).map(|(key, _)| key.clone()) else { break };
            map.remove(&oldest);
        }
        map.insert(token.clone(), (peer.as_str().to_owned(), now + ttl));
        Ok(token)
    }

    /// Takes a token for `peer`. It works once, before its time ends, and only for its device.
    pub fn take(&self, peer: &str, token: &str) -> Result<(), &'static str> {
        let mut map = self.0.lock().map_err(|_| "shellUnavailable")?;
        let Some((owner, until)) = map.remove(token) else { return Err("shellTokenInvalid") };
        (owner == peer && until > Instant::now()).then_some(()).ok_or("shellTokenInvalid")
    }
}

/// Runs the program mode when a terminal started this program as `shell <device id> <token>`.
/// Returns its exit code.
pub fn run_if_requested() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().collect();
    if args.get(1).is_none_or(|word| word != WORD) {
        return None;
    }
    let fail = |text: &str| {
        eprintln!("Lazy Worker: {text}");
        Some(1)
    };
    let [_, _, peer, token] = args.as_slice() else { return fail(REFUSED) };
    let (Some(peer), Some(token)) = (peer.to_str(), token.to_str()) else { return fail(REFUSED) };
    if DeviceId::parse(peer).is_err() || !valid_token(token) {
        return fail(REFUSED);
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from).filter(|home| home.is_absolute()) else {
        return fail("the home folder is unknown.");
    };
    Some(attach(&super::helper::socket_path(&home), peer, token))
}

/// Asks the app for the session, runs ssh in this terminal, and holds the socket until ssh ends.
fn attach(socket: &Path, peer: &str, token: &str) -> i32 {
    let Ok(mut stream) = super::helper::connect(socket) else {
        eprintln!("Lazy Worker: the app is not running.");
        return 1;
    };
    let hello = serde_json::json!({ "hello": { "attach": { "peer": peer, "token": token } } });
    if stream.write_all(format!("{hello}\n").as_bytes()).is_err() {
        return 1;
    }
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(reader) = stream.try_clone() else { return 1 };
    let mut line = String::new();
    if BufReader::new(reader).take(MAX_ANSWER).read_line(&mut line).is_err() {
        eprintln!("Lazy Worker: the app did not answer.");
        return 1;
    }
    let answer: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
    let Some(args) = answer.get("ok").and_then(|value| value.as_array()) else {
        let code = answer.get("error").and_then(|value| value.as_str()).unwrap_or("remoteUnavailable");
        eprintln!("Lazy Worker: the shell did not open ({code}).");
        return 1;
    };
    let Some(args) = args.iter().map(|arg| arg.as_str().map(str::to_owned)).collect::<Option<Vec<String>>>() else {
        return 1;
    };
    // The program is fixed. The arguments come from the app, and attach to its master only.
    let mut ssh = Command::new(super::askpass::SSH);
    ssh.args(&args).env_clear().env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
    for name in ["HOME", "TERM", "LANG", "LC_ALL", "LC_CTYPE"] {
        if let Some(value) = std::env::var_os(name) {
            ssh.env(name, value);
        }
    }
    let code = ssh
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .map_or(1, |status| status.code().unwrap_or(1));
    // Closing the socket tells the app that the session ended, and it closes the master.
    drop(stream);
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer() -> DeviceId {
        DeviceId::parse("0123456789abcdef0123456789abcdef").unwrap()
    }

    #[test]
    fn a_token_works_once_for_its_device_before_its_time_ends() {
        let tokens = Tokens::default();
        let token = tokens.issue(&peer(), Duration::from_secs(60)).unwrap();
        assert!(valid_token(&token));
        assert_eq!(tokens.take("fedcba9876543210fedcba9876543210", &token), Err("shellTokenInvalid"));
        // A try with another device spends it too.
        assert_eq!(tokens.take(peer().as_str(), &token), Err("shellTokenInvalid"));
        let token = tokens.issue(&peer(), Duration::from_secs(60)).unwrap();
        assert_eq!(tokens.take(peer().as_str(), &token), Ok(()));
        assert_eq!(tokens.take(peer().as_str(), &token), Err("shellTokenInvalid"));
        let late = tokens.issue(&peer(), Duration::ZERO).unwrap();
        assert_eq!(tokens.take(peer().as_str(), &late), Err("shellTokenInvalid"));
        assert_eq!(tokens.take(peer().as_str(), "nope"), Err("shellTokenInvalid"));
        // At most a few wait at once, and the oldest goes first.
        let first = tokens.issue(&peer(), Duration::from_secs(60)).unwrap();
        for _ in 0..MAX_TOKENS {
            tokens.issue(&peer(), Duration::from_secs(120)).unwrap();
        }
        assert_eq!(tokens.take(peer().as_str(), &first), Err("shellTokenInvalid"));
    }
}
