//! A terminal shell on a device that this one controls, which passes through the app.
//!
//! A terminal is not the app, so it never gets the passphrase of the device key, and it never runs
//! ssh. When the person clicks Open in Terminal or Copy command, the app makes a token that works
//! once and for a short time, and the terminal runs `<app> shell <device id> <token>`. That program
//! sends the token over the app socket. The app checks the token, and that the kernel names the
//! caller as its own program, and opens the shell itself on an SSH connection of its own (`open`),
//! logging in through `askpass`. Then the program relays: it puts its terminal in raw mode, sends
//! what the person types and the size of the window as frames (`super::terminal`), and prints what
//! comes back. The app paces the input on its way to the device (`terminal::Pacer`). The program
//! exits with the code of the shell. When its socket closes, the app ends the ssh, and with it the
//! shell; the app does the same when the device is removed or the app quits.
//!
//! A token only comes from a click of the person here, so another program of this user cannot open
//! a shell on its own. It is in the arguments of a process, which other users can read in the
//! process list, but only this user reaches the app socket, and it works once.

use super::{
    destination::Destination,
    identity::DeviceId,
    terminal::{self, Frame, Pacer},
    wire::{read_line, MAX_RESPONSE_LINE},
    Layout,
};
use std::{
    collections::HashMap,
    ffi::OsString,
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout},
    sync::{
        atomic::{AtomicI32, AtomicUsize, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

/// The shells that this app relays now, from a terminal here to a device it controls. A restart ends them.
static RELAYS: AtomicUsize = AtomicUsize::new(0);

/// Whether this app relays a shell now.
pub fn relaying() -> bool {
    RELAYS.load(Ordering::Relaxed) > 0
}

/// Counts one relay until it drops.
struct Relay;

impl Relay {
    fn start() -> Self {
        RELAYS.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        RELAYS.fetch_sub(1, Ordering::Relaxed);
    }
}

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
/// How long the program waits for the app to open the shell: the login may wait for the person
/// to allow the Keychain.
const OPEN_WAIT: Duration = Duration::from_secs(90);
/// For every write of the app to the program.
const WRITE_WAIT: Duration = Duration::from_secs(60);
/// The most of ssh's error text that is kept, to name why a shell did not open.
const MAX_STDERR: usize = 8 * 1024;
/// The answer of the app and of the helper when the shell is open. The frames follow it.
pub const OPENED: &str = "{\"ok\":\"shell\"}";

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

/// The codes that a refused shell may answer. Any other word becomes `shellUnavailable`, so only a
/// fixed word of ours goes on.
const CODES: [&str; 9] = [
    "notPermitted",
    "notPaired",
    "appNotRunning",
    "busy",
    "shellUnavailable",
    "remoteUnavailable",
    "commandNotAllowed",
    "peerCaller",
    "shellTokenInvalid",
];

fn known_code(answer: &[u8]) -> &'static str {
    let code = serde_json::from_slice::<serde_json::Value>(answer)
        .ok()
        .and_then(|value| value.get("error")?.as_str().map(str::to_owned));
    code.and_then(|code| CODES.iter().find(|known| **known == code).copied()).unwrap_or("shellUnavailable")
}

/// A shell that the helper of a device opened, on the ssh connection of this app that carries it.
pub struct Opened {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    _call: super::ssh::Call,
}

/// Opens a shell on `destination`: ssh on a connection of its own, the shell line first, and then
/// the answer of the helper there, which says `ok` only while the grant lasts. It waits for the
/// login, so call it off the main thread.
pub fn open(layout: &Layout, destination: &Destination, peer: &DeviceId) -> Result<Opened, &'static str> {
    let mut call = super::ssh::shell_command(layout, destination, peer)?;
    let mut child = call.spawn()?;
    let (Some(input), Some(output), Some(mut stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("sshFailed");
    };
    // ssh's error text says why a login failed. It is read apart, so a full pipe never stops ssh.
    let errors = Arc::new(Mutex::new(Vec::new()));
    {
        let errors = errors.clone();
        thread::spawn(move || {
            let mut chunk = [0u8; 1024];
            while let Ok(count) = stderr.read(&mut chunk) {
                if count == 0 {
                    break;
                }
                let mut kept = errors.lock().unwrap_or_else(|error| error.into_inner());
                let room = MAX_STDERR.saturating_sub(kept.len());
                kept.extend_from_slice(&chunk[..count.min(room)]);
            }
        });
    }
    let (answered, answer) = mpsc::channel();
    thread::spawn(move || {
        let mut output = BufReader::new(output);
        let line = read_line(&mut output, MAX_RESPONSE_LINE).ok().flatten();
        let _ = answered.send((line, output));
    });
    let fail = |child: &mut Child, code: &'static str| {
        let _ = child.kill();
        let _ = child.wait();
        Err(code)
    };
    match answer.recv_timeout(OPEN_WAIT) {
        Ok((Some(line), output)) if line == OPENED.as_bytes() => Ok(Opened { child, input, output, _call: call }),
        Ok((Some(line), _)) => fail(&mut child, known_code(&line)),
        Ok((None, _)) => {
            // ssh ended before the helper answered: 255 is ssh itself, with its reason in stderr.
            let status = child.wait().ok().and_then(|status| status.code());
            thread::sleep(Duration::from_millis(50));
            let text = String::from_utf8_lossy(&errors.lock().unwrap_or_else(|error| error.into_inner())).into_owned();
            Err(if status == Some(255) { super::ssh::classify_stderr(&text) } else { "shellUnavailable" })
        }
        Err(_) => fail(&mut child, "sshTimeout"),
    }
}

/// What the program sends that the app passes on, paced.
enum Input {
    Keys(Vec<u8>),
    Resize(u16, u16),
}

impl Opened {
    /// Relays between the program of the terminal on `socket` and the helper, until either ends.
    /// The end of the socket ends ssh, and so the shell.
    pub fn serve(self, socket: crate::platform::Duplex) {
        let _relay = Relay::start();
        let Self { child, input, output, _call } = self;
        let child = Arc::new(Mutex::new(child));
        let end = {
            let child = child.clone();
            move || {
                let mut child = child.lock().unwrap_or_else(|error| error.into_inner());
                let _ = child.kill();
            }
        };
        let (Ok(reader), Ok(mut writer)) = (socket.try_clone(), socket.try_clone()) else {
            end();
            return;
        };
        let _ = writer.set_write_timeout(Some(WRITE_WAIT));
        let _ = reader.set_read_timeout(None);
        let (sender, inputs) = mpsc::channel();
        // What the person types, and the window size, from the program.
        {
            let end = end.clone();
            thread::spawn(move || {
                let mut reader = BufReader::new(reader);
                loop {
                    let sent = match Frame::read(&mut reader) {
                        Ok(Some(Frame::Data(bytes))) => sender.send(Input::Keys(bytes)),
                        Ok(Some(Frame::Resize { rows, cols })) => sender.send(Input::Resize(rows, cols)),
                        // Only input comes this way. The end of the program ends the shell.
                        Ok(Some(_)) | Ok(None) | Err(_) => break,
                    };
                    if sent.is_err() {
                        break;
                    }
                }
                end();
            });
        }
        // The input leaves for the device on the tick only.
        {
            let end = end.clone();
            thread::spawn(move || {
                pace(inputs, input, Instant::now, terminal::chaff_time);
                end();
            });
        }
        // What the shell prints, and its exit code, back to the program. A fake key's answer stays here.
        let mut output = output;
        loop {
            match Frame::read(&mut output) {
                Ok(Some(Frame::Chaff)) => {}
                Ok(Some(frame @ Frame::Data(_))) => {
                    if writer.write_all(&frame.encode()).is_err() {
                        break;
                    }
                }
                Ok(Some(frame @ Frame::Exit(_))) => {
                    let _ = writer.write_all(&frame.encode());
                    break;
                }
                Ok(Some(_)) | Ok(None) | Err(_) => break,
            }
        }
        end();
        let _ = socket.shutdown(std::net::Shutdown::Both);
        let _ = child.lock().unwrap_or_else(|error| error.into_inner()).wait();
    }
}

/// Sends the input of `inputs` to `ssh` on the tick of a `Pacer`, with fake keys after typing
/// stops. Returns when the input ends or ssh does.
fn pace(inputs: mpsc::Receiver<Input>, mut ssh: impl Write, now: impl Fn() -> Instant, chaff: impl Fn() -> Duration) {
    let mut pacer = Pacer::new(terminal::TICK);
    loop {
        let input = match pacer.due() {
            Some(due) => match inputs.recv_timeout(due.saturating_duration_since(now())) {
                Ok(input) => Some(input),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            },
            None => match inputs.recv() {
                Ok(input) => Some(input),
                Err(_) => return,
            },
        };
        match input {
            Some(Input::Keys(bytes)) => pacer.keys(&bytes, now()),
            Some(Input::Resize(rows, cols)) => pacer.resize(rows, cols, now()),
            None => {}
        }
        for frame in pacer.tick(now(), &chaff) {
            if ssh.write_all(&frame.encode()).and_then(|()| ssh.flush()).is_err() {
                return;
            }
        }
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

/// Plain words for the person at the terminal, for a shell that did not open.
fn refusal_text(code: &str) -> String {
    match code {
        "notPermitted" | "notPaired" => "Full shell is off on that device.".to_owned(),
        "appNotRunning" => "Lazy Worker is not running on that device.".to_owned(),
        "shellUnavailable" => "That device has no login shell for this user.".to_owned(),
        "shellTokenInvalid" => "This command works once. Open the shell from Lazy Worker again.".to_owned(),
        "busy" => "That device has as many shells open as it allows.".to_owned(),
        _ => format!("The shell did not open ({code})."),
    }
}

/// Asks the app for the shell, then relays this terminal to it until the shell ends.
fn attach(socket: &Path, peer: &str, token: &str) -> i32 {
    let Ok(stream) = super::helper::connect(socket) else {
        eprintln!("Lazy Worker: the app is not running.");
        return 1;
    };
    let hello = serde_json::json!({ "hello": { "attach": { "peer": peer, "token": token } } });
    let Ok(mut writer) = stream.try_clone() else { return 1 };
    if writer.write_all(format!("{hello}\n").as_bytes()).is_err() {
        return 1;
    }
    let _ = stream.set_read_timeout(Some(OPEN_WAIT));
    let mut reader = BufReader::new(stream);
    let answer = match read_line(&mut reader, MAX_RESPONSE_LINE) {
        Ok(Some(line)) => line,
        _ => {
            eprintln!("Lazy Worker: the app did not answer.");
            return 1;
        }
    };
    if answer != OPENED.as_bytes() {
        let code = serde_json::from_slice::<serde_json::Value>(&answer)
            .ok()
            .and_then(|value| value.get("error")?.as_str().map(str::to_owned))
            .filter(|code| code.len() <= 48 && code.bytes().all(|byte| byte.is_ascii_alphanumeric()))
            .unwrap_or_else(|| "remoteUnavailable".to_owned());
        eprintln!("Lazy Worker: {}", refusal_text(&code));
        return 1;
    }
    let _ = reader.get_ref().set_read_timeout(None);
    let raw = RawMode::enter();
    let writer = Arc::new(Mutex::new(writer));
    let send = {
        let writer = writer.clone();
        move |frame: Frame| writer.lock().unwrap_or_else(|error| error.into_inner()).write_all(&frame.encode()).is_ok()
    };
    // The size now, and again on each change of the window.
    if let Some((rows, cols)) = terminal::window_size(0) {
        send(Frame::Resize { rows, cols });
    }
    if let Some(changes) = window_changes() {
        let send = send.clone();
        thread::spawn(move || {
            let mut changes = changes;
            let mut byte = [0u8; 64];
            while matches!(changes.read(&mut byte), Ok(count) if count > 0) {
                if let Some((rows, cols)) = terminal::window_size(0) {
                    if !send(Frame::Resize { rows, cols }) {
                        break;
                    }
                }
            }
        });
    }
    // What the person types. The end of the input sends nothing: the shell ends on its own.
    thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut chunk = vec![0u8; 4096];
        loop {
            match stdin.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    if !terminal::data_frames(&chunk[..count]).all(&send) {
                        break;
                    }
                }
            }
        }
    });
    let mut stdout = std::io::stdout().lock();
    let code = loop {
        match Frame::read(&mut reader) {
            Ok(Some(Frame::Data(bytes))) => {
                if stdout.write_all(&bytes).and_then(|()| stdout.flush()).is_err() {
                    break 1;
                }
            }
            Ok(Some(Frame::Exit(code))) => break code,
            // The app closed without a code: the device or the app went, or the access ended.
            _ => {
                drop(raw);
                eprintln!("\r\nLazy Worker: the shell ended.");
                return 255;
            }
        }
    };
    drop(raw);
    code
}

/// The settings of the terminal before raw mode, for every way out: a normal end, a signal, and a panic.
static SAVED: OnceLock<libc::termios> = OnceLock::new();
/// The pipe that a change of the window size writes to, from its signal handler.
static WINDOW_PIPE: AtomicI32 = AtomicI32::new(-1);

/// Puts the settings back. It only calls `tcsetattr`, so a signal handler may call it.
fn restore_terminal() {
    if let Some(saved) = SAVED.get() {
        // SAFETY: `tcsetattr` reads the saved settings, which live for the whole program.
        unsafe { libc::tcsetattr(0, libc::TCSANOW, saved) };
    }
}

extern "C" fn on_ending_signal(signal: libc::c_int) {
    restore_terminal();
    // SAFETY: `signal` and `raise` are async-signal-safe. The default action then ends the program.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
}

extern "C" fn on_window_change(_: libc::c_int) {
    let fd = WINDOW_PIPE.load(Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: `write` is async-signal-safe. A full pipe already holds a change to read.
        unsafe { libc::write(fd, [1u8].as_ptr().cast(), 1) };
    }
}

/// The terminal of this program in raw mode, as ssh puts it, while this lives. Nothing when the
/// input is not a terminal.
struct RawMode;

impl RawMode {
    fn enter() -> Option<Self> {
        // SAFETY: the struct is plain data, so all zeros is a valid value.
        let mut settings: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: `isatty` and `tcgetattr` read the state of descriptor 0 into `settings`.
        if unsafe { libc::isatty(0) } != 1 || unsafe { libc::tcgetattr(0, &mut settings) } != 0 {
            return None;
        }
        let _ = SAVED.set(settings);
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_terminal();
            previous(info);
        }));
        for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM] {
            // SAFETY: the handler only calls async-signal-safe functions.
            unsafe { libc::signal(signal, on_ending_signal as *const () as libc::sighandler_t) };
        }
        let mut raw = settings;
        // SAFETY: `cfmakeraw` changes the copy, and `tcsetattr` reads it.
        unsafe {
            libc::cfmakeraw(&mut raw);
            libc::tcsetattr(0, libc::TCSADRAIN, &raw);
        }
        Some(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        restore_terminal();
    }
}

/// A pipe that gets a byte on each change of the window size, or nothing when it cannot be made.
fn window_changes() -> Option<std::fs::File> {
    use std::os::fd::FromRawFd;
    let mut ends = [-1; 2];
    // SAFETY: `pipe` writes two new descriptors into `ends`.
    if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
        return None;
    }
    for fd in ends {
        // SAFETY: `fcntl` sets flags on descriptors that this process owns.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    // SAFETY: as above. A full pipe must never block the handler.
    unsafe { libc::fcntl(ends[1], libc::F_SETFL, libc::O_NONBLOCK) };
    WINDOW_PIPE.store(ends[1], Ordering::Relaxed);
    // SAFETY: the handler only calls async-signal-safe functions.
    unsafe { libc::signal(libc::SIGWINCH, on_window_change as *const () as libc::sighandler_t) };
    // SAFETY: the read end is a new descriptor that nothing else owns.
    Some(unsafe { std::fs::File::from_raw_fd(ends[0]) })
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

    #[test]
    fn only_a_known_word_of_a_refusal_goes_on() {
        assert_eq!(known_code(b"{\"error\":\"notPermitted\"}"), "notPermitted");
        assert_eq!(known_code(b"{\"error\":\"appNotRunning\"}"), "appNotRunning");
        for other in [&b"{\"error\":\"rm -rf\"}"[..], b"{\"ok\":1}", b"junk", b""] {
            assert_eq!(known_code(other), "shellUnavailable");
        }
        assert_eq!(refusal_text("notPermitted"), "Full shell is off on that device.");
    }

    /// A writer that records each write.
    #[derive(Clone, Default)]
    struct Wire(Arc<Mutex<Vec<Vec<u8>>>>);

    impl Write for Wire {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().push(bytes.to_vec());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// The keys that the writes carried, in order, and whether every write was one padded input frame.
    fn carried(wire: &Wire) -> (Vec<u8>, bool) {
        let mut keys = Vec::new();
        let mut padded = true;
        for bytes in wire.0.lock().unwrap().iter() {
            padded &= bytes.len() == 3 + terminal::INPUT_PAYLOAD;
            match Frame::read(&mut std::io::Cursor::new(bytes.clone())) {
                Ok(Some(Frame::Keys(bytes))) => keys.extend(bytes),
                Ok(Some(Frame::Resize { .. })) => {}
                _ => padded = false,
            }
        }
        (keys, padded)
    }

    /// Whether a fake key (an empty `Keys` frame) was written after the last real one. It reads what the
    /// wire holds, so it does not depend on when the test looks: the fake keys of a window that already
    /// ended still count.
    fn fake_after_input(wire: &Wire) -> bool {
        let frames: Vec<Frame> = wire.0.lock().unwrap().iter()
            .filter_map(|bytes| Frame::read(&mut std::io::Cursor::new(bytes.clone())).ok().flatten())
            .collect();
        let last_real = frames.iter().rposition(|frame| matches!(frame, Frame::Keys(keys) if !keys.is_empty()));
        last_real.is_some_and(|at| frames[at + 1..].iter().any(|frame| matches!(frame, Frame::Keys(keys) if keys.is_empty())))
    }

    /// Waits for what the relay wrote, however slow the machine is. The bound only turns a hang into a failure.
    fn wait_for(what: &str, done: impl Fn() -> bool) {
        let bound = Instant::now() + crate::test_support::WAIT_BOUND;
        while !done() {
            assert!(Instant::now() < bound, "{what} never came");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_relay_sends_input_to_ssh_only_as_padded_frames_and_whole() {
        let wire = Wire::default();
        let (sender, inputs) = mpsc::channel();
        let written = wire.clone();
        // Keep the chaff window open for the full wait bound so a busy runner cannot skip past it
        // before the first fake key is written; dropping `sender` below ends the relay immediately.
        let relay = thread::spawn(move || pace(inputs, written, Instant::now, || crate::test_support::WAIT_BOUND));
        sender.send(Input::Resize(30, 100)).unwrap();
        for key in [b"l", b"s", b"\r"] {
            sender.send(Input::Keys(key.to_vec())).unwrap();
        }
        let paste = vec![b'p'; terminal::MAX_KEYS * 2 + 3];
        sender.send(Input::Keys(paste.clone())).unwrap();
        let mut expected = b"ls\r".to_vec();
        expected.extend(&paste);
        wait_for("the typed keys", || carried(&wire).0 == expected);
        // Fake keys follow the last real one.
        wait_for("a fake key after the input", || fake_after_input(&wire));
        drop(sender);
        relay.join().unwrap();
        let (keys, padded) = carried(&wire);
        assert_eq!(keys, expected);
        assert!(padded, "every write is one frame of the same size");
    }
}
