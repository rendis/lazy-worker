//! The system SSH client, run with a configuration of our own.
//!
//! Every call passes `-F` with our file, so nothing in `~/.ssh/config` or `/etc/ssh` is read.
//! Only a validated `Destination` and a word from a closed list reach the arguments, and `--`
//! stands before the host.

use super::{destination::Destination, identity::DeviceId, known_hosts, write_temp, Layout};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

const STDOUT_CAP: usize = 1024 * 1024;
const STDERR_CAP: usize = 8 * 1024;
pub const MAX_INPUT: usize = 1024 * 1024;
const SSH: &str = "/usr/bin/ssh";
/// How long a try of one address may take. `ConnectTimeout` ends a silent address before that.
const TRY_TIMEOUT: Duration = Duration::from_secs(10);

/// The algorithms we allow, strongest first. The config holds the ones that the local ssh knows,
/// in this order, because an unknown name breaks the whole file on an older OpenSSH, such as 8.6
/// on macOS 12, which has no ML-KEM.
const KEX: [&str; 5] = [
    "mlkem768x25519-sha256",
    "sntrup761x25519-sha512",
    "sntrup761x25519-sha512@openssh.com",
    "curve25519-sha256",
    "curve25519-sha256@libssh.org",
];
const CIPHERS: [&str; 3] = [
    "chacha20-poly1305@openssh.com",
    "aes256-gcm@openssh.com",
    "aes128-gcm@openssh.com",
];
const MACS: [&str; 2] = ["hmac-sha2-512-etm@openssh.com", "hmac-sha2-256-etm@openssh.com"];
/// Host keys and our own keys are ed25519 only.
const KEYS: [&str; 1] = ["ssh-ed25519"];

/// The algorithm lists of our config: what we allow and the local ssh knows. None is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pins {
    pub kex: Vec<&'static str>,
    pub ciphers: Vec<&'static str>,
    pub macs: Vec<&'static str>,
    pub keys: Vec<&'static str>,
}

/// The names of `allowed` that the output of `ssh -Q` lists, in the order of `allowed`.
fn intersect(allowed: &[&'static str], supported: &str) -> Vec<&'static str> {
    let known: Vec<&str> = supported.lines().map(str::trim).collect();
    allowed
        .iter()
        .copied()
        .filter(|name| known.contains(name))
        .collect()
}

impl Pins {
    /// Builds the lists from the output of `ssh -Q kex`, `cipher`, `mac` and `key`. An empty list
    /// means that this ssh cannot meet our rules, so it is refused.
    fn from_queries(kex: &str, cipher: &str, mac: &str, key: &str) -> Result<Self, &'static str> {
        let pins = Self {
            kex: intersect(&KEX, kex),
            ciphers: intersect(&CIPHERS, cipher),
            macs: intersect(&MACS, mac),
            keys: intersect(&KEYS, key),
        };
        if pins.kex.is_empty()
            || pins.ciphers.is_empty()
            || pins.macs.is_empty()
            || pins.keys.is_empty()
        {
            return Err("sshAlgorithmsUnsupported");
        }
        Ok(pins)
    }
}

/// Asks an ssh binary which algorithms it knows. The answer is kept for each binary, because it
/// changes only when the system updates OpenSSH, and a restart follows that. A failure is not kept.
fn pins_of(program: &str) -> Result<Pins, &'static str> {
    static CACHE: OnceLock<Mutex<HashMap<String, Pins>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Mutex::default);
    if let Some(pins) = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(program)
    {
        return Ok(pins.clone());
    }
    let query = |kind: &str| -> Result<String, &'static str> {
        let mut command = tool(program);
        command.args(["-Q", kind]).stdin(Stdio::null());
        let output = command.output().map_err(|_| "sshFailed")?;
        if !output.status.success() {
            return Err("sshFailed");
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    };
    let pins = Pins::from_queries(
        &query("kex")?,
        &query("cipher")?,
        &query("mac")?,
        &query("key")?,
    )?;
    cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(program.to_owned(), pins.clone());
    Ok(pins)
}

/// The pinned lists of the system ssh, or the code that says why it cannot meet our rules.
pub fn pins() -> Result<Pins, &'static str> {
    pins_of(SSH)
}

/// What the remote side runs. The words are fixed here and never come from the caller's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteCommand {
    Dispatch,
    Pair,
    /// An interactive shell. The target honours it only while the user there has granted it.
    Shell,
    /// One byte stream to a named service of the target, such as a provider server. Its name is the
    /// next argument, from `stream_command` only. The target honours it only while it has granted it.
    Stream,
}

impl RemoteCommand {
    fn word(self) -> &'static str {
        match self {
            Self::Dispatch => "dispatch",
            Self::Pair => "pair",
            Self::Shell => "shell",
            Self::Stream => super::stream::WORD,
        }
    }
}

/// Which key and which connection sharing a config file sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Profile {
    /// The key of this device, with a master connection shared by the calls of one peer.
    Device,
    /// The fixed pairing key alone, and a new connection each time. The key of this device is
    /// never offered to a host that pairing has not yet bound to its device.
    Pairing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Remote(RemoteCommand),
    /// Ask the multiplexing master of the destination to exit.
    ControlExit,
    /// Ask whether the multiplexing master of the destination is alive.
    ControlCheck,
    /// Open a dispatch session that sends nothing, on a connection of its own. It proves the host
    /// key and our key, and it never rides on a master that another address made.
    Try,
    /// Print the settings that would apply, and connect to nothing.
    PrintConfig(Profile),
    /// Open the master of one shell session: it logs in once, through our askpass, and waits in
    /// the background for the terminal that attaches. The app closes it when that terminal ends.
    ShellMaster,
    /// Ask the master of a shell session to exit.
    ShellExit,
    /// Open one master of the streams of a peer (`PoolName`). It logs in once, through our askpass,
    /// and stays in the background while streams ride on it, and for the given seconds after the last.
    StreamMaster(u64),
}

/// How long the master of a shell waits for its terminal, and stays after the shell ends if the
/// app could not close it.
pub const SHELL_MASTER_PERSIST: u64 = 30;

/// The socket name of the master of one shell session: `s` and 31 random hexadecimal characters.
/// It has the length of a device id, which `socket_fits` counts, and is never one, because `s` is
/// not hex. Each session has its own, so closing one never cuts another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellName(String);

impl ShellName {
    pub fn random() -> Result<Self, &'static str> {
        let id = super::identity::random_id()?;
        Ok(Self(format!("s{}", &id.as_str()[1..])))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The socket name of one master of the streams of a peer: `m`, the slot, and the 16 bytes of the
/// device id in lowercase base32. It is shorter than a device id, which `socket_fits` counts, and is
/// never one, nor a `ShellName`, because base32 has letters past `f` and the name starts with `m`.
/// The id is kept whole, so two peers never share a master, whatever ids they have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoolName(String);

impl PoolName {
    /// The alphabet of RFC 4648 base32, in lowercase, because macOS folders ignore case.
    const ALPHABET: &'static [u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

    pub fn new(peer: &DeviceId, slot: usize) -> Result<Self, &'static str> {
        if slot > 9 {
            return Err("streamUnavailable");
        }
        let hex = peer.as_str().as_bytes();
        let bytes: Vec<u8> = hex
            .chunks(2)
            .map(|pair| std::str::from_utf8(pair).ok().and_then(|pair| u8::from_str_radix(pair, 16).ok()))
            .collect::<Option<_>>()
            .ok_or("streamUnavailable")?;
        let mut name = format!("m{slot}");
        let (mut buffer, mut bits) = (0u32, 0u32);
        for byte in bytes {
            buffer = (buffer << 8) | u32::from(byte);
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                name.push(char::from(Self::ALPHABET[((buffer >> bits) & 31) as usize]));
            }
        }
        if bits > 0 {
            name.push(char::from(Self::ALPHABET[((buffer << (5 - bits)) & 31) as usize]));
        }
        Ok(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Mode {
    fn profile(self) -> Profile {
        match self {
            Self::Remote(RemoteCommand::Pair) => Profile::Pairing,
            Self::PrintConfig(profile) => profile,
            Self::Remote(RemoteCommand::Dispatch | RemoteCommand::Shell | RemoteCommand::Stream)
            | Self::ControlExit
            | Self::ControlCheck
            | Self::ShellMaster
            | Self::ShellExit
            | Self::StreamMaster(_)
            | Self::Try => Profile::Device,
        }
    }
}

/// One option of our config file.
struct Opt {
    name: &'static str,
    value: String,
    /// Dropping it would weaken the rules, so a client without it is refused.
    required: bool,
}

fn opt(name: &'static str, value: &str, required: bool) -> Opt {
    Opt {
        name,
        value: value.to_owned(),
        required,
    }
}

/// Quotes a path for the config file. A literal `%` is doubled because ssh expands `%` tokens.
/// A path that could end the quote, start an expansion, or break the line is refused.
fn quote(path: &Path, suffix: &str) -> Result<String, &'static str> {
    let text = path.to_str().ok_or("configPathInvalid")?;
    let bad = |c: char| c.is_control() || matches!(c, '"' | '\\' | '$');
    if !path.is_absolute() || text.chars().any(bad) {
        return Err("configPathInvalid");
    }
    Ok(format!("\"{}{suffix}\"", text.replace('%', "%%")))
}

fn options(layout: &Layout, profile: Profile, pins: &Pins) -> Result<Vec<Opt>, &'static str> {
    let identity = match profile {
        Profile::Device => layout.private_key(),
        Profile::Pairing => layout.pairing_key_file(),
    };
    let mut list = vec![
        // Nothing asks. Only a call that may log in with the encrypted device key turns batch mode
        // off on its own command line, so ssh asks the askpass of this app for the passphrase.
        opt("BatchMode", "yes", true),
        opt("StrictHostKeyChecking", "yes", true),
        Opt {
            name: "UserKnownHostsFile",
            value: quote(&layout.known_hosts_file(), "")?,
            required: true,
        },
        opt("GlobalKnownHostsFile", "/dev/null", true),
        opt("UpdateHostKeys", "no", false),
        opt("CheckHostIP", "no", false),
        opt("HashKnownHosts", "no", false),
        Opt {
            name: "IdentityFile",
            value: quote(&identity, "")?,
            required: true,
        },
        opt("IdentitiesOnly", "yes", true),
        opt("IdentityAgent", "none", false),
        opt("AddKeysToAgent", "no", false),
        opt("UseKeychain", "no", false),
        opt("PubkeyAuthentication", "yes", true),
        opt("PasswordAuthentication", "no", true),
        opt("KbdInteractiveAuthentication", "no", false),
        // The name that OpenSSH before 8.7 knows. It is an alias of the one above after that.
        opt("ChallengeResponseAuthentication", "no", false),
        opt("PreferredAuthentications", "publickey", true),
        opt("KexAlgorithms", &pins.kex.join(","), true),
        opt("Ciphers", &pins.ciphers.join(","), true),
        opt("MACs", &pins.macs.join(","), true),
        opt("HostKeyAlgorithms", &pins.keys.join(","), true),
        opt("PubkeyAcceptedAlgorithms", &pins.keys.join(","), true),
        opt("ForwardAgent", "no", true),
        opt("ForwardX11", "no", true),
        opt("ClearAllForwardings", "yes", true),
        opt("PermitLocalCommand", "no", true),
        opt("ProxyCommand", "none", true),
        opt("Tunnel", "no", false),
        opt("RequestTTY", "no", false),
        // A Bonjour name also resolves to an IPv6 link-local address (`fe80::…%en0`). sshd cannot match such a
        // scoped address against the `from=` list of our authorized_keys lines, so it refuses the key. Checked
        // against OpenSSH 8.6 on macOS 12: the same key gets in over IPv4 and is refused over link-local.
        opt("AddressFamily", "inet", true),
        opt("ConnectTimeout", "5", false),
        opt("ServerAliveInterval", "15", false),
        opt("ServerAliveCountMax", "2", false),
    ];
    match (profile, layout.control_dir()) {
        (Profile::Device, Some(directory)) => {
            // The socket path is passed per call, named by the peer. See `build`.
            quote(directory, "")?;
            list.push(opt("ControlMaster", "auto", false));
            list.push(opt("ControlPersist", "60", false));
        }
        _ => list.push(opt("ControlMaster", "no", true)),
    }
    list.push(opt("LogLevel", "ERROR", false));
    list.push(opt("VisualHostKey", "no", false));
    Ok(list)
}

/// The text of the config file, without the options named in `dropped` (lowercase).
fn render_config(
    layout: &Layout,
    profile: Profile,
    pins: &Pins,
    dropped: &[String],
) -> Result<String, &'static str> {
    let mut text = String::from("# Written by Lazy Worker. Changes are replaced.\nHost *\n");
    for option in options(layout, profile, pins)? {
        if !dropped
            .iter()
            .any(|name| name.eq_ignore_ascii_case(option.name))
        {
            text.push_str(&format!("    {} {}\n", option.name, option.value));
        }
    }
    Ok(text)
}

/// The names of the options that ssh reports as unknown or unsupported, in lowercase.
fn rejected_options(stderr: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in stderr.lines() {
        let name = if let Some((_, rest)) = line.split_once("Bad configuration option: ") {
            rest.split_whitespace().next()
        } else if let Some((_, rest)) = line.split_once("Unsupported option \"") {
            rest.split('"').next()
        } else {
            None
        };
        if let Some(name) = name {
            names.push(name.to_ascii_lowercase());
        }
    }
    names
}

/// Writes our config file. The local ssh checks it first (`ssh -G`), and an option that it does
/// not know is left out. Returns the names that were left out, in lowercase. A missing option
/// that guards the rules is an error instead.
pub fn write_config(layout: &Layout) -> Result<Vec<String>, &'static str> {
    write_profile(layout, Profile::Device)
}

/// Writes the config file of a pairing. It offers the pairing key only.
pub fn write_pairing_config(layout: &Layout) -> Result<Vec<String>, &'static str> {
    write_profile(layout, Profile::Pairing)
}

fn write_profile(layout: &Layout, profile: Profile) -> Result<Vec<String>, &'static str> {
    let pins = pins()?;
    let mut dropped: Vec<String> = Vec::new();
    let path = match profile {
        Profile::Device => layout.config_file(),
        Profile::Pairing => layout.pairing_config_file(),
    };
    for _ in 0..32 {
        let temp = write_temp(&path, render_config(layout, profile, &pins, &dropped)?.as_bytes())?;
        let stderr = match probe(layout, profile, &temp) {
            Ok(stderr) => stderr,
            Err(code) => {
                let _ = fs::remove_file(&temp);
                return Err(code);
            }
        };
        let rejected = rejected_options(&stderr);
        if rejected.is_empty() {
            return match fs::rename(&temp, &path) {
                Ok(()) => Ok(dropped),
                Err(_) => {
                    let _ = fs::remove_file(&temp);
                    Err("remoteIo")
                }
            };
        }
        let _ = fs::remove_file(&temp);
        let known = options(layout, profile, &pins)?;
        for name in rejected {
            let Some(option) = known
                .iter()
                .find(|option| option.name.eq_ignore_ascii_case(&name))
            else {
                return Err("sshConfigInvalid");
            };
            if option.required {
                return Err("sshConfigUnsupported");
            }
            if !dropped.contains(&name) {
                dropped.push(name);
            }
        }
    }
    Err("sshConfigInvalid")
}

/// Runs `ssh -G` on a candidate file. Gives its error text, or a code when ssh cannot be run or
/// fails for a reason other than an unknown option.
fn probe(layout: &Layout, profile: Profile, candidate: &Path) -> Result<String, &'static str> {
    let peer = DeviceId::parse(&"0".repeat(32))?;
    let destination = Destination::new("probe", "example.invalid", None)?;
    // The same arguments as a real call, with the candidate in place of our config file.
    let mut args: Vec<_> = build(layout, &destination, &peer, Mode::PrintConfig(profile))?
        .get_args()
        .map(ToOwned::to_owned)
        .collect();
    args[1] = candidate.as_os_str().to_owned();
    let mut command = tool(SSH);
    command.args(args);
    let done = execute(command, &[], Duration::from_secs(5))?;
    if done.timed_out {
        return Err("sshTimeout");
    }
    if !done.success && rejected_options(&done.stderr).is_empty() {
        return Err("sshConfigInvalid");
    }
    Ok(done.stderr)
}

/// A command for a system tool: fixed path, an environment of `PATH` and `HOME` only, and
/// piped streams.
pub(super) fn tool(program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(home) = std::env::var_os("HOME") {
        command.env("HOME", home);
    }
    command
}

/// True for a multicast DNS name: a host that ends in `.local`, with or without the final dot.
pub(super) fn is_local_name(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    host.ends_with(".local") || host.ends_with(".local.")
}

fn build(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
    mode: Mode,
) -> Result<Command, &'static str> {
    build_in(layout, destination, peer, mode, None)
}

/// `build`, with the socket of another master: that of one shell session for the shell modes,
/// which need one, or one master of the streams of the peer (`PoolName`), which a stream rides on.
fn build_in(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
    mode: Mode,
    socket: Option<&str>,
) -> Result<Command, &'static str> {
    let profile = mode.profile();
    let mut command = tool(SSH);
    // The calls that may log in with the device key. Every other call reuses a master or connects
    // to nothing, so it stays in batch mode and gets no askpass.
    let logs_in = matches!(
        mode,
        Mode::Remote(RemoteCommand::Dispatch | RemoteCommand::Stream) | Mode::Try | Mode::ShellMaster | Mode::StreamMaster(_)
    );
    if logs_in {
        super::askpass::configure(&mut command, &layout.socket_file());
    }
    command
        .arg("-F")
        .arg(match profile {
            Profile::Device => layout.config_file(),
            Profile::Pairing => layout.pairing_config_file(),
        })
        .arg("-o")
        .arg(format!("HostKeyAlias={}", known_hosts::alias(peer)));
    // A `.local` name often resolves to an IPv6 link-local address first. The `from=` of the key on the
    // other device never matches that address, so these names connect over IPv4 only.
    if is_local_name(destination.host()) {
        command.arg("-o").arg("AddressFamily=inet");
    }
    // One socket per peer, so a live master never carries a request meant for another device
    // that took over the address. The name is the validated id, with no `%` token in it. A
    // pairing shares no connection.
    // A shell never shares the master of the other requests. The line of the key is checked when a
    // connection is made, so a shared one could carry a terminal that a grant no longer allows. It
    // has a master of its own, opened by the app right before the terminal starts (`open_shell_master`),
    // because the terminal is not the app and gets no passphrase.
    // A try has a connection of its own too, so a live master never answers for another address.
    // A stream never shares the master of the other requests either. One connection carries only a
    // few sessions (`MaxSessions` of sshd, 10 by default), so the streams of a peer have masters of
    // their own, which `stream::SshStreams` opens and fills. Without a socket a stream connects alone.
    let own_connection = matches!(mode, Mode::Try);
    let shell_mode = matches!(
        mode,
        Mode::Remote(RemoteCommand::Shell) | Mode::ShellMaster | Mode::ShellExit
    );
    let pool_mode = matches!(mode, Mode::Remote(RemoteCommand::Stream) | Mode::StreamMaster(_));
    let name = match (shell_mode, pool_mode, socket) {
        (true, _, Some(shell)) => Some(shell.to_owned()),
        (true, _, None) => return Err("shellUnavailable"),
        (false, true, socket) => socket.map(str::to_owned),
        (false, false, socket) => Some(socket.unwrap_or(peer.as_str()).to_owned()),
    };
    if matches!(mode, Mode::StreamMaster(_)) && name.is_none() {
        return Err("streamUnavailable");
    }
    if let (Profile::Device, Some(directory), false, Some(name)) =
        (profile, layout.control_dir(), own_connection, name)
    {
        command.arg("-o").arg(format!("ControlPath={}", quote(directory, &format!("/{name}"))?));
    }
    if logs_in {
        command.args(["-o", "BatchMode=no"]);
    }
    match mode {
        Mode::Remote(RemoteCommand::Shell) => {
            // The terminal rides on the master of the shell and never reads the key: without a
            // master, batch mode makes it fail at once instead of asking for a passphrase.
            command.args(["-o", "ControlMaster=no", "-t", "-o", "RequestTTY=force"]);
        }
        Mode::ShellMaster => {
            command
                .args(["-o", "ControlMaster=yes", "-o"])
                .arg(format!("ControlPersist={SHELL_MASTER_PERSIST}"))
                .arg("-N");
        }
        Mode::ShellExit => {
            command.args(["-O", "exit"]);
        }
        Mode::StreamMaster(persist) => {
            command
                .args(["-o", "ControlMaster=yes", "-o"])
                .arg(format!("ControlPersist={persist}"))
                .arg("-N");
        }
        Mode::Remote(RemoteCommand::Stream) => {
            // It rides on the master that the app opened for it and never becomes one. A master
            // that is gone makes it connect alone. The stream carries any bytes, and no tilde in
            // them is an escape of ssh.
            command.args(["-o", "ControlMaster=no", "-o", "EscapeChar=none"]);
        }
        Mode::Remote(_) => {}
        Mode::ControlExit => {
            command.args(["-O", "exit"]);
        }
        Mode::ControlCheck => {
            command.args(["-O", "check"]);
        }
        Mode::Try => {
            command.args(["-o", "ControlMaster=no"]);
        }
        Mode::PrintConfig(_) => {
            command.arg("-G");
        }
    }
    command
        .arg("-l")
        .arg(destination.user())
        .arg("-p")
        .arg(destination.port().to_string())
        .arg("--")
        .arg(destination.host());
    match mode {
        Mode::Remote(remote) => {
            command.arg(remote.word());
        }
        Mode::Try => {
            command.arg(RemoteCommand::Dispatch.word());
        }
        Mode::ControlExit
        | Mode::ControlCheck
        | Mode::PrintConfig(_)
        | Mode::ShellMaster
        | Mode::ShellExit
        | Mode::StreamMaster(_) => {}
    }
    Ok(command)
}

/// True while a multiplexing master for this peer is alive. It sends nothing over the network.
pub fn master_alive(layout: &Layout, destination: &Destination, peer: &DeviceId) -> bool {
    if layout.control_dir().is_none() {
        return false;
    }
    build(layout, destination, peer, Mode::ControlCheck)
        .and_then(|command| execute(command, &[], Duration::from_secs(5)))
        .is_ok_and(|done| done.success)
}

/// Opens the master of one shell session, which a terminal then attaches to. The app starts it,
/// so it is the only ssh that gets the passphrase. It logs in after the grant, so its line allows a
/// terminal. The socket is checked to be ours before anyone uses it.
pub fn open_shell_master(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
    shell: &ShellName,
) -> Result<(), &'static str> {
    let directory = layout.control_dir().ok_or("shellUnavailable")?;
    check_private_dir(directory)?;
    let done = execute(build_in(layout, destination, peer, Mode::ShellMaster, Some(shell.as_str()))?, &[], Duration::from_secs(20))?;
    if done.timed_out {
        return Err("sshTimeout");
    }
    if !done.success {
        return Err(classify_stderr(&done.stderr));
    }
    check_own_socket(&directory.join(shell.as_str()))
}

/// Closes the master of one shell session. Succeeds when it is gone already.
pub fn close_shell_master(layout: &Layout, destination: &Destination, peer: &DeviceId, shell: &ShellName) {
    if let Ok(command) = build_in(layout, destination, peer, Mode::ShellExit, Some(shell.as_str())) {
        let _ = execute(command, &[], Duration::from_secs(5));
    }
}

/// True while the master of streams `pool` of this peer is alive. It sends nothing over the network.
pub fn pool_master_alive(layout: &Layout, destination: &Destination, peer: &DeviceId, pool: &PoolName) -> bool {
    layout.control_dir().is_some()
        && build_in(layout, destination, peer, Mode::ControlCheck, Some(pool.as_str()))
            .and_then(|command| execute(command, &[], Duration::from_secs(5)))
            .is_ok_and(|done| done.success)
}

/// Opens the master of streams `pool` of this peer, which stays `persist` seconds after its last
/// stream. The app starts it, so it gets the passphrase. The socket is checked to be ours before a
/// stream uses it.
pub fn open_stream_master(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
    pool: &PoolName,
    persist: u64,
) -> Result<(), &'static str> {
    let directory = layout.control_dir().ok_or("streamUnavailable")?;
    check_private_dir(directory).map_err(|_| "streamUnavailable")?;
    let command = build_in(layout, destination, peer, Mode::StreamMaster(persist), Some(pool.as_str()))?;
    let done = execute(command, &[], Duration::from_secs(20))?;
    if done.timed_out {
        return Err("sshTimeout");
    }
    if !done.success {
        return Err(classify_stderr(&done.stderr));
    }
    check_own_socket(&directory.join(pool.as_str())).map_err(|_| "streamUnavailable")
}

/// Closes every master of the streams of a peer, for example when its device is removed.
pub fn stop_stream_masters(layout: &Layout, destination: &Destination, peer: &DeviceId, slots: usize) {
    if layout.control_dir().is_none() {
        return;
    }
    for slot in 0..slots {
        let Ok(pool) = PoolName::new(peer, slot) else { continue };
        if let Ok(command) = build_in(layout, destination, peer, Mode::ControlExit, Some(pool.as_str())) {
            let _ = execute(command, &[], Duration::from_secs(5));
        }
    }
}

/// The directory of the masters: ours, a directory, and closed to group and others.
fn check_private_dir(directory: &Path) -> Result<(), &'static str> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(directory).map_err(|_| "shellUnavailable")?;
    let ours = meta.is_dir() && meta.uid() == super::our_uid() && meta.mode() & 0o077 == 0;
    ours.then_some(()).ok_or("shellUnavailable")
}

/// A socket that we own and that is not a link.
fn check_own_socket(path: &Path) -> Result<(), &'static str> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let meta = std::fs::symlink_metadata(path).map_err(|_| "shellUnavailable")?;
    let ours = meta.file_type().is_socket() && meta.uid() == super::our_uid();
    ours.then_some(()).ok_or("shellUnavailable")
}

/// Tries one address of a peer: a dispatch session that sends nothing, on a connection of its own.
/// A host whose key is not the pinned one fails in the key exchange, before our key is offered.
/// `Ok` means that the pinned host key matched and our key got in. The helper there may still
/// say that its app is not running, which is a working link all the same.
pub fn try_address(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
) -> Result<(), &'static str> {
    let done = execute(build(layout, destination, peer, Mode::Try)?, &[], TRY_TIMEOUT)?;
    if done.timed_out {
        return Err("sshTimeout");
    }
    // 255 is ssh itself failing. Any other code comes from the helper, after both keys passed.
    match done.code {
        Some(255) => Err(classify_stderr(&done.stderr)),
        Some(_) => Ok(()),
        None => Err("sshFailed"),
    }
}

/// The command that runs one remote word on the destination. Data travels on stdin. A stream
/// needs its name, so it has `stream_command`.
pub fn command(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
    remote: RemoteCommand,
) -> Result<Command, &'static str> {
    if remote == RemoteCommand::Stream {
        return Err("commandNotAllowed");
    }
    build(layout, destination, peer, Mode::Remote(remote))
}

/// The command that opens one byte stream to a named service of the destination, over the master
/// of streams `pool` of the peer: `stream <name>`, where the name comes from a validated
/// `StreamName` only. Without a pool it connects alone.
pub fn stream_command(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
    name: &super::stream::StreamName,
    pool: Option<&PoolName>,
) -> Result<Command, &'static str> {
    let mut command = build_in(layout, destination, peer, Mode::Remote(RemoteCommand::Stream), pool.map(PoolName::as_str))?;
    command.arg(name.argument());
    Ok(command)
}

/// The command that opens an interactive shell on the destination, with a terminal, over the
/// master of its own session. It never reads the key: batch mode makes it fail at once without
/// that master.
pub fn shell_command(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
    shell: &ShellName,
) -> Result<Command, &'static str> {
    build_in(layout, destination, peer, Mode::Remote(RemoteCommand::Shell), Some(shell.as_str()))
}

/// Closes the multiplexing master of a destination, for example when its device is removed.
/// Succeeds when there is none.
pub fn stop_master(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
) -> Result<(), &'static str> {
    let done = execute(
        build(layout, destination, peer, Mode::ControlExit)?,
        &[],
        Duration::from_secs(5),
    )?;
    if done.timed_out {
        return Err("sshTimeout");
    }
    if done.success || done.stderr.contains("Control socket") {
        return Ok(());
    }
    Err("sshFailed")
}

pub(super) struct Completed {
    pub success: bool,
    #[cfg_attr(not(test), allow(dead_code))] // Read by `run`.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub timed_out: bool,
    #[cfg_attr(not(test), allow(dead_code))] // Read by `run`.
    pub truncated: bool,
}

/// Collects a stream in a thread. `done` fires at the end of the stream.
struct Capture {
    data: Arc<Mutex<Vec<u8>>>,
    over: Arc<AtomicBool>,
    done: mpsc::Receiver<()>,
}

fn capture(mut stream: impl Read + Send + 'static, cap: usize, stop_when_over: bool) -> Capture {
    let data = Arc::new(Mutex::new(Vec::new()));
    let over = Arc::new(AtomicBool::new(false));
    let (sender, done) = mpsc::channel();
    let (shared, flag) = (Arc::clone(&data), Arc::clone(&over));
    thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        while let Ok(read) = stream.read(&mut chunk) {
            if read == 0 {
                break;
            }
            let Ok(mut buffer) = shared.lock() else { break };
            let room = cap.saturating_sub(buffer.len());
            buffer.extend_from_slice(&chunk[..read.min(room)]);
            if read > room {
                flag.store(true, Ordering::Release);
                if stop_when_over {
                    break;
                }
            }
        }
        let _ = sender.send(());
    });
    Capture { data, over, done }
}

/// Runs the command with `input` on stdin. Output is capped, and the process is killed after
/// `timeout` or when stdout passes its cap.
pub(super) fn execute(
    mut command: Command,
    input: &[u8],
    timeout: Duration,
) -> Result<Completed, &'static str> {
    if input.len() > MAX_INPUT {
        return Err("sshInputTooLarge");
    }
    let mut child = command.spawn().map_err(|_| "sshFailed")?;
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_vec();
        // A thread writes, so a child that does not read cannot block us.
        thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let stdout = capture(child.stdout.take().ok_or("sshFailed")?, STDOUT_CAP, true);
    let stderr = capture(child.stderr.take().ok_or("sshFailed")?, STDERR_CAP, false);
    let start = Instant::now();
    let (mut timed_out, mut truncated) = (false, false);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(_) => {
                let _ = child.kill();
                return Err("sshFailed");
            }
        }
        truncated = stdout.over.load(Ordering::Acquire);
        timed_out = start.elapsed() >= timeout;
        if truncated || timed_out {
            let _ = child.kill();
            break child.wait().map_err(|_| "sshFailed")?;
        }
        thread::sleep(Duration::from_millis(10));
    };
    // A background master may hold the pipes for a moment, so the wait for their end is short.
    let _ = stdout.done.recv_timeout(Duration::from_secs(2));
    let _ = stderr.done.recv_timeout(Duration::from_secs(2));
    let take = |capture: &Capture| {
        capture
            .data
            .lock()
            .map(|data| data.clone())
            .unwrap_or_default()
    };
    let truncated = truncated || stdout.over.load(Ordering::Acquire);
    Ok(Completed {
        success: status.success() && !timed_out && !truncated,
        code: status.code(),
        stdout: take(&stdout),
        stderr: String::from_utf8_lossy(&take(&stderr)).into_owned(),
        timed_out,
        truncated,
    })
}

/// Runs a command built by this module and returns its stdout. The error is a code only. The
/// text of stderr is never passed on.
#[cfg_attr(not(test), allow(dead_code))] // Only tests run a one-shot call. Sessions go through `client`.
pub fn run(command: Command, input: &[u8], timeout: Duration) -> Result<Vec<u8>, &'static str> {
    let done = execute(command, input, timeout)?;
    if done.timed_out {
        return Err("sshTimeout");
    }
    if done.truncated {
        return Err("sshOutputTooLarge");
    }
    if done.success {
        return Ok(done.stdout);
    }
    // 255 is ssh itself failing. Any other code is the remote program, whose text we do not read.
    Err(match done.code {
        Some(255) => classify_stderr(&done.stderr),
        _ => "sshFailed",
    })
}

/// Maps the error text of OpenSSH to a code.
pub fn classify_stderr(stderr: &str) -> &'static str {
    let text = stderr.to_ascii_lowercase();
    let has = |needle: &str| text.contains(needle);
    if has("host key is known") {
        "sshHostKeyUnknown"
    } else if has("host identification has changed")
        || has("host key verification failed")
        || has("offending")
    {
        "sshHostKeyChanged"
    } else if has("session open refused") || has("administratively prohibited") {
        // The master is full: the server takes no more sessions on that connection (`MaxSessions`).
        "sshSessionRefused"
    } else if has("unable to negotiate") {
        // The other server offers none of our pinned algorithms.
        "sshAlgorithmsUnsupported"
    } else if has("permission denied") {
        "sshDenied"
    } else if has("timed out") {
        "sshTimeout"
    } else if has("connection refused")
        || has("no route to host")
        || has("could not resolve")
        || has("network is unreachable")
        || has("host is down")
        || has("connection closed")
        || has("connection reset")
    {
        "sshUnreachable"
    } else {
        "sshFailed"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::{ensure_private_dir, testing::scratch};
    use std::{ffi::OsStr, path::PathBuf};

    fn peer() -> DeviceId {
        DeviceId::parse(&"ab".repeat(16)).unwrap()
    }

    fn shell_name() -> ShellName {
        ShellName(format!("s{}", "c".repeat(31)))
    }

    fn layout_at(remote: &str, control: Option<&str>) -> Layout {
        Layout::for_paths(PathBuf::from(remote), control.map(PathBuf::from))
    }

    /// `ssh -Q kex`, `cipher`, `mac` and `key` of OpenSSH_10.3p1 on macOS 26.6, captured.
    const Q10_KEX: &str = "diffie-hellman-group1-sha1\ndiffie-hellman-group14-sha1\ndiffie-hellman-group14-sha256\ndiffie-hellman-group16-sha512\ndiffie-hellman-group18-sha512\ndiffie-hellman-group-exchange-sha1\ndiffie-hellman-group-exchange-sha256\necdh-sha2-nistp256\necdh-sha2-nistp384\necdh-sha2-nistp521\ncurve25519-sha256\ncurve25519-sha256@libssh.org\nsntrup761x25519-sha512\nsntrup761x25519-sha512@openssh.com\nmlkem768x25519-sha256\n";
    const Q10_CIPHER: &str = "3des-cbc\naes128-cbc\naes192-cbc\naes256-cbc\naes128-ctr\naes192-ctr\naes256-ctr\naes128-gcm@openssh.com\naes256-gcm@openssh.com\nchacha20-poly1305@openssh.com\n";
    const Q10_MAC: &str = "hmac-sha1\nhmac-sha1-96\nhmac-sha2-256\nhmac-sha2-512\nhmac-md5\nhmac-md5-96\numac-64@openssh.com\numac-128@openssh.com\nhmac-sha1-etm@openssh.com\nhmac-sha1-96-etm@openssh.com\nhmac-sha2-256-etm@openssh.com\nhmac-sha2-512-etm@openssh.com\nhmac-md5-etm@openssh.com\nhmac-md5-96-etm@openssh.com\numac-64-etm@openssh.com\numac-128-etm@openssh.com\n";
    const Q10_KEY: &str = "ssh-ed25519\nssh-ed25519-cert-v01@openssh.com\nsk-ssh-ed25519@openssh.com\nsk-ssh-ed25519-cert-v01@openssh.com\necdsa-sha2-nistp256\necdsa-sha2-nistp256-cert-v01@openssh.com\necdsa-sha2-nistp384\necdsa-sha2-nistp384-cert-v01@openssh.com\necdsa-sha2-nistp521\necdsa-sha2-nistp521-cert-v01@openssh.com\nsk-ecdsa-sha2-nistp256@openssh.com\nsk-ecdsa-sha2-nistp256-cert-v01@openssh.com\nssh-rsa\nssh-rsa-cert-v01@openssh.com\n";
    /// The same lists of OpenSSH_8.6p1, the version of macOS 12. They come from the algorithm
    /// tables of the 8.6p1 source (`kex.c`, `cipher.c`, `mac.c`, `sshkey.c`), not from a Monterey
    /// machine. It has no ML-KEM and only the `@openssh.com` name of sntrup761.
    const Q86_KEX: &str = "diffie-hellman-group1-sha1\ndiffie-hellman-group14-sha1\ndiffie-hellman-group14-sha256\ndiffie-hellman-group16-sha512\ndiffie-hellman-group18-sha512\ndiffie-hellman-group-exchange-sha1\ndiffie-hellman-group-exchange-sha256\necdh-sha2-nistp256\necdh-sha2-nistp384\necdh-sha2-nistp521\ncurve25519-sha256\ncurve25519-sha256@libssh.org\nsntrup761x25519-sha512@openssh.com\n";
    const Q86_CIPHER: &str = Q10_CIPHER;
    const Q86_MAC: &str = Q10_MAC;
    const Q86_KEY: &str = "ssh-ed25519\nssh-ed25519-cert-v01@openssh.com\nsk-ssh-ed25519@openssh.com\nsk-ssh-ed25519-cert-v01@openssh.com\necdsa-sha2-nistp256\necdsa-sha2-nistp256-cert-v01@openssh.com\necdsa-sha2-nistp384\necdsa-sha2-nistp384-cert-v01@openssh.com\necdsa-sha2-nistp521\necdsa-sha2-nistp521-cert-v01@openssh.com\nsk-ecdsa-sha2-nistp256@openssh.com\nsk-ecdsa-sha2-nistp256-cert-v01@openssh.com\nssh-dss\nssh-dss-cert-v01@openssh.com\nssh-rsa\nssh-rsa-cert-v01@openssh.com\n";

    fn modern() -> Pins {
        Pins::from_queries(Q10_KEX, Q10_CIPHER, Q10_MAC, Q10_KEY).unwrap()
    }

    #[test]
    fn the_pins_follow_what_each_openssh_knows_strongest_first() {
        let ten = modern();
        assert_eq!(ten.kex, KEX);
        assert_eq!(ten.ciphers, CIPHERS);
        assert_eq!(ten.macs, MACS);
        assert_eq!(ten.keys, ["ssh-ed25519"]);
        let monterey = Pins::from_queries(Q86_KEX, Q86_CIPHER, Q86_MAC, Q86_KEY).unwrap();
        assert_eq!(
            monterey.kex,
            ["sntrup761x25519-sha512@openssh.com", "curve25519-sha256", "curve25519-sha256@libssh.org"]
        );
        assert_eq!(monterey.ciphers, CIPHERS);
        assert_eq!(monterey.macs, MACS);
        assert_eq!(monterey.keys, ["ssh-ed25519"]);
        // A name must match a whole line: a longer name that starts the same does not count.
        assert!(intersect(&KEYS, "ssh-ed25519-cert-v01@openssh.com\n").is_empty());
    }

    #[test]
    fn an_ssh_without_one_of_our_algorithms_is_refused() {
        let weak_kex = "diffie-hellman-group14-sha256\necdh-sha2-nistp256\n";
        let weak_cipher = "aes128-ctr\naes256-cbc\n";
        let weak_mac = "hmac-sha2-256\nhmac-sha1\n";
        let rsa_only = "ssh-rsa\necdsa-sha2-nistp256\n";
        for (kex, cipher, mac, key) in [
            (weak_kex, Q10_CIPHER, Q10_MAC, Q10_KEY),
            (Q10_KEX, weak_cipher, Q10_MAC, Q10_KEY),
            (Q10_KEX, Q10_CIPHER, weak_mac, Q10_KEY),
            (Q10_KEX, Q10_CIPHER, Q10_MAC, rsa_only),
            ("", "", "", ""),
        ] {
            assert_eq!(
                Pins::from_queries(kex, cipher, mac, key),
                Err("sshAlgorithmsUnsupported")
            );
        }
    }

    #[test]
    fn both_profiles_require_the_pinned_algorithms() {
        let layout = layout_at("/r", Some("/tmp/lw-501"));
        let monterey = Pins::from_queries(Q86_KEX, Q86_CIPHER, Q86_MAC, Q86_KEY).unwrap();
        for profile in [Profile::Device, Profile::Pairing] {
            let text = render_config(&layout, profile, &monterey, &[]).unwrap();
            for line in [
                "    KexAlgorithms sntrup761x25519-sha512@openssh.com,curve25519-sha256,curve25519-sha256@libssh.org\n",
                "    Ciphers chacha20-poly1305@openssh.com,aes256-gcm@openssh.com,aes128-gcm@openssh.com\n",
                "    MACs hmac-sha2-512-etm@openssh.com,hmac-sha2-256-etm@openssh.com\n",
                "    HostKeyAlgorithms ssh-ed25519\n",
                "    PubkeyAcceptedAlgorithms ssh-ed25519\n",
            ] {
                assert!(text.contains(line), "{profile:?} {line}");
            }
            for name in ["KexAlgorithms", "Ciphers", "MACs", "HostKeyAlgorithms", "PubkeyAcceptedAlgorithms"] {
                let option = options(&layout, profile, &monterey)
                    .unwrap()
                    .into_iter()
                    .find(|option| option.name == name)
                    .unwrap();
                assert!(option.required, "{name} must fail closed");
            }
        }
    }

    #[test]
    fn the_system_ssh_gives_pins_and_keeps_them() {
        if !Path::new(SSH).exists() {
            return;
        }
        let first = pins().unwrap();
        assert!(first.kex.contains(&"curve25519-sha256"), "{first:?}");
        assert_eq!(first.keys, ["ssh-ed25519"]);
        assert_eq!(pins().unwrap(), first);
        // A program that cannot be run gives an error, which is not kept.
        assert_eq!(pins_of("/nonexistent/ssh"), Err("sshFailed"));
        assert_eq!(pins_of("/nonexistent/ssh"), Err("sshFailed"));
    }

    #[test]
    fn a_try_and_a_master_check_have_their_own_arguments() {
        let layout = layout_at("/r s", Some("/tmp/lw-501"));
        let destination = Destination::parse("me@studio.local").unwrap();
        let args = |mode| -> Vec<String> {
            build(&layout, &destination, &peer(), mode)
                .unwrap()
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect()
        };
        let tried = args(Mode::Try);
        // Its own connection: no socket path, no master, and the dispatch word.
        assert!(!tried.iter().any(|arg| arg.starts_with("ControlPath")), "{tried:?}");
        assert!(tried.windows(2).any(|pair| pair == ["-o", "ControlMaster=no"]));
        assert_eq!(tried.last().map(String::as_str), Some("dispatch"));
        assert!(tried.windows(2).any(|pair| pair == ["--", "studio.local"]));
        let checked = args(Mode::ControlCheck);
        assert!(checked.iter().any(|arg| arg.starts_with("ControlPath=")));
        assert!(checked.windows(2).any(|pair| pair == ["-O", "check"]));
        assert_eq!(checked.last().map(String::as_str), Some("studio.local"));
    }

    #[test]
    fn a_pool_name_keeps_the_whole_id_and_is_never_an_id_or_a_shell() {
        let a = DeviceId::parse(&"ab".repeat(16)).unwrap();
        let b = DeviceId::parse(&format!("{}ac", "ab".repeat(15))).unwrap();
        let name = PoolName::new(&a, 0).unwrap();
        assert_eq!(name.as_str().len(), 28);
        assert!(name.as_str().starts_with("m0"));
        assert!(name.as_str().bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()));
        assert!(DeviceId::parse(name.as_str()).is_err());
        let mut seen = std::collections::HashSet::new();
        for id in [&a, &b] {
            for slot in 0..10 {
                assert!(seen.insert(PoolName::new(id, slot).unwrap().0), "{slot}");
            }
        }
        assert_eq!(PoolName::new(&a, 10).err(), Some("streamUnavailable"));
        // RFC 4648 base32 of sixteen 0xab bytes, in lowercase and without padding.
        assert_eq!(&name.as_str()[2..], "vov2xk5lvov2xk5lvov2xk5lvm");
    }

    #[test]
    fn config_quotes_paths_and_escapes_percent() {
        let layout = layout_at(
            "/Users/me/Library/Application Support/app 100%/remote",
            Some("/tmp/lw-501"),
        );
        let text = render_config(&layout, Profile::Device, &modern(), &[]).unwrap();
        assert!(text.contains(
            "    IdentityFile \"/Users/me/Library/Application Support/app 100%%/remote/id_ed25519\"\n"
        ));
        assert!(text.contains(
            "    UserKnownHostsFile \"/Users/me/Library/Application Support/app 100%%/remote/known_hosts\"\n"
        ));
        assert!(!text.contains("ControlPath"), "the socket path is per call");
        assert!(text.contains("    ControlMaster auto\n"));
        assert!(text.starts_with("# Written by Lazy Worker. Changes are replaced.\nHost *\n"));
    }

    #[test]
    fn the_pairing_config_offers_the_pairing_key_alone_and_shares_no_connection() {
        let layout = layout_at("/r s/100%", Some("/tmp/lw-501"));
        let text = render_config(&layout, Profile::Pairing, &modern(), &[]).unwrap();
        assert_eq!(text.matches("IdentityFile").count(), 1);
        assert!(text.contains("    IdentityFile \"/r s/100%%/pairing_key\"\n"));
        assert!(!text.contains("id_ed25519"));
        assert!(text.contains("    IdentitiesOnly yes\n"));
        assert!(text.contains("    ControlMaster no\n"));
        assert!(!text.contains("ControlPersist") && !text.contains("ControlPath"));
        for kept in ["BatchMode yes", "StrictHostKeyChecking yes", "PasswordAuthentication no"] {
            assert!(text.contains(kept), "{kept}");
        }
    }

    #[test]
    fn config_without_a_socket_path_turns_multiplexing_off() {
        let text = render_config(&layout_at("/r", None), Profile::Device, &modern(), &[]).unwrap();
        assert!(text.contains("    ControlMaster no\n"));
        assert!(!text.contains("ControlPath") && !text.contains("ControlPersist"));
    }

    #[test]
    fn config_refuses_paths_that_could_break_out() {
        for path in [
            "/a\"b",
            "/a\nb",
            "/a\\b",
            "/a$HOME",
            "/a\u{7}b",
            "relative/path",
            "~/x",
            "/a\rb",
        ] {
            assert_eq!(
                render_config(&layout_at(path, None), Profile::Device, &modern(), &[]).unwrap_err(),
                "configPathInvalid",
                "{path:?}"
            );
        }
    }

    #[test]
    fn dropped_options_leave_the_config() {
        let layout = layout_at("/r", None);
        let dropped = [
            "usekeychain".to_owned(),
            "KBDINTERACTIVEAUTHENTICATION".to_owned(),
        ];
        let text = render_config(&layout, Profile::Device, &modern(), &dropped).unwrap();
        assert!(!text.contains("UseKeychain") && !text.contains("KbdInteractive"));
        assert!(
            text.contains("BatchMode yes") && text.contains("ChallengeResponseAuthentication no")
        );
        // Both profiles are in batch mode. Only a call that logs in turns it off on its own line.
        let pairing = render_config(&layout, Profile::Pairing, &modern(), &[]).unwrap();
        assert!(pairing.contains("BatchMode yes"));
    }

    #[test]
    fn rejected_options_are_read_from_ssh_messages() {
        let stderr =
            "/r/ssh_config: line 18: Bad configuration option: KbdInteractiveAuthentication\n\
            /r/ssh_config: line 12: Unsupported option \"usekeychain\"\n\
            /r/ssh_config: terminating, 1 bad configuration options\n";
        assert_eq!(
            rejected_options(stderr),
            ["kbdinteractiveauthentication", "usekeychain"]
        );
        assert!(rejected_options("Warning: Permanently added\n").is_empty());
    }

    #[test]
    fn argv_is_exact() {
        let layout = layout_at("/r s", Some("/tmp/lw-501"));
        let destination = Destination::parse("me@[fe80::1%en0]:2222").unwrap();
        let args = |mode| -> Vec<String> {
            build(&layout, &destination, &peer(), mode)
                .unwrap()
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect()
        };
        let expect = |middle: &[&str], word: Option<&str>| -> Vec<String> {
            let mut all: Vec<String> = ["-F", "/r s/ssh_config", "-o"]
                .iter()
                .map(|s| s.to_string())
                .collect();
            all.push(format!("HostKeyAlias=lw-{}", "ab".repeat(16)));
            all.extend([
                "-o".to_owned(),
                format!("ControlPath=\"/tmp/lw-501/{}\"", "ab".repeat(16)),
            ]);
            all.extend(middle.iter().map(|s| s.to_string()));
            all.extend(
                ["-l", "me", "-p", "2222", "--", "fe80::1%en0"]
                    .iter()
                    .map(|s| s.to_string()),
            );
            all.extend(word.map(str::to_owned));
            all
        };
        // A request may open the master, so it alone may ask our askpass for the passphrase.
        assert_eq!(
            args(Mode::Remote(RemoteCommand::Dispatch)),
            expect(&["-o", "BatchMode=no"], Some("dispatch"))
        );
        // A stream rides on a master of the streams of the peer, never becomes one, may log in alone
        // when that master is gone, and names its service in one last argument.
        let name = crate::remote::stream::StreamName::provider("p-0a1b2c3d4e5f").unwrap();
        let pool = PoolName::new(&peer(), 3).unwrap();
        let stream: Vec<String> = stream_command(&layout, &destination, &peer(), &name, Some(&pool))
            .unwrap()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let mut expected = expect(&["-o", "BatchMode=no", "-o", "ControlMaster=no", "-o", "EscapeChar=none"], Some("stream"));
        expected.push("provider:p-0a1b2c3d4e5f".into());
        let path = format!("ControlPath=\"/tmp/lw-501/{}\"", pool.as_str());
        let at = expected.iter().position(|arg| arg.starts_with("ControlPath=")).unwrap();
        expected[at] = path.clone();
        assert_eq!(stream, expected);
        // Without a pool it has no socket, so it connects alone.
        let alone: Vec<String> = stream_command(&layout, &destination, &peer(), &name, None)
            .unwrap()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(!alone.iter().any(|arg| arg.starts_with("ControlPath")), "{alone:?}");
        // The master of that pool logs in, waits in the background, and stays for its seconds.
        let master: Vec<String> = build_in(&layout, &destination, &peer(), Mode::StreamMaster(7), Some(pool.as_str()))
            .unwrap()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let mut expected = expect(&["-o", "BatchMode=no", "-o", "ControlMaster=yes", "-o", "ControlPersist=7", "-N"], None);
        let at = expected.iter().position(|arg| arg.starts_with("ControlPath=")).unwrap();
        expected[at] = path;
        assert_eq!(master, expected);
        assert_eq!(build(&layout, &destination, &peer(), Mode::StreamMaster(7)).err(), Some("streamUnavailable"));
        assert_eq!(command(&layout, &destination, &peer(), RemoteCommand::Stream).err(), Some("commandNotAllowed"));
        assert_eq!(args(Mode::ControlExit), expect(&["-O", "exit"], None));
        assert_eq!(
            args(Mode::PrintConfig(Profile::Device)),
            expect(&["-G"], None)
        );
        // A pairing has its own config file and no socket path.
        let pairing: Vec<String> = [
            "-F",
            "/r s/ssh_config_pair",
            "-o",
            &format!("HostKeyAlias=lw-{}", "ab".repeat(16)),
            "-l",
            "me",
            "-p",
            "2222",
            "--",
            "fe80::1%en0",
            "pair",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(args(Mode::Remote(RemoteCommand::Pair)), pairing);
        // A shell asks for a terminal and rides only on the master of the shell, whose name is
        // never a device id. Batch mode stops it from asking for a passphrase.
        let shell: Vec<String> = [
            "-F",
            "/r s/ssh_config",
            "-o",
            &format!("HostKeyAlias=lw-{}", "ab".repeat(16)),
            "-o",
            &format!("ControlPath=\"/tmp/lw-501/{}\"", shell_name().as_str()),
            "-o",
            "ControlMaster=no",
            "-t",
            "-o",
            "RequestTTY=force",
            "-l",
            "me",
            "-p",
            "2222",
            "--",
            "fe80::1%en0",
            "shell",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let shell_args: Vec<String> = shell_command(&layout, &destination, &peer(), &shell_name())
            .unwrap()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(shell_args, shell);
        // A shell names the master of its session, or it is not built at all.
        assert!(build(&layout, &destination, &peer(), Mode::Remote(RemoteCommand::Shell)).is_err());
        assert!(!shell.iter().any(|arg| arg == "AddressFamily=inet"));
        let command = command(&layout, &destination, &peer(), RemoteCommand::Dispatch).unwrap();
        assert_eq!(command.get_program(), OsStr::new("/usr/bin/ssh"));
        let mut names: Vec<_> = command
            .get_envs()
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        names.sort();
        // The askpass of this app, and nothing that carries a secret.
        let askpass = ["LAZY_WORKER_ASKPASS", "SSH_ASKPASS", "SSH_ASKPASS_REQUIRE"];
        names.retain(|name| !askpass.contains(&name.as_str()));
        assert!(names == ["HOME", "PATH"] || names == ["PATH"], "{names:?}");
        let value = |wanted: &str| command.get_envs().find(|(name, _)| *name == wanted).and_then(|(_, value)| value);
        assert_eq!(value("SSH_ASKPASS_REQUIRE"), Some(OsStr::new("force")));
        assert_eq!(value("LAZY_WORKER_ASKPASS"), Some(layout.socket_file().as_os_str()));
        let path = command
            .get_envs()
            .find(|(name, _)| *name == "PATH")
            .and_then(|(_, value)| value);
        assert_eq!(path, Some(OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin")));
    }

    #[test]
    fn a_local_name_connects_over_ipv4_in_every_profile() {
        let layout = layout_at("/r s", Some("/tmp/lw-501"));
        let modes = [
            Mode::Remote(RemoteCommand::Dispatch),
            Mode::Remote(RemoteCommand::Pair),
            Mode::ControlExit,
            Mode::PrintConfig(Profile::Device),
            Mode::PrintConfig(Profile::Pairing),
        ];
        let family = |input: &str, mode| -> Vec<String> {
            let destination = Destination::parse(input).unwrap();
            let args: Vec<String> = build(&layout, &destination, &peer(), mode)
                .unwrap()
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            args.windows(2)
                .filter(|pair| pair[0] == "-o" && pair[1].starts_with("AddressFamily"))
                .map(|pair| pair[1].clone())
                .collect()
        };
        for mode in modes {
            for host in ["me@studio.local", "me@Studio.LOCAL.", "me@studio.local:2222"] {
                assert_eq!(family(host, mode), ["AddressFamily=inet"], "{host}");
            }
            for host in ["me@100.64.1.2", "me@[fe80::1%en0]", "me@studio.example.com", "me@mylocal", "me@local.example.com"] {
                assert!(family(host, mode).is_empty(), "{host}");
            }
        }
        // The option comes right after the host key alias, before the socket path.
        let args: Vec<String> = build(&layout, &Destination::parse("me@studio.local").unwrap(), &peer(), Mode::Remote(RemoteCommand::Dispatch))
            .unwrap()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&args[4..7], ["-o", "AddressFamily=inet", "-o"]);
    }

    #[test]
    fn peers_at_one_destination_get_different_sockets_and_percent_is_escaped() {
        let destination = Destination::parse("me@imac.local").unwrap();
        let other = DeviceId::parse(&"cd".repeat(16)).unwrap();
        let socket = |layout: &Layout, peer: &DeviceId| -> String {
            let command = command(layout, &destination, peer, RemoteCommand::Dispatch).unwrap();
            let args: Vec<_> = command
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            args.into_iter()
                .find(|a| a.starts_with("ControlPath="))
                .unwrap()
        };
        let layout = layout_at("/r", Some("/tmp/lw 100%"));
        let (a, b) = (socket(&layout, &peer()), socket(&layout, &other));
        assert_ne!(a, b);
        assert!(
            a.ends_with(&format!("/{}\"", "ab".repeat(16)))
                && b.ends_with(&format!("/{}\"", "cd".repeat(16)))
        );
        assert!(a.starts_with("ControlPath=\"/tmp/lw 100%%/"), "{a}");
        let none = command(
            &layout_at("/r", None),
            &destination,
            &peer(),
            RemoteCommand::Dispatch,
        )
        .unwrap();
        assert!(none
            .get_args()
            .all(|a| !a.to_string_lossy().starts_with("ControlPath")));
    }

    #[test]
    fn stderr_is_classified_into_codes() {
        let cases = [
            ("@@@@\n@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n@@@@\nHost key verification failed.", "sshHostKeyChanged"),
            ("Offending ED25519 key in /r/known_hosts:1\nHost key verification failed.", "sshHostKeyChanged"),
            ("No ED25519 host key is known for lw-ab and you have requested strict checking.\nHost key verification failed.", "sshHostKeyUnknown"),
            ("me@imac.local: Permission denied (publickey).", "sshDenied"),
            ("Unable to negotiate with 10.0.0.9 port 22: no matching key exchange method found. Their offer: diffie-hellman-group14-sha256", "sshAlgorithmsUnsupported"),
            ("Unable to negotiate with 10.0.0.9 port 22: no matching host key type found. Their offer: ssh-rsa", "sshAlgorithmsUnsupported"),
            ("ssh: connect to host imac.local port 22: Operation timed out", "sshTimeout"),
            ("Connection timed out during banner exchange", "sshTimeout"),
            ("ssh: connect to host 10.0.0.9 port 22: Connection refused", "sshUnreachable"),
            ("ssh: connect to host 10.0.0.9 port 22: No route to host", "sshUnreachable"),
            ("ssh: Could not resolve hostname imac.local: nodename nor servname provided, or not known", "sshUnreachable"),
            ("Connection closed by 10.0.0.9 port 22", "sshUnreachable"),
            ("kex_exchange_identification: read: Connection reset by peer", "sshUnreachable"),
            // What OpenSSH 10.3 printed when the server took no more sessions on the master: it fell
            // back to a connection of its own, which the server then dropped (`MaxStartups`).
            ("mux_client_request_session: session request failed: Session open refused by peer\r\nkex_exchange_identification: read: Connection reset by peer\r\n", "sshSessionRefused"),
            ("channel 11: open failed: administratively prohibited: open failed", "sshSessionRefused"),
            ("", "sshFailed"),
            ("something else", "sshFailed"),
        ];
        for (text, code) in cases {
            assert_eq!(classify_stderr(text), code, "{text}");
        }
    }

    fn sh(script: &str) -> Command {
        let mut command = tool("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn execute_feeds_stdin_and_reads_stdout() {
        let echoed = run(tool("/bin/cat"), b"hello", Duration::from_secs(5)).unwrap();
        assert_eq!(echoed, b"hello");
    }

    #[test]
    fn execute_maps_exit_codes() {
        assert_eq!(
            run(sh("exit 3"), b"", Duration::from_secs(5)),
            Err("sshFailed")
        );
        let denied = sh("echo 'Permission denied (publickey).' >&2; exit 255");
        assert_eq!(run(denied, b"", Duration::from_secs(5)), Err("sshDenied"));
        // A remote program may print anything: only ssh's own failure code is read.
        let spoof = sh("echo 'Permission denied' >&2; exit 1");
        assert_eq!(run(spoof, b"", Duration::from_secs(5)), Err("sshFailed"));
    }

    #[test]
    fn execute_kills_after_the_timeout_and_caps_output() {
        let start = Instant::now();
        assert_eq!(
            run(sh("sleep 30"), b"", Duration::from_millis(200)),
            Err("sshTimeout")
        );
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(
            run(tool("/usr/bin/yes"), b"", Duration::from_secs(10)),
            Err("sshOutputTooLarge")
        );
        let big = vec![0u8; MAX_INPUT + 1];
        assert_eq!(
            run(tool("/bin/cat"), &big, Duration::from_secs(1)),
            Err("sshInputTooLarge")
        );
    }

    #[test]
    fn stderr_is_capped() {
        let done = execute(
            sh("head -c 100000 /dev/zero | tr '\\0' x >&2"),
            b"",
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(done.stderr.len(), STDERR_CAP);
    }

    /// Renders the config, lets the local ssh check it, and prints the settings that apply.
    /// It connects to nothing.
    #[test]
    fn local_ssh_accepts_the_config() {
        if !Path::new(SSH).exists() {
            return;
        }
        let base = scratch("ssh g");
        let remote = base.join("100% remote");
        ensure_private_dir(&remote).unwrap();
        let layout = Layout::for_paths(remote, Some(PathBuf::from("/tmp/lw-test-control")));
        let dropped = write_config(&layout).unwrap();
        eprintln!("dropped by the local ssh: {dropped:?}");
        let destination = Destination::new("user", "example.invalid", Some(22)).unwrap();
        let output = run(
            build(&layout, &destination, &peer(), Mode::PrintConfig(Profile::Device)).unwrap(),
            b"",
            Duration::from_secs(5),
        )
        .unwrap();
        let text = String::from_utf8(output).unwrap();
        for expected in [
            "batchmode yes",
            "stricthostkeychecking true",
            "identitiesonly yes",
            "identityagent none",
            &format!("controlpath /tmp/lw-test-control/{}", "ab".repeat(16)),
            "passwordauthentication no",
            "preferredauthentications publickey",
            "clearallforwardings yes",
            "globalknownhostsfile /dev/null",
            &format!("hostkeyalias lw-{}", "ab".repeat(16)),
        ] {
            assert!(
                text.lines().any(|line| line.starts_with(expected)),
                "missing {expected}\n{text}"
            );
        }
        // The effective algorithms are exactly the pinned lists, in our order.
        let pins = pins().unwrap();
        for (name, list) in [
            ("kexalgorithms", &pins.kex),
            ("ciphers", &pins.ciphers),
            ("macs", &pins.macs),
            ("hostkeyalgorithms", &pins.keys),
            ("pubkeyacceptedalgorithms", &pins.keys),
        ] {
            let expected = format!("{name} {}", list.join(","));
            assert!(text.lines().any(|line| line == expected), "missing {expected}\n{text}");
        }
        let known = text
            .lines()
            .find(|line| line.starts_with("userknownhostsfile "))
            .unwrap();
        assert!(
            known.contains("100% remote/known_hosts") && !known.contains("%%"),
            "{known}"
        );
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn local_ssh_accepts_the_pairing_config() {
        if !Path::new(SSH).exists() {
            return;
        }
        let base = scratch("ssh pair");
        let remote = base.join("100% remote");
        ensure_private_dir(&remote).unwrap();
        let layout = Layout::for_paths(remote, Some(PathBuf::from("/tmp/lw-test-control")));
        write_pairing_config(&layout).unwrap();
        let destination = Destination::new("user", "example.invalid", Some(22)).unwrap();
        let output = run(
            build(&layout, &destination, &peer(), Mode::PrintConfig(Profile::Pairing)).unwrap(),
            b"",
            Duration::from_secs(5),
        )
        .unwrap();
        let text = String::from_utf8(output).unwrap();
        let identities: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("identityfile "))
            .collect();
        assert_eq!(identities.len(), 1, "{text}");
        // `ssh -G` shows the identity file before it expands `%%`.
        assert!(identities[0].contains("100%% remote/pairing_key"), "{text}");
        for expected in ["identitiesonly yes", "controlmaster false", "stricthostkeychecking true"] {
            assert!(
                text.lines().any(|line| line.starts_with(expected)),
                "missing {expected}\n{text}"
            );
        }
        assert!(!text.lines().any(|line| line.starts_with("controlpath /")), "{text}");
        let pins = pins().unwrap();
        assert!(text.lines().any(|line| line == format!("kexalgorithms {}", pins.kex.join(","))), "{text}");
        assert!(text.lines().any(|line| line == "hostkeyalgorithms ssh-ed25519"), "{text}");
        assert!(text.lines().any(|line| line == "pubkeyacceptedalgorithms ssh-ed25519"), "{text}");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn stop_master_succeeds_without_a_master() {
        if !Path::new(SSH).exists() {
            return;
        }
        let base = scratch("stop");
        let layout = Layout::for_paths(base.clone(), Some(PathBuf::from("/tmp/lw-test-none")));
        write_config(&layout).unwrap();
        let destination = Destination::new("user", "example.invalid", None).unwrap();
        assert_eq!(stop_master(&layout, &destination, &peer()), Ok(()));
        assert!(!master_alive(&layout, &destination, &peer()));
        fs::remove_dir_all(base).unwrap();
    }

    /// A server of our own, run without root on a free loopback port, with our real drop-in
    /// text. The system SSH server is never touched.
    struct Server {
        child: std::process::Child,
        port: u16,
        log: PathBuf,
    }

    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn keygen(path: &Path) -> String {
        let made = Command::new("/usr/bin/ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", ""])
            .arg("-f")
            .arg(path)
            .status()
            .unwrap();
        assert!(made.success());
        let public = fs::read_to_string(path.with_extension("pub")).unwrap();
        public.split_whitespace().nth(1).unwrap().to_owned()
    }

    /// Starts the server, or nothing when this machine cannot run one without root.
    fn server(dir: &Path, host_key: &Path, client_public: &str) -> Option<Server> {
        server_with(dir, host_key, client_public, "/usr/bin/true")
    }

    /// The same, with the forced command `command` on the line of the client key.
    fn server_with(dir: &Path, host_key: &Path, client_public: &str, command: &str) -> Option<Server> {
        let port = std::net::TcpListener::bind("127.0.0.1:0").ok()?.local_addr().ok()?.port();
        let keys = dir.join("authorized_keys");
        fs::write(&keys, format!("restrict,command=\"{command}\" {client_public}\n")).unwrap();
        let config = dir.join("sshd_config");
        fs::write(
            &config,
            format!(
                "{}Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nAuthorizedKeysFile {}\nUsePAM no\nStrictModes no\nPidFile {}\nLogLevel VERBOSE\n",
                crate::remote::access::drop_in_text(),
                host_key.display(),
                keys.display(),
                dir.join("pid").display(),
            ),
        )
        .unwrap();
        let checked = Command::new("/usr/sbin/sshd").arg("-t").arg("-f").arg(&config).output().ok()?;
        if !checked.status.success() {
            eprintln!("skipped: {}", String::from_utf8_lossy(&checked.stderr));
            return None;
        }
        let log = dir.join("sshd.log");
        let child = Command::new("/usr/sbin/sshd")
            .args(["-D", "-E"])
            .arg(&log)
            .arg("-f")
            .arg(&config)
            .spawn()
            .ok()?;
        let server = Server { child, port, log };
        for _ in 0..100 {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return Some(server);
            }
            thread::sleep(Duration::from_millis(50));
        }
        None
    }

    /// The whole path between two devices: our client config against our server drop-in. The
    /// right host gets in. A host with another key fails in the key exchange, and the server
    /// log shows that our key was never offered to it.
    #[test]
    fn a_try_reaches_the_pinned_host_and_never_offers_the_key_to_another() {
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let Some(user) = crate::remote::access::current_user() else { return };
        // The device key is encrypted, so the app socket answers its passphrase.
        let Some(rig) = rig("live") else { return };
        let (base, layout, identity) = (rig.base.clone(), &rig.layout, &rig.identity);
        let host = keygen(&base.join("host_key"));
        let other = keygen(&base.join("other_key"));
        let Some(server) = server(&base, &base.join("host_key"), &identity.public_key) else { return };
        let destination = Destination::new(&user, "127.0.0.1", Some(server.port)).unwrap();
        known_hosts::pin(layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        let started = Instant::now();
        assert_eq!(try_address(&layout, &destination, &peer()), Ok(()));
        eprintln!("right host: {:?}", started.elapsed());
        let accepted = |log: &str| log.matches("Accepted publickey").count();
        let after_right = fs::read_to_string(&server.log).unwrap();
        assert_eq!(accepted(&after_right), 1, "{after_right}");
        // The same address now stands for another device: its pinned key is a different one.
        known_hosts::pin(&layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &other).unwrap()).unwrap();
        let started = Instant::now();
        assert_eq!(try_address(&layout, &destination, &peer()), Err("sshHostKeyChanged"));
        eprintln!("wrong host: {:?}", started.elapsed());
        thread::sleep(Duration::from_millis(200));
        let after_wrong = fs::read_to_string(&server.log).unwrap();
        assert_eq!(accepted(&after_wrong), 1, "{after_wrong}");
        let tail = &after_wrong[after_right.len()..];
        assert!(tail.contains("Connection from 127.0.0.1"), "{tail}");
        assert!(!tail.contains("publickey") && !tail.contains("Accepted key"), "{tail}");
        drop(server);
    }

    /// Answers askpass the way the app does, and nothing else.
    struct Answering {
        key: PathBuf,
        device: String,
        answered: Arc<std::sync::atomic::AtomicUsize>,
        layout: Layout,
        tokens: Arc<crate::remote::attach::Tokens>,
        destination: Arc<Mutex<Option<Destination>>>,
        /// The shell masters that the app closed, when their terminal ended.
        closed: Arc<Mutex<Vec<ShellName>>>,
        /// The provider server that this device serves to a stream, with its providers.
        provider: Arc<Mutex<Option<(crate::providers::Providers, crate::providers::ProviderServer)>>>,
        /// The Pass-through of this device, while it is on.
        pass_through: Arc<Mutex<Option<crate::proxy::TestPassThrough>>>,
        log: Arc<crate::remote::log::Log>,
        /// The standby channels that a hub opened here, as `Service` keeps them.
        hub_channels: Arc<crate::remote::hub_channels::HubChannels>,
    }

    impl crate::remote::server::Handler for Answering {
        fn handle(&self, _: crate::dispatch::Origin, _: crate::dispatch::Request) -> Result<serde_json::Value, &'static str> {
            Err("notPermitted")
        }

        fn askpass(
            &self,
            caller: Option<&crate::remote::askpass::Caller>,
            prompt: &str,
        ) -> Result<crate::remote::device_key::Secret, &'static str> {
            // SAFETY: `getpid` takes no arguments.
            let app = unsafe { libc::getpid() };
            let answer = crate::remote::askpass::answer(caller, crate::remote::askpass::program().as_deref(), app, prompt, &self.key, || {
                crate::remote::device_key::store().get(&self.device).ok().flatten()
            });
            if answer.is_ok() {
                self.answered.fetch_add(1, Ordering::SeqCst);
            }
            answer
        }

        /// What `Service::attach` does.
        fn attach(&self, peer_id: &str, token: &str) -> Result<(ShellName, Vec<String>), &'static str> {
            self.tokens.take(peer_id, token)?;
            let destination = self.destination.lock().unwrap().clone().ok_or("notPermitted")?;
            let name = ShellName::random()?;
            open_shell_master(&self.layout, &destination, &peer(), &name)?;
            let command = shell_command(&self.layout, &destination, &peer(), &name)?;
            Ok((name, command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect()))
        }

        fn detach(&self, _peer: &str, name: &ShellName) {
            if let Some(destination) = self.destination.lock().unwrap().clone() {
                close_shell_master(&self.layout, &destination, &peer(), name);
            }
            self.closed.lock().unwrap().push(name.clone());
        }

        /// What `Dispatcher::provider_stream` does, with the server of the test.
        fn provider_stream(&self, peer: &str, server: &str) -> Result<crate::remote::server::StreamServe, &'static str> {
            let (providers, saved) = self.provider.lock().unwrap().clone().ok_or("providerInvalid")?;
            if saved.id != server {
                return Err("providerInvalid");
            }
            providers.check_stream(server)?;
            let peer = peer.to_owned();
            Ok(Box::new(move |stream| providers.serve_stream(&saved, &peer, stream)))
        }

        /// What `Dispatcher::hub_channel` does.
        fn hub_channel(&self, peer: &str, service: &crate::remote::stream::Service) -> Result<crate::remote::server::StreamServe, &'static str> {
            let (channels, peer, service) = (self.hub_channels.clone(), peer.to_owned(), service.clone());
            Ok(Box::new(move |stream| channels.hold(&peer, service, stream)))
        }

        /// What `Dispatcher::pass_through_stream` does, with the Pass-through of the test.
        fn pass_through_stream(&self, peer: &str) -> Result<crate::remote::server::StreamServe, &'static str> {
            let streams = self.pass_through.lock().unwrap().as_ref().map(|server| server.streams()).ok_or("passThroughOff")?;
            let (log, peer) = (self.log.clone(), peer.to_owned());
            Ok(Box::new(move |stream| {
                if let Some(code) = streams.serve(&peer, Some("Laptop".into()), stream) {
                    let _ = log.append(&crate::remote::log::Entry::new(Some(&peer), None, "passThroughStreamRefused", code));
                }
            }))
        }
    }

    /// This device as the app runs it: an encrypted key, and the app socket that answers askpass
    /// for our ssh. Nothing when the built app program is missing (`cargo build` first).
    struct Rig {
        base: PathBuf,
        remote: PathBuf,
        layout: Layout,
        identity: crate::remote::identity::Identity,
        log: Arc<crate::remote::log::Log>,
        app: crate::remote::server::Server,
        /// How many times the app gave the passphrase.
        answered: Arc<std::sync::atomic::AtomicUsize>,
        /// The home folder whose app socket the built program finds.
        home: PathBuf,
        tokens: Arc<crate::remote::attach::Tokens>,
        destination: Arc<Mutex<Option<Destination>>>,
        closed: Arc<Mutex<Vec<ShellName>>>,
        /// The devices that this one knows as peers, as the app socket reads them.
        peers: Arc<crate::remote::peers::Peers>,
        provider: Arc<Mutex<Option<(crate::providers::Providers, crate::providers::ProviderServer)>>>,
        pass_through: Arc<Mutex<Option<crate::proxy::TestPassThrough>>>,
        hub_channels: Arc<crate::remote::hub_channels::HubChannels>,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            self.app.stop();
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    /// The built app program, when it has the askpass and shell modes and answers both at once.
    /// A program built before them would start the whole app and never exit, so it is never run:
    /// its file must hold the texts of both modes first, and each probe then has a hard limit.
    /// `cargo test` links this harness again on each run, so the file times say nothing.
    /// Nothing, with the reason, when the program is missing or old.
    fn built_program() -> Option<PathBuf> {
        static CHECKED: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        CHECKED
            .get_or_init(|| {
                let skip = |why: &str| {
                    eprintln!("skipped: {why}. Run `cargo build --manifest-path src-tauri/Cargo.toml` first.");
                    None
                };
                let exe = std::env::current_exe().ok()?;
                let Some(built) = exe.parent().and_then(Path::parent).map(|debug| debug.join("lazy-worker")).filter(|path| path.is_file()) else {
                    return skip("the app program is not built");
                };
                let bytes = fs::read(&built).unwrap_or_default();
                let holds = |text: &str| bytes.windows(text.len()).any(|window| window == text.as_bytes());
                if !holds(crate::remote::askpass::SOCKET_ENV) || !holds(crate::remote::attach::REFUSED) {
                    return skip("the app program was built before the shell and askpass modes");
                }
                let probe = |mut command: Command| {
                    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
                    execute(command, b"", Duration::from_secs(10)).is_ok_and(|done| {
                        !done.timed_out && done.code == Some(1) && done.stdout.is_empty()
                    })
                };
                // The shell mode refuses a line without a token, and says why.
                let mut shell = Command::new(&built);
                shell.arg(crate::remote::attach::WORD).env_clear();
                // The askpass mode finds no app and answers nothing.
                let mut ask = Command::new(&built);
                ask.arg("Enter passphrase for key '/nope': ")
                    .env_clear()
                    .env(crate::remote::askpass::SOCKET_ENV, "/nonexistent/app.sock");
                if !probe(shell) || !probe(ask) {
                    return skip("the app program does not have the shell and askpass modes");
                }
                fs::canonicalize(built).ok()
            })
            .clone()
    }

    fn rig(label: &str) -> Option<Rig> {
        use crate::remote::{askpass, log::Log, pairing::Pairing, peers::Peers, server::Server};
        use std::os::unix::fs::PermissionsExt;
        let built = built_program()?;
        // Every test that sets it names the same program, so tests may run at once.
        *askpass::TEST_PROGRAM.lock().ok()? = Some(built);
        // A short directory, so the app socket fits its path limit.
        let base = PathBuf::from(format!("/tmp/lw-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir(&base).ok()?;
        fs::set_permissions(&base, fs::Permissions::from_mode(0o700)).ok()?;
        // The app socket sits where the built program looks for it from this home folder.
        let home = base.join("h");
        let remote = home.join("Library/Application Support").join(crate::remote::helper::IDENTIFIER).join("remote");
        fs::create_dir_all(remote.parent()?).ok()?;
        ensure_private_dir(&remote).ok()?;
        let control = base.join("c");
        ensure_private_dir(&control).ok()?;
        let layout = Layout::for_paths(remote.clone(), Some(control));
        let identity = crate::remote::identity::load_or_create(&layout).ok()?;
        let peers = Arc::new(Peers::open(remote.join("peers.json")).ok()?);
        let log = Arc::new(Log::open(remote.join("log.jsonl")).ok()?);
        let pairing = Arc::new(Pairing::for_test(
            peers.clone(),
            log.clone(),
            Err("helperPathInvalid"),
            Arc::new(|| Err("unsupported")),
            remote.join("host.pub"),
            Duration::from_secs(600),
        ));
        let answered = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let tokens = Arc::new(crate::remote::attach::Tokens::default());
        let destination = Arc::new(Mutex::new(None));
        let closed = Arc::new(Mutex::new(Vec::new()));
        let provider = Arc::new(Mutex::new(None));
        let pass_through = Arc::new(Mutex::new(None));
        let hub_channels = Arc::new(crate::remote::hub_channels::HubChannels::new(Some(log.clone())));
        let answering = Answering {
            key: layout.private_key(),
            device: identity.device_id.as_str().to_owned(),
            answered: answered.clone(),
            layout: layout.clone(),
            tokens: tokens.clone(),
            destination: destination.clone(),
            closed: closed.clone(),
            provider: provider.clone(),
            pass_through: pass_through.clone(),
            log: log.clone(),
            hub_channels: hub_channels.clone(),
        };
        if layout.socket_file() != crate::remote::helper::socket_path(&home) {
            eprintln!("skipped: the app socket does not fit where the program looks for it");
            return None;
        }
        let app = Server::start(layout.socket_file(), peers.clone(), log.clone(), pairing, answering).ok()?;
        write_config(&layout).ok()?;
        Some(Rig { base, remote, layout, identity, log, app, answered, home, tokens, destination, closed, peers, provider, pass_through, hub_channels })
    }

    /// The built app program, when it also has the stream mode: it accepts `stream provider:<id>` and,
    /// with no app to ask, says so at once. A program built before it refuses the command.
    fn stream_program() -> Option<PathBuf> {
        static CHECKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let built = built_program()?;
        let ready = *CHECKED.get_or_init(|| {
            let mut probe = Command::new(&built);
            probe
                .args(["remote", "--peer", crate::remote::peers::testing::ID_A])
                .env_clear()
                .env("HOME", "/nonexistent")
                .env("SSH_ORIGINAL_COMMAND", "stream provider:p-probe")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let ready = execute(probe, b"", Duration::from_secs(10)).is_ok_and(|done| {
                !done.timed_out && done.code == Some(1) && String::from_utf8_lossy(&done.stdout).contains("appNotRunning")
            });
            if !ready {
                eprintln!("skipped: the app program was built before the stream mode. Run `cargo build --manifest-path src-tauri/Cargo.toml` first.");
            }
            ready
        });
        ready.then_some(built)
    }

    /// The built app program, when it also accepts `stream passthrough`: with no app to ask, it says
    /// so at once. A program built before it refuses the command, so the test skips.
    fn pass_through_program() -> Option<PathBuf> {
        static CHECKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let built = stream_program()?;
        let ready = *CHECKED.get_or_init(|| {
            let mut probe = Command::new(&built);
            probe
                .args(["remote", "--peer", crate::remote::peers::testing::ID_A])
                .env_clear()
                .env("HOME", "/nonexistent")
                .env("SSH_ORIGINAL_COMMAND", "stream passthrough")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let ready = execute(probe, b"", Duration::from_secs(10)).is_ok_and(|done| {
                !done.timed_out && done.code == Some(1) && String::from_utf8_lossy(&done.stdout).contains("appNotRunning")
            });
            if !ready {
                eprintln!("skipped: the app program was built before the Pass-through stream. Run `cargo build --manifest-path src-tauri/Cargo.toml` first.");
            }
            ready
        });
        ready.then_some(built)
    }

    /// The built app program, when it also accepts the standby channels of a hub
    /// (`stream serve:<service>`): with no app to ask, it says so at once. A program built before them
    /// refuses the command, so the test skips and says why.
    fn hub_program() -> Option<PathBuf> {
        static CHECKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let built = pass_through_program()?;
        let ready = *CHECKED.get_or_init(|| {
            let mut probe = Command::new(&built);
            probe
                .args(["remote", "--peer", crate::remote::peers::testing::ID_A])
                .env_clear()
                .env("HOME", "/nonexistent")
                .env("SSH_ORIGINAL_COMMAND", "stream serve:passthrough")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let ready = execute(probe, b"", Duration::from_secs(10)).is_ok_and(|done| {
                !done.timed_out && done.code == Some(1) && String::from_utf8_lossy(&done.stdout).contains("appNotRunning")
            });
            if !ready {
                eprintln!("skipped: the app program was built before the standby channels of a hub. Run `cargo build --manifest-path src-tauri/Cargo.toml` first.");
            }
            ready
        });
        ready.then_some(built)
    }

    /// The hub opens standby channels over its own ssh, keeping every byte that crosses.
    struct HubOpener {
        streams: crate::remote::stream::SshStreams,
        seen: Arc<Mutex<Vec<u8>>>,
    }

    impl crate::remote::hub::ChannelOpener for HubOpener {
        fn open(&self, device: &str, service: &crate::remote::stream::Service) -> Result<crate::providers::DeviceStream, &'static str> {
            let stream = self.streams.open_name(device, &crate::remote::stream::StreamName::Serve(service.clone()))?;
            Ok(crate::providers::DeviceStream {
                reader: Box::new(Tee { inner: stream.reader, seen: self.seen.clone() }),
                writer: Box::new(Tee { inner: stream.writer, seen: self.seen.clone() }),
                end: stream.end,
            })
        }
    }

    /// The hub of the test: it shares what `shared` holds with the device, serves its Pass-through
    /// (public internet only) and its provider server with its own key, and tells the device straight
    /// into the channels of the rig, as `setHubShares` does.
    struct TestHub {
        device: String,
        shared: Arc<Mutex<Vec<crate::remote::stream::Service>>>,
        pass_through: crate::proxy::Streams,
        provider: (crate::providers::Providers, crate::providers::ProviderServer),
        channels: Arc<crate::remote::hub_channels::HubChannels>,
        events: Arc<Mutex<Vec<(String, String)>>>,
    }

    impl crate::remote::hub::HubServices for TestHub {
        fn wanted(&self) -> std::collections::HashMap<String, crate::remote::hub::Wanted> {
            use crate::remote::stream::Service;
            let services = self.shared.lock().unwrap().clone();
            if services.is_empty() {
                return std::collections::HashMap::new();
            }
            let (providers, server) = &self.provider;
            let chosen: Vec<_> = [server.clone()].into_iter().filter(|server| services.contains(&Service::Provider(server.id.clone()))).collect();
            let shares = serde_json::json!({
                "passThrough": services.contains(&Service::PassThrough),
                "passThroughOn": services.contains(&Service::PassThrough),
                "providers": providers.shared(&chosen, true),
                "claudePlan": services.contains(&Service::ClaudePlan),
            });
            std::collections::HashMap::from([(self.device.clone(), crate::remote::hub::Wanted { services, shares })])
        }

        fn ready(&self, device: &str, service: &crate::remote::stream::Service) -> Result<crate::remote::hub::Serve, &'static str> {
            match service {
                crate::remote::stream::Service::PassThrough => {
                    let (streams, device) = (self.pass_through.clone(), device.to_owned());
                    Ok(Box::new(move |stream| {
                        let _ = streams.serve(&device, None, stream);
                    }))
                }
                crate::remote::stream::Service::Provider(id) => {
                    let (providers, server) = self.provider.clone();
                    if server.id != *id {
                        return Err("providerInvalid");
                    }
                    providers.check_stream(id)?;
                    let device = device.to_owned();
                    Ok(Box::new(move |stream| providers.serve_stream(&server, &device, stream)))
                }
                crate::remote::stream::Service::ClaudePlan => {
                    let providers = self.provider.0.clone();
                    if !providers.has_claude_plan()? {
                        return Err("claudePlanMissing");
                    }
                    let device = device.to_owned();
                    Ok(Box::new(move |stream| providers.serve_claude_plan(&device, stream)))
                }
            }
        }

        fn push(&self, _device: &str, shares: &serde_json::Value) -> Result<(), &'static str> {
            let shares = serde_json::from_value(shares.clone()).map_err(|_| "badRequest")?;
            self.channels.set_shares(crate::remote::peers::testing::ID_A, shares);
            Ok(())
        }

        fn record(&self, _device: &str, event: &str, outcome: &str, _service: &crate::remote::stream::Service) {
            self.events.lock().unwrap().push((event.to_owned(), outcome.to_owned()));
        }
    }

    /// The whole path of the hub, with the built program as the helper of the device and the test
    /// process as the hub. The hub opens standby channels to the device over its own ssh; the device
    /// app holds them and hands one connection of an app there to each. A provider answers with the key
    /// of the hub, which never crosses; the Pass-through of the hub refuses a target on its own machine;
    /// unsharing ends the channels at once; and with nothing shared the device reaches nothing.
    #[test]
    fn the_hub_serves_a_device_over_standby_channels_that_only_the_hub_opens() {
        use crate::{
            providers::{launch::{self, Client}, test_providers, DeviceStreams, MemoryKeys, ProviderServer, StreamTarget},
            remote::{
                hub::{Hub, Limits, LIMITS},
                hub_channels::HubStreams,
                peers::testing::{peer as known, ID_A},
                stream::Service,
            },
        };
        use std::io::Write;
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            eprintln!("skipped: no system ssh and sshd");
            return;
        }
        let Some(user) = crate::remote::access::current_user() else { return };
        let Some(program) = hub_program() else { return };
        let Some(rig) = rig("hub") else { return };
        const KEY: &str = "sk-hub-only-key-0123456789";
        const OAUTH: &str = "sk-ant-oat01-hub-only-sign-in-0123456789";
        const PROMPT: &str = "my-private-prompt-text";

        // The hub: a provider server with its key, and a Pass-through to the public internet only.
        let (base, upstream_requests) = provider_stub();
        let server = ProviderServer {
            id: "p-kimi".into(),
            template: "kimi".into(),
            name: "Kimi".into(),
            icon: "kimi".into(),
            anthropic_url: Some(format!("{base}/anthropic")),
            responses_url: None,
            models: Default::default(),
            port: crate::providers::suggest_port(&[], 0).unwrap(),
            quick_start: false,
            key_header: Default::default(),
            extra_headers: Vec::new(),
            extra_env: Vec::new(),
        }
        .validated(&[], &[])
        .unwrap();
        let hub_providers = test_providers(Box::new(MemoryKeys::default()), &rig.base.join("hub"));
        hub_providers.set_key(&server.id, KEY).unwrap();
        hub_providers.start(&server).unwrap();
        hub_providers.set_claude_plan(OAUTH).unwrap();
        hub_providers.set_claude_upstream(&format!("{base}/claude"));
        let pass_through = crate::proxy::TestPassThrough::start(false);

        // The device knows the hub as ID_A, with Control.
        rig.peers.insert(known(ID_A, "Studio")).unwrap();
        rig.peers.set_permissions(ID_A, true, false, false, false).unwrap();
        let host = keygen(&rig.base.join("host_key"));
        let forced = format!("HOME='{}' exec '{}' remote --peer {ID_A}", rig.home.display(), program.display());
        let Some(sshd) = server_with(&rig.base, &rig.base.join("host_key"), &rig.identity.public_key, &forced) else { return };
        known_hosts::pin(&rig.layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        let destination = Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap();

        let shared = Arc::new(Mutex::new(vec![Service::PassThrough, Service::Provider(server.id.clone()), Service::ClaudePlan]));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::new(Mutex::new(Vec::new()));
        let found = destination.clone();
        let opener = HubOpener { streams: crate::remote::stream::SshStreams::new(rig.layout.clone(), Box::new(move |_| Ok(found.clone()))), seen: seen.clone() };
        let services = TestHub {
            device: peer().as_str().to_owned(),
            shared: shared.clone(),
            pass_through: pass_through.streams(),
            provider: (hub_providers.clone(), server.clone()),
            channels: rig.hub_channels.clone(),
            events: events.clone(),
        };
        let limits = Limits { idle_pass_through: 2, idle_provider: 2, per_device: 8, tick: Duration::from_millis(50), ..LIMITS };
        assert!(2 + 2 + 2 <= limits.per_device);
        let hub = Hub::start(opener, services, limits);
        let until = |what: &str, check: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(30);
            while !check() {
                assert!(Instant::now() < deadline, "timed out: {what}");
                thread::sleep(Duration::from_millis(20));
            }
        };
        let provider = Service::Provider(server.id.clone());
        until("standby channels on the device", &|| {
            rig.hub_channels.idle(ID_A, &Service::PassThrough) == 2
                && rig.hub_channels.idle(ID_A, &provider) == 2
                && rig.hub_channels.idle(ID_A, &Service::ClaudePlan) == 2
        });
        until("the device was told", &|| rig.hub_channels.shares(ID_A).is_some_and(|shares| shares.providers.len() == 1 && shares.claude_plan));

        // The device: Claude Code with the provider of the hub, through a gateway of its launch.
        let shares = rig.hub_channels.shares(ID_A).unwrap();
        assert!(serde_json::to_string(&shares).unwrap().find(&base).is_none(), "no address crosses");
        let stand_in = shares.providers[0].stand_in().unwrap();
        let device = test_providers(Box::new(MemoryKeys::default()), &rig.base.join("device"));
        let streams: Arc<dyn DeviceStreams> = Arc::new(HubStreams(rig.hub_channels.clone()));
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let opened = lines.clone();
        let open = move |_: &str, line: &str| {
            opened.lock().unwrap().push(line.to_owned());
            Ok(())
        };
        device.launch_device(ID_A, &stand_in, &Client::ClaudeCode, None, "/bin/zsh", crate::providers::Delivery::Open(&open), streams.clone()).unwrap();
        let line = lines.lock().unwrap()[0].clone();
        let socket = line.rsplit(' ').next().unwrap().trim_matches('\'').to_owned();
        let plan = launch::receive(Path::new(&socket)).unwrap();
        let env = |name: &str| plan.env.iter().find(|(key, _)| key == name).unwrap().1.clone();
        let token = env("ANTHROPIC_AUTH_TOKEN");
        let port: u16 = env("ANTHROPIC_BASE_URL")["http://127.0.0.1:".len()..].trim_end_matches("/anthropic").parse().unwrap();
        let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        let body = format!(r#"{{"model":"kimi-k3","messages":"{PROMPT}"}}"#);
        write!(
            client,
            "POST /anthropic/v1/messages HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nanthropic-version: 2023-06-01\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut answer = String::new();
        let _ = client.read_to_string(&mut answer);
        assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("event: last"), "{answer}");
        // The provider got the key of the hub, and nothing of the device's token.
        let upstream = upstream_requests.lock().unwrap()[0].to_ascii_lowercase();
        assert!(upstream.contains(&format!("authorization: bearer {}", KEY.to_ascii_lowercase())), "{upstream}");
        assert!(!upstream.contains(&token.to_ascii_lowercase()), "{upstream}");
        // One channel carried that one request, and a new one took its place.
        until("replaced", &|| rig.hub_channels.idle(ID_A, &provider) == 2);

        // Claude Code with the sign-in of the hub, from a copied line: its token is a sign-in token of
        // this launch, which the hub swaps for its own. The oauth beta goes on unchanged.
        let copy = crate::providers::Copied::new("claude", crate::providers::Scope::Hub { hub: ID_A.into(), service: "claudeplan".into() });
        let line = device.launch_claude_plan(ID_A, crate::providers::Delivery::Copy(copy), streams.clone()).unwrap().unwrap();
        let full = line.secret.as_ref().and_then(crate::providers::Secret::as_str).unwrap().to_owned();
        let plan_token = full.split("CLAUDE_CODE_OAUTH_TOKEN=").nth(1).unwrap().split(' ').next().unwrap().to_owned();
        assert!(plan_token.starts_with("lw_") && !line.shown.contains(&plan_token) && line.shown.contains("CLAUDE_CODE_OAUTH_TOKEN=•••"), "{}", line.shown);
        let plan_port: u16 = full.split("ANTHROPIC_BASE_URL=http://127.0.0.1:").nth(1).unwrap().split('/').next().unwrap().parse().unwrap();
        let beta = "claude-code-20250219,oauth-2025-04-20,interleaved-thinking-2025-05-14";
        let mut client = std::net::TcpStream::connect(("127.0.0.1", plan_port)).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        write!(
            client,
            "POST /anthropic/v1/messages?beta=true HTTP/1.1\r\nHost: 127.0.0.1:{plan_port}\r\nAuthorization: Bearer {plan_token}\r\nx-api-key: {plan_token}\r\nanthropic-version: 2023-06-01\r\nanthropic-beta: {beta}\r\nx-app: cli\r\nCookie: c=1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut answer = String::new();
        let _ = client.read_to_string(&mut answer);
        assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("event: last"), "{answer}");
        let upstream = upstream_requests.lock().unwrap().last().unwrap().to_ascii_lowercase();
        assert!(upstream.starts_with("post /claude/v1/messages?beta=true "), "{upstream}");
        assert!(upstream.contains(&format!("authorization: bearer {}", OAUTH.to_ascii_lowercase())), "{upstream}");
        assert!(upstream.contains(&format!("anthropic-beta: {beta}")) && upstream.contains("anthropic-version: 2023-06-01"), "{upstream}");
        assert!(upstream.contains("x-app: cli") && !upstream.contains("cookie") && !upstream.contains("x-api-key"), "{upstream}");
        assert!(!upstream.contains(&plan_token.to_ascii_lowercase()), "{upstream}");
        assert_eq!(device.copies().len(), 1);
        device.revoke_copy(&line.session.clone().unwrap()).unwrap();
        assert!(std::net::TcpStream::connect(("127.0.0.1", plan_port)).is_err(), "a revoked line closes its listener");

        // The Pass-through of the hub refuses a target on its own machine.
        let mut tunnel = streams.open(ID_A, StreamTarget::PassThrough).unwrap();
        tunnel.writer.write_all(b"CONNECT 127.0.0.1:22 HTTP/1.1\r\nHost: 127.0.0.1:22\r\n\r\n").unwrap();
        tunnel.writer.flush().unwrap();
        let mut refused = Vec::new();
        let mut chunk = [0u8; 512];
        let deadline = Instant::now() + Duration::from_secs(15);
        while !String::from_utf8_lossy(&refused).contains("HTTP/1.1") && Instant::now() < deadline {
            match tunnel.reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => refused.extend_from_slice(&chunk[..read]),
            }
        }
        let refused = String::from_utf8_lossy(&refused).to_string();
        assert!(refused.starts_with("{\"ok\":\"stream\"}\nHTTP/1.1 403"), "{refused}");
        tunnel.end.close();

        // What crossed holds the request and the answer, never the key or the token.
        let crossed = String::from_utf8_lossy(&seen.lock().unwrap()).to_string();
        assert!(crossed.contains(PROMPT) && crossed.contains("event: first"), "{crossed}");
        assert!(!crossed.contains(KEY) && !crossed.contains(&token), "{crossed}");
        assert!(!crossed.contains(OAUTH) && !crossed.contains(&plan_token), "the sign-in and the line's token never cross: {crossed}");
        assert!(!crossed.to_ascii_lowercase().contains("authorization"), "{crossed}");
        let served = events.lock().unwrap().iter().filter(|(event, outcome)| event == "hubShareServed" && outcome == "ok").count();
        assert_eq!(served, 3, "{:?}", events.lock().unwrap());

        // Unsharing ends the channels at once, and then the device reaches nothing.
        let cut = Instant::now();
        shared.lock().unwrap().clear();
        hub.sync_now();
        until("cut", &|| {
            rig.hub_channels.idle(ID_A, &Service::PassThrough) == 0
                && rig.hub_channels.idle(ID_A, &provider) == 0
                && rig.hub_channels.idle(ID_A, &Service::ClaudePlan) == 0
        });
        eprintln!("cut after {:?}", cut.elapsed());
        assert!(cut.elapsed() < Duration::from_secs(5), "the channels outlived the share");
        until("told nothing", &|| rig.hub_channels.shares(ID_A).is_none());
        assert_eq!(streams.open(ID_A, StreamTarget::PassThrough).err(), Some("hubNotShared"));

        hub.stop();
        stop_stream_masters(&rig.layout, &destination, &peer(), crate::remote::stream::MAX_MASTERS);
        device.stop_all();
        hub_providers.stop_all();
        drop(sshd);
    }

    /// Keeps every byte that passes a stream, both ways, to show what the controller saw.
    struct Recording {
        inner: crate::remote::stream::SshStreams,
        seen: Arc<Mutex<Vec<u8>>>,
    }

    struct Tee<T> {
        inner: T,
        seen: Arc<Mutex<Vec<u8>>>,
    }

    impl<T: Read> Read for Tee<T> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let read = self.inner.read(buffer)?;
            self.seen.lock().unwrap().extend_from_slice(&buffer[..read]);
            Ok(read)
        }
    }

    impl<T: Write> Write for Tee<T> {
        fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
            let written = self.inner.write(buffer)?;
            self.seen.lock().unwrap().extend_from_slice(&buffer[..written]);
            Ok(written)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            self.inner.flush()
        }
    }

    impl crate::providers::DeviceStreams for Recording {
        fn open(&self, device: &str, target: crate::providers::StreamTarget) -> Result<crate::providers::DeviceStream, &'static str> {
            let stream = self.inner.open(device, target)?;
            Ok(crate::providers::DeviceStream {
                reader: Box::new(Tee { inner: stream.reader, seen: self.seen.clone() }),
                writer: Box::new(Tee { inner: stream.writer, seen: self.seen.clone() }),
                end: stream.end,
            })
        }
    }

    /// A provider on this machine. It keeps each request it read. A request that names `slow-model`
    /// gets a tick every 100 ms for ten seconds. Any other gets two events, 400 ms apart.
    fn provider_stub() -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let seen = seen.clone();
                thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                    let mut data = Vec::new();
                    let mut chunk = [0u8; 8192];
                    loop {
                        let text = String::from_utf8_lossy(&data).to_string();
                        if let Some(end) = text.find("\r\n\r\n") {
                            let length = text[..end]
                                .lines()
                                .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|value| value.trim().to_owned()))
                                .and_then(|value| value.parse::<usize>().ok())
                                .unwrap_or(0);
                            if data.len() >= end + 4 + length {
                                break;
                            }
                        }
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => return,
                            Ok(read) => data.extend_from_slice(&chunk[..read]),
                        }
                    }
                    let text = String::from_utf8_lossy(&data).to_string();
                    seen.lock().unwrap().push(text.clone());
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
                    if text.contains("slow-model") {
                        for _ in 0..100 {
                            if stream.write_all(b"event: tick\n\n").is_err() {
                                return;
                            }
                            thread::sleep(Duration::from_millis(100));
                        }
                    } else {
                        let _ = stream.write_all(b"event: first\n\n");
                        thread::sleep(Duration::from_millis(400));
                        let _ = stream.write_all(b"event: last\n\n");
                    }
                });
            }
        });
        (base, requests)
    }

    /// The whole path of a provider of another device, with the built program as the helper: the
    /// client on the controller gets a gateway and a token of its own, its request rides a stream
    /// over our ssh and our server drop-in to the helper, the app there serves it as a gateway with
    /// its own key, and the answer streams back. The key never crosses, the token never leaves, the
    /// logs hold no header or body, and losing Control cuts a stream that is open.
    #[test]
    fn a_provider_of_another_device_streams_with_its_key_there_and_losing_control_cuts_it() {
        use crate::{
            providers::{launch::{self, Client}, test_providers, MemoryKeys, ProviderServer},
            remote::peers::testing::{peer as known, ID_A},
        };
        use std::io::Write;
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let Some(user) = crate::remote::access::current_user() else { return };
        let Some(program) = stream_program() else { return };
        let Some(rig) = rig("ps") else { return };
        const KEY: &str = "sk-target-only-key-0123456789";
        const PROMPT: &str = "my-private-prompt-text";

        // The target: a provider server with its key, shared with the controller (ID_A).
        let (base, upstream_requests) = provider_stub();
        let server = ProviderServer {
            id: "p-kimi".into(),
            template: "kimi".into(),
            name: "Kimi".into(),
            icon: "kimi".into(),
            anthropic_url: Some(format!("{base}/anthropic")),
            responses_url: None,
            models: Default::default(),
            port: crate::providers::suggest_port(&[], 0).unwrap(),
            quick_start: false,
            key_header: Default::default(),
            extra_headers: Vec::new(),
            extra_env: Vec::new(),
        }
        .validated(&[], &[])
        .unwrap();
        let target = test_providers(Box::new(MemoryKeys::default()), &rig.base.join("target"));
        target.set_key(&server.id, KEY).unwrap();
        // A server that is off serves nobody, so its gateway runs there.
        target.start(&server).unwrap();
        *rig.provider.lock().unwrap() = Some((target.clone(), server.clone()));
        rig.peers.insert(known(ID_A, "Laptop")).unwrap();
        rig.peers.set_permissions(ID_A, true, false, false, false).unwrap();
        let host = keygen(&rig.base.join("host_key"));
        let forced = format!("HOME='{}' exec '{}' remote --peer {ID_A}", rig.home.display(), program.display());
        let Some(sshd) = server_with(&rig.base, &rig.base.join("host_key"), &rig.identity.public_key, &forced) else { return };
        known_hosts::pin(&rig.layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        let destination = Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap();

        // The controller: what the target shares, and a launch of Claude Code with it.
        let shared = target.shared(&[server.clone()], true);
        assert!(serde_json::to_string(&shared).unwrap().find(&base).is_none(), "no address crosses");
        let stand_in = shared[0].stand_in().unwrap();
        let controller = test_providers(Box::new(MemoryKeys::default()), &rig.base.join("ctl"));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let found = destination.clone();
        let streams = Arc::new(Recording {
            inner: crate::remote::stream::SshStreams::new(rig.layout.clone(), Box::new(move |_| Ok(found.clone()))),
            seen: seen.clone(),
        });
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let opened = lines.clone();
        let open = move |_: &str, line: &str| {
            opened.lock().unwrap().push(line.to_owned());
            Ok(())
        };
        controller
            .launch_device(peer().as_str(), &stand_in, &Client::ClaudeCode, None, "/bin/zsh", crate::providers::Delivery::Open(&open), streams)
            .unwrap();
        let line = lines.lock().unwrap()[0].clone();
        let socket = line.rsplit(' ').next().unwrap().trim_matches('\'').to_owned();
        let plan = launch::receive(Path::new(&socket)).unwrap();
        let env = |name: &str| plan.env.iter().find(|(key, _)| key == name).unwrap().1.clone();
        let token = env("ANTHROPIC_AUTH_TOKEN");
        let port: u16 = env("ANTHROPIC_BASE_URL")["http://127.0.0.1:".len()..].trim_end_matches("/anthropic").parse().unwrap();
        let ask = |model: &str| {
            let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            client.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
            let body = format!(r#"{{"model":"{model}","messages":"{PROMPT}"}}"#);
            write!(
                client,
                "POST /anthropic/v1/messages HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nanthropic-version: 2023-06-01\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            client
        };
        let read_until = |client: &mut std::net::TcpStream, text: &mut String, needle: &str| {
            let mut chunk = [0u8; 4096];
            while !text.contains(needle) {
                match client.read(&mut chunk) {
                    Ok(0) | Err(_) => return false,
                    Ok(read) => text.push_str(&String::from_utf8_lossy(&chunk[..read])),
                }
            }
            true
        };

        // One answer streams: its first event arrives well before its last.
        let started = Instant::now();
        let mut client = ask("kimi-k3");
        let mut answer = String::new();
        assert!(read_until(&mut client, &mut answer, "event: first"), "{answer}");
        let first = started.elapsed();
        assert!(read_until(&mut client, &mut answer, "event: last"), "{answer}");
        let last = started.elapsed();
        eprintln!("first event {first:?}, last {last:?}");
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        assert!(last - first >= Duration::from_millis(300), "the answer came in one piece: {first:?} {last:?}");
        drop(client);
        // The provider got the key of the target, and nothing of the controller's token.
        let upstream = upstream_requests.lock().unwrap()[0].to_ascii_lowercase();
        assert!(upstream.contains(&format!("authorization: bearer {}", KEY.to_ascii_lowercase())), "{upstream}");
        assert!(!upstream.contains(&token.to_ascii_lowercase()), "{upstream}");
        assert!(upstream.contains(PROMPT), "the body reached the provider unchanged");

        // A stream that is open ends when the person at the target turns Control off.
        let mut client = ask("slow-model");
        let mut answer = String::new();
        assert!(read_until(&mut client, &mut answer, "event: tick"), "{answer}");
        let revoked = Instant::now();
        rig.peers.set_permissions(ID_A, false, false, false, false).unwrap();
        rig.app.close_streams(ID_A);
        let mut rest = Vec::new();
        let _ = client.read_to_end(&mut rest);
        eprintln!("cut after {:?}", revoked.elapsed());
        assert!(revoked.elapsed() < Duration::from_secs(5), "the stream outlived the grant");
        // The next request is refused by the target, in our own words.
        let mut client = ask("kimi-k3");
        let mut refused = String::new();
        let _ = client.read_to_string(&mut refused);
        assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");

        // What crossed between the two devices holds the request and the answers, never the key
        // or the token. The logs hold no header and no body.
        let crossed = String::from_utf8_lossy(&seen.lock().unwrap()).to_string();
        assert!(crossed.contains("event: first") && crossed.contains(PROMPT), "{crossed}");
        assert!(!crossed.contains(KEY) && !crossed.contains(&token), "{crossed}");
        assert!(!crossed.to_ascii_lowercase().contains("authorization"), "{crossed}");
        let logs = format!(
            "{}{}{}",
            serde_json::to_string(&rig.log.read()).unwrap(),
            serde_json::to_string(&target.log()).unwrap(),
            serde_json::to_string(&controller.log()).unwrap()
        );
        for secret in [KEY, token.as_str(), PROMPT, "event: first", "anthropic-version"] {
            assert!(!logs.contains(secret), "{secret} in {logs}");
        }
        let streams: Vec<_> = rig.log.read().into_iter().filter(|entry| entry.request == "providerStream").collect();
        assert_eq!(streams.iter().map(|entry| entry.count).sum::<u32>(), 2, "{streams:?}");
        assert!(rig.log.read().iter().any(|entry| entry.request == "providerStreamRefused" && entry.outcome == "notPermitted"));
        assert!(target.log().iter().all(|entry| entry.device.as_deref() == Some(ID_A)));
        assert!(controller.log().iter().any(|entry| entry.device.as_deref() == Some(peer().as_str()) && entry.status == 200));
        // A caller that is not our program is refused at the app socket.
        let mut stranger = std::os::unix::net::UnixStream::connect(rig.layout.socket_file()).unwrap();
        stranger.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        writeln!(stranger, "{}", serde_json::json!({ "hello": { "peer": ID_A, "stream": "provider:p-kimi" } })).unwrap();
        let mut answer = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(&stranger), &mut answer).unwrap();
        assert!(answer.contains("streamCaller"), "{answer}");
        stop_stream_masters(&rig.layout, &destination, &peer(), crate::remote::stream::MAX_MASTERS);
        stop_master(&rig.layout, &destination, &peer()).unwrap();
        controller.stop_all();
        drop(sshd);
    }

    /// The whole path of the Pass-through of another device, with the built program as the helper: a
    /// client on the controller gets a proxy listener and a proxy key of its launch, its CONNECT rides
    /// a stream over our ssh and our server drop-in to the helper, the app there serves it as its
    /// Pass-through, and bytes cross both ways. The key never crosses. Turning the Pass-through off
    /// there cuts an open tunnel, a refused target is a security event without its host, and losing
    /// Control refuses the next one.
    #[test]
    fn a_tunnel_through_the_pass_through_of_another_device_carries_bytes_both_ways_and_ends_when_it_goes_off() {
        use crate::{
            providers::{launch::{self, Client}, test_providers, MemoryKeys},
            remote::peers::testing::{peer as known, ID_A},
        };
        use std::io::Write;
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let Some(user) = crate::remote::access::current_user() else { return };
        let Some(program) = pass_through_program() else { return };
        let Some(rig) = rig("pt") else { return };

        // The target: its Pass-through on, and the controller (ID_A) with Control.
        *rig.pass_through.lock().unwrap() = Some(crate::proxy::TestPassThrough::start(true));
        rig.peers.insert(known(ID_A, "Laptop")).unwrap();
        rig.peers.set_permissions(ID_A, true, false, false, false).unwrap();
        let host = keygen(&rig.base.join("host_key"));
        let forced = format!("HOME='{}' exec '{}' remote --peer {ID_A}", rig.home.display(), program.display());
        let Some(sshd) = server_with(&rig.base, &rig.base.join("host_key"), &rig.identity.public_key, &forced) else { return };
        known_hosts::pin(&rig.layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        let destination = Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap();

        // An upstream on the target's machine: it echoes in upper case, after a greeting.
        let upstream = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in upstream.incoming() {
                let Ok(mut stream) = stream else { break };
                thread::spawn(move || {
                    let _ = stream.write_all(b"hello from upstream\n");
                    let mut chunk = [0u8; 4096];
                    while let Ok(read) = stream.read(&mut chunk) {
                        if read == 0 || stream.write_all(&chunk[..read].to_ascii_uppercase()).is_err() {
                            break;
                        }
                    }
                });
            }
        });

        // The controller: a launch through that Pass-through, as `launch_through_device` opens it.
        let controller = test_providers(Box::new(MemoryKeys::default()), &rig.base.join("ctl"));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let found = destination.clone();
        let streams = Arc::new(Recording {
            inner: crate::remote::stream::SshStreams::new(rig.layout.clone(), Box::new(move |_| Ok(found.clone()))),
            seen: seen.clone(),
        });
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let opened = lines.clone();
        let open = move |_: &str, line: &str| {
            opened.lock().unwrap().push(line.to_owned());
            Ok(())
        };
        controller.launch_pass_through(peer().as_str(), &Client::ClaudeCode, "/bin/zsh", crate::providers::Delivery::Open(&open), streams).unwrap();
        let line = lines.lock().unwrap()[0].clone();
        let socket = line.rsplit(' ').next().unwrap().trim_matches('\'').to_owned();
        let plan = launch::receive(Path::new(&socket)).unwrap();
        let proxy = plan.env.iter().find(|(name, _)| name == "HTTPS_PROXY").unwrap().1.clone();
        let (key, port) = proxy.strip_prefix("http://lw:").unwrap().split_once("@127.0.0.1:").unwrap();
        let (key, port): (String, u16) = (key.to_owned(), port.parse().unwrap());
        let basic = {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.encode(format!("lw:{key}"))
        };
        let tunnel = |target: &str| {
            let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            client.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
            write!(client, "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nProxy-Authorization: Basic {basic}\r\n\r\n").unwrap();
            client
        };
        let read_until = |client: &mut std::net::TcpStream, text: &mut String, needle: &str| {
            let mut chunk = [0u8; 4096];
            while !text.contains(needle) {
                match client.read(&mut chunk) {
                    Ok(0) | Err(_) => return false,
                    Ok(read) => text.push_str(&String::from_utf8_lossy(&chunk[..read])),
                }
            }
            true
        };

        // A tunnel carries bytes both ways.
        let mut client = tunnel(&format!("127.0.0.1:{upstream_port}"));
        let mut text = String::new();
        assert!(read_until(&mut client, &mut text, "hello from upstream\n"), "{text}");
        assert!(text.starts_with("HTTP/1.1 200 Connection Established\r\n\r\n"), "{text}");
        client.write_all(b"ping over ssh").unwrap();
        assert!(read_until(&mut client, &mut text, "PING OVER SSH"), "{text}");
        // Turning the Pass-through off there cuts the open tunnel: off means off for everyone.
        let off = Instant::now();
        drop(rig.pass_through.lock().unwrap().take());
        let mut rest = Vec::new();
        let _ = client.read_to_end(&mut rest);
        assert!(off.elapsed() < Duration::from_secs(5), "the tunnel outlived the Pass-through");
        let mut client = tunnel(&format!("127.0.0.1:{upstream_port}"));
        let mut refused = String::new();
        let _ = client.read_to_string(&mut refused);
        assert!(refused.starts_with("HTTP/1.1 503"), "{refused}");

        // The app's own filter: this machine and its network are no target, and the refusal is a
        // security event with its code only.
        *rig.pass_through.lock().unwrap() = Some(crate::proxy::TestPassThrough::start(false));
        let mut client = tunnel("127.0.0.1:443");
        let mut blocked = String::new();
        let _ = client.read_to_string(&mut blocked);
        assert!(blocked.starts_with("HTTP/1.1 403"), "{blocked}");
        // The host and port stay in the request log in memory, with the name of the device.
        let memory = rig.pass_through.lock().unwrap().as_ref().unwrap().log();
        assert_eq!((memory[0].peer.as_str(), memory[0].target.as_str(), memory[0].outcome), ("Laptop", "127.0.0.1:443", "blocked"));
        // Losing Control refuses the next tunnel at the target.
        rig.peers.set_permissions(ID_A, false, false, false, false).unwrap();
        rig.app.close_streams(ID_A);
        let mut client = tunnel(&format!("127.0.0.1:{upstream_port}"));
        let mut denied = String::new();
        let _ = client.read_to_string(&mut denied);
        assert!(denied.starts_with("HTTP/1.1 403"), "{denied}");

        // The key never crossed, and the logs hold no host of a request.
        let crossed = String::from_utf8_lossy(&seen.lock().unwrap()).to_string();
        assert!(crossed.contains("PING OVER SSH") && crossed.contains("CONNECT 127.0.0.1"), "{crossed}");
        assert!(!crossed.contains(&key) && !crossed.contains(&basic) && !crossed.to_ascii_lowercase().contains("proxy-authorization"), "{crossed}");
        let log = rig.log.read();
        let text = serde_json::to_string(&log).unwrap();
        assert!(!text.contains(&key) && !text.contains("127.0.0.1:"), "{text}");
        let refusals: Vec<_> = log.iter().filter(|entry| entry.request == "passThroughStreamRefused").map(|entry| entry.outcome.clone()).collect();
        for code in ["passThroughOff", "targetBlocked", "notPermitted"] {
            assert!(refusals.iter().any(|outcome| outcome == code), "{code} in {refusals:?}");
        }
        assert!(log.iter().any(|entry| entry.request == "passThroughStream" && entry.outcome == "ok"));
        stop_stream_masters(&rig.layout, &destination, &peer(), crate::remote::stream::MAX_MASTERS);
        stop_master(&rig.layout, &destination, &peer()).unwrap();
        controller.stop_all();
        drop(sshd);
    }

    /// A target with its Pass-through on for any target, an sshd of our own with the built program as
    /// its forced command, and an upstream that greets and then echoes in upper case. Nothing when the
    /// machine or the build cannot run it, with the reason.
    struct PassThroughRig {
        rig: Rig,
        sshd: Server,
        destination: Destination,
        upstream: u16,
    }

    fn pass_through_rig(label: &str) -> Option<PassThroughRig> {
        use crate::remote::peers::testing::{peer as known, ID_A};
        use std::io::Write;
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            eprintln!("skipped: no system ssh and sshd");
            return None;
        }
        let user = crate::remote::access::current_user()?;
        let program = pass_through_program()?;
        let rig = rig(label)?;
        *rig.pass_through.lock().unwrap() = Some(crate::proxy::TestPassThrough::start(true));
        rig.peers.insert(known(ID_A, "Laptop")).unwrap();
        rig.peers.set_permissions(ID_A, true, false, false, false).unwrap();
        let host = keygen(&rig.base.join("host_key"));
        let forced = format!("HOME='{}' exec '{}' remote --peer {ID_A}", rig.home.display(), program.display());
        // The sshd keeps its defaults: 10 sessions on one connection, and 10 handshakes at once.
        let sshd = server_with(&rig.base, &rig.base.join("host_key"), &rig.identity.public_key, &forced)?;
        known_hosts::pin(&rig.layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        let destination = Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let upstream = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                thread::spawn(move || {
                    let _ = stream.write_all(b"hello\n");
                    let mut chunk = [0u8; 4096];
                    while let Ok(read) = stream.read(&mut chunk) {
                        if read == 0 || stream.write_all(&chunk[..read].to_ascii_uppercase()).is_err() {
                            break;
                        }
                    }
                });
            }
        });
        Some(PassThroughRig { rig, sshd, destination, upstream })
    }

    /// One tunnel to the upstream, read up to its greeting. Every read has a limit: a stream that
    /// does not answer in time is closed, so the test never hangs.
    struct Tunnel {
        stream: crate::providers::DeviceStream,
        echoes: mpsc::Receiver<Vec<u8>>,
    }

    impl Tunnel {
        fn open(streams: &crate::remote::stream::SshStreams, upstream: u16) -> Result<Self, String> {
            use crate::providers::{DeviceStreams, StreamTarget};
            let mut stream = streams.open(peer().as_str(), StreamTarget::PassThrough).map_err(str::to_owned)?;
            write!(stream.writer, "CONNECT 127.0.0.1:{upstream} HTTP/1.1\r\nHost: 127.0.0.1:{upstream}\r\n\r\n").map_err(|e| e.to_string())?;
            stream.writer.flush().map_err(|e| e.to_string())?;
            let mut reader = std::mem::replace(&mut stream.reader, Box::new(std::io::empty()));
            let (sender, echoes) = mpsc::channel();
            thread::spawn(move || {
                let mut chunk = [0u8; 4096];
                while let Ok(read) = reader.read(&mut chunk) {
                    if read == 0 || sender.send(chunk[..read].to_vec()).is_err() {
                        break;
                    }
                }
            });
            let mut tunnel = Self { stream, echoes };
            let head = tunnel.read_until(b"hello\n");
            if !head.ends_with(b"hello\n") {
                tunnel.stream.end.close();
                return Err(format!("{:?} ({})", String::from_utf8_lossy(&head), tunnel.stream.end.reason()));
            }
            Ok(tunnel)
        }

        fn read_until(&mut self, needle: &[u8]) -> Vec<u8> {
            let deadline = Instant::now() + Duration::from_secs(15);
            let mut seen = Vec::new();
            while !seen.windows(needle.len()).any(|window| window == needle) {
                match self.echoes.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(bytes) => seen.extend_from_slice(&bytes),
                    Err(_) => break,
                }
            }
            seen
        }

        fn echo(&mut self, text: &str) -> bool {
            self.stream.writer.write_all(text.as_bytes()).and_then(|()| self.stream.writer.flush()).is_ok()
                && String::from_utf8_lossy(&self.read_until(text.to_ascii_uppercase().as_bytes())).contains(&text.to_ascii_uppercase())
        }
    }

    impl Drop for Tunnel {
        fn drop(&mut self) {
            self.stream.end.close();
        }
    }

    /// Chromium opens dozens of tunnels at once. Over one master, sshd refuses every session past its
    /// tenth (`MaxSessions`), and the handshakes that ssh then starts alone pass its 10 at once
    /// (`MaxStartups`). The pool opens a master for each 8 streams, one at a time, so 30 tunnels at
    /// once all get through, and sshd refuses nothing.
    #[test]
    fn thirty_tunnels_at_once_get_through_a_pool_of_masters() {
        use crate::remote::stream::{SshStreams, MAX_MASTERS, SESSIONS_PER_MASTER};
        let Some(PassThroughRig { rig, sshd, destination, upstream }) = pass_through_rig("pool") else { return };
        let found = destination.clone();
        let streams = SshStreams::new(rig.layout.clone(), Box::new(move |_| Ok(found.clone())));
        let tunnels: Vec<Result<Tunnel, String>> = thread::scope(|scope| {
            let handles: Vec<_> = (0..30).map(|_| scope.spawn(|| Tunnel::open(&streams, upstream))).collect();
            handles.into_iter().map(|handle| handle.join().unwrap()).collect()
        });
        let failed: Vec<_> = tunnels.iter().filter_map(|tunnel| tunnel.as_ref().err()).collect();
        assert!(failed.is_empty(), "{failed:?}");
        let mut tunnels: Vec<Tunnel> = tunnels.into_iter().map(Result::unwrap).collect();
        for (index, tunnel) in tunnels.iter_mut().enumerate() {
            assert!(tunnel.echo(&format!("ping {index}\n")), "tunnel {index}");
        }
        let used = streams.used(peer().as_str());
        assert_eq!(used.iter().sum::<usize>(), 30, "{used:?}");
        assert!(used.iter().all(|count| *count <= SESSIONS_PER_MASTER), "{used:?}");
        assert_eq!(used[..4], [8, 8, 8, 6], "the first masters fill first: {used:?}");
        // One login for each master, through our askpass, and none for a stream.
        assert_eq!(rig.answered.load(Ordering::SeqCst), 4);
        let log = fs::read_to_string(&sshd.log).unwrap();
        assert!(!log.contains("no more sessions") && !log.contains("Maxstartups"), "{log}");
        assert_eq!(log.matches("Accepted publickey").count(), 4, "{log}");
        drop(tunnels);
        let deadline = Instant::now() + Duration::from_secs(5);
        while streams.used(peer().as_str()).iter().sum::<usize>() > 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(streams.used(peer().as_str()), [0; MAX_MASTERS]);
        stop_stream_masters(&rig.layout, &destination, &peer(), MAX_MASTERS);
        drop(sshd);
    }

    /// The pool is bounded: past `MAX_MASTERS` full masters the next stream is refused at once, with
    /// a code, and a place that frees takes the next one.
    #[test]
    fn a_full_pool_refuses_with_a_code_and_takes_the_next_after_one_ends() {
        use crate::remote::stream::{SshStreams, MAX_MASTERS, SESSIONS_PER_MASTER};
        let Some(PassThroughRig { rig, sshd, destination, upstream }) = pass_through_rig("full") else { return };
        let found = destination.clone();
        let streams = SshStreams::new(rig.layout.clone(), Box::new(move |_| Ok(found.clone())));
        let all = MAX_MASTERS * SESSIONS_PER_MASTER;
        let mut tunnels: Vec<Tunnel> = (0..all).map(|index| Tunnel::open(&streams, upstream).unwrap_or_else(|why| panic!("{index}: {why}"))).collect();
        assert_eq!(streams.used(peer().as_str()), [SESSIONS_PER_MASTER; MAX_MASTERS]);
        assert_eq!(Tunnel::open(&streams, upstream).err().as_deref(), Some("streamsFull"));
        drop(tunnels.pop());
        let mut next = Tunnel::open(&streams, upstream).unwrap();
        assert!(next.echo("again\n"));
        let log = fs::read_to_string(&sshd.log).unwrap();
        assert!(!log.contains("no more sessions"), "{log}");
        drop((tunnels, next));
        stop_stream_masters(&rig.layout, &destination, &peer(), MAX_MASTERS);
        drop(sshd);
    }

    /// A master that carries a stream stays while data flows, past its idle time. An extra master
    /// whose streams ended closes after that time, and a new stream opens it again.
    #[test]
    fn a_long_stream_outlives_the_idle_time_and_an_idle_extra_master_closes() {
        use crate::remote::stream::{SshStreams, MAX_MASTERS, SESSIONS_PER_MASTER};
        let Some(PassThroughRig { rig, sshd, destination, upstream }) = pass_through_rig("idle") else { return };
        let found = destination.clone();
        // A master with no stream yet counts its idle time too, so a busy machine needs a little.
        let streams = SshStreams::with_persist(rig.layout.clone(), Box::new(move |_| Ok(found.clone())), 2);
        let mut long = Tunnel::open(&streams, upstream).unwrap();
        let mut others: Vec<Tunnel> = (0..SESSIONS_PER_MASTER).map(|_| Tunnel::open(&streams, upstream).unwrap()).collect();
        assert_eq!(streams.used(peer().as_str())[..2], [SESSIONS_PER_MASTER, 1]);
        let first = PoolName::new(&peer(), 0).unwrap();
        let second = PoolName::new(&peer(), 1).unwrap();
        assert!(pool_master_alive(&rig.layout, &destination, &peer(), &second));
        // Only the long one stays, on the first master.
        others.clear();
        let started = Instant::now();
        let mut beats = 0;
        while started.elapsed() < Duration::from_secs(5) {
            assert!(long.echo(&format!("beat {beats}\n")), "the stream was cut after {:?}", started.elapsed());
            beats += 1;
            thread::sleep(Duration::from_millis(250));
        }
        assert!(pool_master_alive(&rig.layout, &destination, &peer(), &first));
        assert!(!pool_master_alive(&rig.layout, &destination, &peer(), &second), "the idle extra master stayed");
        assert_eq!(streams.used(peer().as_str())[..2], [1, 0]);
        // The next streams fill the first master and open the second one again.
        let more: Vec<Tunnel> = (0..SESSIONS_PER_MASTER).map(|_| Tunnel::open(&streams, upstream).unwrap()).collect();
        assert!(pool_master_alive(&rig.layout, &destination, &peer(), &second));
        assert!(long.echo("still here\n"));
        drop((more, long));
        stop_stream_masters(&rig.layout, &destination, &peer(), MAX_MASTERS);
        drop(sshd);
    }

    /// The device key is encrypted, and ssh logs in with it through the askpass of the built app,
    /// run by our own ssh. A caller that is not ours gets nothing, and that is a security event. The
    /// passphrase is in no argument, no environment variable, and no log.
    #[test]
    fn the_encrypted_device_key_logs_in_through_our_askpass_only() {
        use crate::remote::{askpass, device_key};
        use std::io::Write;
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let Some(user) = crate::remote::access::current_user() else { return };
        let Some(rig) = rig("ask") else { return };
        let (base, remote, layout, identity, log) = (&rig.base, &rig.remote, &rig.layout, &rig.identity, &rig.log);
        assert!(device_key::is_sealed(&layout.private_key()).unwrap());
        let passphrase = device_key::store().get(identity.device_id.as_str()).unwrap().unwrap();
        let host = keygen(&base.join("host_key"));
        let Some(sshd) = server(base, &base.join("host_key"), &identity.public_key) else { return };
        known_hosts::pin(layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        let destination = Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap();
        // The passphrase is in no argument and no variable of the command.
        let command = build(layout, &destination, &peer(), Mode::Try).unwrap();
        let secret = passphrase.as_str();
        assert!(command.get_args().all(|arg| !arg.to_string_lossy().contains(secret)));
        assert!(command.get_envs().all(|(name, value)| {
            !name.to_string_lossy().contains(secret) && value.is_none_or(|value| !value.to_string_lossy().contains(secret))
        }));
        assert_eq!(try_address(layout, &destination, &peer()), Ok(()));
        let accepted = fs::read_to_string(&sshd.log).unwrap();
        assert_eq!(accepted.matches("Accepted publickey").count(), 1, "{accepted}");
        // This test is not our program under our ssh, so the app answers it nothing.
        let mut stream = std::os::unix::net::UnixStream::connect(layout.socket_file()).unwrap();
        // Before the hello: once the server has answered and closed, macOS refuses socket options.
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let prompt = askpass::expected_prompt(&layout.private_key());
        writeln!(stream, "{}", serde_json::json!({ "hello": { "askpass": prompt } })).unwrap();
        let mut answer = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(&stream), &mut answer).unwrap();
        assert!(answer.contains("askpassCaller") && !answer.contains(secret), "{answer}");
        let entries = log.read();
        assert!(entries.iter().any(|entry| entry.request == "askpassRefused" && entry.outcome == "askpassCaller"));
        // No file of the app holds the passphrase.
        for entry in fs::read_dir(remote).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let bytes = fs::read(&path).unwrap_or_default();
                assert!(!String::from_utf8_lossy(&bytes).contains(secret), "{}", path.display());
            }
        }
        drop(sshd);
    }

    /// A shared connection opens the key once: the second request goes over the master and asks
    /// for nothing.
    #[test]
    fn the_master_connection_asks_for_the_passphrase_once() {
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let Some(user) = crate::remote::access::current_user() else { return };
        let Some(rig) = rig("cm") else { return };
        let host = keygen(&rig.base.join("host_key"));
        let Some(sshd) = server(&rig.base, &rig.base.join("host_key"), &rig.identity.public_key) else { return };
        known_hosts::pin(&rig.layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        let destination = Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap();
        for _ in 0..2 {
            let call = command(&rig.layout, &destination, &peer(), RemoteCommand::Dispatch).unwrap();
            run(call, b"", Duration::from_secs(20)).unwrap();
        }
        assert!(master_alive(&rig.layout, &destination, &peer()));
        assert_eq!(rig.answered.load(Ordering::SeqCst), 1);
        let log = fs::read_to_string(&sshd.log).unwrap();
        assert_eq!(log.matches("Accepted publickey").count(), 1, "{log}");
        stop_master(&rig.layout, &destination, &peer()).unwrap();
    }

    /// The terminal is not the app, so its ssh never gets the passphrase. It attaches to the master
    /// that the app opened for its session, and without that master it fails at once, asking
    /// nothing. Each session has its own master, so closing one leaves the other.
    #[test]
    fn a_terminal_shell_rides_on_the_master_of_its_own_session() {
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let Some(user) = crate::remote::access::current_user() else { return };
        let Some(rig) = rig("sh") else { return };
        let host = keygen(&rig.base.join("host_key"));
        let Some(sshd) = server(&rig.base, &rig.base.join("host_key"), &rig.identity.public_key) else { return };
        known_hosts::pin(&rig.layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        let destination = Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap();
        // The terminal's command: batch mode and no askpass of ours.
        let terminal = |name: &ShellName| {
            let command = shell_command(&rig.layout, &destination, &peer(), name).unwrap();
            assert!(command.get_envs().all(|(name, _)| name != "SSH_ASKPASS"));
            assert!(!command.get_args().any(|arg| arg == "BatchMode=no"));
            execute(command, b"", Duration::from_secs(20)).unwrap()
        };
        let first = ShellName::random().unwrap();
        let second = ShellName::random().unwrap();
        assert_ne!(first, second);
        let started = Instant::now();
        let without = terminal(&first);
        eprintln!("without a master: {:?}", started.elapsed());
        assert!(!without.success && !without.timed_out, "no master, so no shell");
        assert_eq!(rig.answered.load(Ordering::SeqCst), 0);
        let started = Instant::now();
        open_shell_master(&rig.layout, &destination, &peer(), &first).unwrap();
        eprintln!("shell master: {:?}", started.elapsed());
        open_shell_master(&rig.layout, &destination, &peer(), &second).unwrap();
        assert_eq!(rig.answered.load(Ordering::SeqCst), 2);
        let with = terminal(&first);
        assert!(with.success, "{}", with.stderr);
        assert_eq!(rig.answered.load(Ordering::SeqCst), 2);
        // The shell masters are not the master of the other requests.
        assert!(!master_alive(&rig.layout, &destination, &peer()));
        let control = rig.layout.control_dir().unwrap();
        close_shell_master(&rig.layout, &destination, &peer(), &first);
        thread::sleep(Duration::from_millis(200));
        assert!(!control.join(first.as_str()).exists(), "the closed master is gone");
        assert!(check_own_socket(&control.join(second.as_str())).is_ok(), "the other session stays");
        assert!(terminal(&second).success);
        close_shell_master(&rig.layout, &destination, &peer(), &second);
    }

    /// The whole terminal path with the built program: a token that the app issued opens the
    /// session, the program attaches, and the app closes the master when it ends. A token works
    /// once, and a caller that is not our program is refused.
    #[test]
    fn our_program_attaches_with_a_token_once_and_the_master_closes_after() {
        use std::io::Write;
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let Some(user) = crate::remote::access::current_user() else { return };
        let Some(rig) = rig("at") else { return };
        let host = keygen(&rig.base.join("host_key"));
        let Some(sshd) = server(&rig.base, &rig.base.join("host_key"), &rig.identity.public_key) else { return };
        known_hosts::pin(&rig.layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        *rig.destination.lock().unwrap() = Some(Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap());
        let program = crate::remote::askpass::program().unwrap();
        let run = |token: &str| {
            let mut command = Command::new(&program);
            command
                .args([crate::remote::attach::WORD, peer().as_str(), token])
                .env_clear()
                .env("HOME", &rig.home)
                .env("PATH", "/usr/bin:/bin")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let done = execute(command, b"", Duration::from_secs(30)).unwrap();
            assert!(!done.timed_out, "the program did not end");
            done
        };
        let token = rig.tokens.issue(&peer(), Duration::from_secs(60)).unwrap();
        let done = run(&token);
        assert!(done.success, "{}", done.stderr);
        assert_eq!(rig.answered.load(Ordering::SeqCst), 1);
        // The app closed that master when the program ended.
        let until = Instant::now() + Duration::from_secs(5);
        while rig.closed.lock().unwrap().is_empty() && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        let closed = rig.closed.lock().unwrap().clone();
        assert_eq!(closed.len(), 1);
        thread::sleep(Duration::from_millis(200));
        assert!(!rig.layout.control_dir().unwrap().join(closed[0].as_str()).exists());
        // The same token again, and a made-up one, open nothing.
        assert!(!run(&token).success);
        assert!(!run(&"0".repeat(32)).success);
        assert_eq!(rig.answered.load(Ordering::SeqCst), 1);
        // This test is not our program: a fresh token is refused to it.
        let fresh = rig.tokens.issue(&peer(), Duration::from_secs(60)).unwrap();
        let mut stream = std::os::unix::net::UnixStream::connect(rig.layout.socket_file()).unwrap();
        // Before the hello: once the server has answered and closed, macOS refuses socket options.
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        writeln!(stream, "{}", serde_json::json!({ "hello": { "attach": { "peer": peer().as_str(), "token": fresh } } })).unwrap();
        let mut answer = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(&stream), &mut answer).unwrap();
        assert!(answer.contains("shellCaller"), "{answer}");
        let refusals: Vec<String> = rig.log.read().into_iter().filter(|entry| entry.request == "shellAttachRefused").map(|entry| entry.outcome).collect();
        assert!(refusals.contains(&"shellTokenInvalid".to_owned()) && refusals.contains(&"shellCaller".to_owned()), "{refusals:?}");
        let log = fs::read_to_string(&sshd.log).unwrap();
        assert_eq!(log.matches("Accepted publickey").count(), 1, "{log}");
    }
}
