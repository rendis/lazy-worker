//! The system SSH client, run with a configuration of our own.
//!
//! Every call passes `-F` with a file of ours, so nothing in `~/.ssh/config` or `/etc/ssh` is read.
//! Every user of the Mac can read the arguments in the process list, so none names a device, an
//! account, or a service. The host is an alias (`lw-<device id>`), and its block in a host file of
//! ours (`HostFile`) says where it goes, from a validated `Destination` only. The remote command is
//! always `lw` (`wire::REMOTE_WORD`), and what the session is for travels as its first line
//! (`wire::Opening`), inside the encrypted session. `--` stands before the alias.

use super::{
    destination::Destination,
    identity::DeviceId,
    known_hosts,
    wire::{Opening, REMOTE_WORD},
    write_temp, Layout,
};
use std::{
    collections::HashMap,
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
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

/// What the remote side runs. What it is for goes in the first line of the session, never in an
/// argument, and never comes from the caller's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteCommand {
    Dispatch,
    Pair,
    /// A full shell, on a connection of its own (`shell_command`). The target honours it only while
    /// the user there has granted it, in a terminal that its helper opens: no call of ours asks sshd
    /// for one.
    Shell,
    /// One link to a named service of the target, such as a provider server, which carries many
    /// streams (`super::mux`). Its name is in the first line, from `stream_command` only. The target
    /// honours it only while the peer has Control there.
    Stream,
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
    /// Only the tests ask whether a master is alive: the reach check logs in anew each time.
    #[cfg_attr(not(test), allow(dead_code))]
    ControlCheck,
    /// Open a dispatch session that sends nothing, on a connection of its own. It proves the host
    /// key and our key, and it never rides on a master that another address made.
    Try,
    /// Print the settings that would apply, and connect to nothing.
    PrintConfig(Profile),
}

impl Mode {
    fn profile(self) -> Profile {
        match self {
            Self::Remote(RemoteCommand::Pair) => Profile::Pairing,
            Self::PrintConfig(profile) => profile,
            Self::Remote(RemoteCommand::Dispatch | RemoteCommand::Shell | RemoteCommand::Stream)
            | Self::ControlExit
            | Self::ControlCheck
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
    // The same arguments as a real call, with the candidate as the file. It has no host block,
    // which only adds options that every OpenSSH knows.
    let host = HostFile { alias: "lw-probe".to_owned(), path: candidate.to_owned(), temporary: false };
    let done = execute(build(layout, &host, &peer, Mode::PrintConfig(profile))?, &[], Duration::from_secs(5))?;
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
    let mut command = crate::spawn::command(program);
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

/// The config file of one host alias: its block, then our config. The block says where the alias
/// goes (`HostName`, `User`, `Port`), names the pinned key (`HostKeyAlias`), and keeps a Bonjour
/// name on IPv4, so none of it is an argument. A device has one file, `lw-<device id>`, written
/// again when the address of a call that connects changes, and removed with the device
/// (`forget_host`). A try and a pairing each get a file of their own under a random alias
/// (`lw-<random id>`), removed when it is dropped, so an address on trial never changes where the
/// calls of the device go, and two tries never share one.
pub struct HostFile {
    alias: String,
    path: PathBuf,
    temporary: bool,
}

impl HostFile {
    /// The file of a device. A call that connects writes its destination there. One that only
    /// talks to a master (`-O`) keeps the file as it is, so it never moves a link that is opening.
    fn device(layout: &Layout, destination: &Destination, peer: &DeviceId, mode: Mode) -> Result<Self, &'static str> {
        let alias = known_hosts::alias(peer);
        let path = layout.hosts_dir().join(&alias);
        if matches!(mode, Mode::ControlCheck | Mode::ControlExit) && path.is_file() {
            return Ok(Self { alias, path, temporary: false });
        }
        Self::write(layout, mode.profile(), alias, destination, peer, false)
    }

    /// A file of its own for one try or one pairing, removed when it is dropped. Its alias is a
    /// random id in the form of a device's, so the process list cannot tell either from a device.
    fn temporary(layout: &Layout, destination: &Destination, peer: &DeviceId, mode: Mode) -> Result<Self, &'static str> {
        let alias = known_hosts::alias(&super::identity::random_id()?);
        Self::write(layout, mode.profile(), alias, destination, peer, true)
    }

    /// Writes the block and the config of `profile` in one step, when it changed. The config of the
    /// profile is written first when it is missing.
    fn write(layout: &Layout, profile: Profile, alias: String, destination: &Destination, peer: &DeviceId, temporary: bool) -> Result<Self, &'static str> {
        let directory = layout.hosts_dir();
        super::ensure_private_dir(&directory)?;
        let base = match profile {
            Profile::Device => layout.config_file(),
            Profile::Pairing => layout.pairing_config_file(),
        };
        let config = match fs::read_to_string(&base) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                write_profile(layout, profile)?;
                fs::read_to_string(&base).map_err(|_| "remoteIo")?
            }
            Err(_) => return Err("remoteIo"),
        };
        let block = host_block(&alias, destination.host(), destination.user(), destination.port(), &known_hosts::alias(peer))?;
        let text = block + &config;
        let path = directory.join(&alias);
        if fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
            super::write_atomic(&path, text.as_bytes())?;
        }
        Ok(Self { alias, path, temporary })
    }
}

impl Drop for HostFile {
    fn drop(&mut self) {
        if self.temporary {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// The block of one alias. Each value must be one plain word of `[A-Za-z0-9._:%-]` that does not
/// start with `-`, so none can end the line, open a quote, start a comment, or be a pattern. A
/// validated `Destination` always is; the check stays so that no other value can add a line. `%`
/// is doubled in `HostName`, where ssh expands `%` tokens, and refused elsewhere.
fn host_block(alias: &str, host: &str, user: &str, port: u16, key_alias: &str) -> Result<String, &'static str> {
    let plain = |value: &str, percent: bool| {
        (1..=255).contains(&value.len())
            && !value.starts_with('-')
            && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b':' | b'-') || (percent && byte == b'%'))
    };
    if port == 0 || !plain(alias, false) || !plain(host, true) || !plain(user, false) || !plain(key_alias, false) {
        return Err("destinationInvalid");
    }
    let mut text = format!(
        "Host {alias}\n    HostName {}\n    User {user}\n    Port {port}\n    HostKeyAlias {key_alias}\n",
        host.replace('%', "%%")
    );
    // A `.local` name often resolves to an IPv6 link-local address first. The `from=` of the key on
    // the other device never matches that address, so these names connect over IPv4 only. The config
    // of every profile says it too.
    if is_local_name(host) {
        text.push_str("    AddressFamily inet\n");
    }
    Ok(text)
}

/// Removes the host file of a device, when the device is removed.
pub fn forget_host(layout: &Layout, peer: &DeviceId) {
    let _ = fs::remove_file(layout.hosts_dir().join(known_hosts::alias(peer)));
}

/// Removes every host file that is not the file of one of `devices`: the file of a try or a
/// pairing that a crash left behind, and the file of a device that is gone. Run it at launch,
/// before any call, so no try or pairing is open.
pub fn sweep_hosts(layout: &Layout, devices: &[DeviceId]) {
    let Ok(entries) = fs::read_dir(layout.hosts_dir()) else { return };
    let kept: Vec<String> = devices.iter().map(known_hosts::alias).collect();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !kept.iter().any(|alias| name.to_str() == Some(alias.as_str())) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// One ssh call of ours and the first line that it sends. Keep it until that ssh ends: the host
/// file of a pairing goes with it.
pub struct Call {
    command: Command,
    opening: Opening,
    _host: HostFile,
}

impl Call {
    /// Starts ssh and puts the first line on its input. A failed write leaves the reason to ssh,
    /// whose stderr says it.
    pub fn spawn(&mut self) -> Result<std::process::Child, &'static str> {
        let mut child = self.command.spawn().map_err(|_| "sshFailed")?;
        if let Some(stdin) = child.stdin.as_mut() {
            let _ = stdin.write_all(self.opening.line().as_bytes());
        }
        Ok(child)
    }

    #[cfg(test)]
    pub fn args(&self) -> Vec<String> {
        self.command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect()
    }
}

fn build(layout: &Layout, host: &HostFile, peer: &DeviceId, mode: Mode) -> Result<Command, &'static str> {
    let profile = mode.profile();
    let mut command = tool(SSH);
    // The calls that may log in with the device key. Every other call reuses a master or connects
    // to nothing, so it stays in batch mode and gets no askpass.
    let logs_in = matches!(
        mode,
        Mode::Remote(RemoteCommand::Dispatch | RemoteCommand::Stream | RemoteCommand::Shell) | Mode::Try
    );
    if logs_in {
        super::askpass::configure(&mut command, &layout.socket_file());
    }
    // The host file holds the host key alias, the address, the account, and the port.
    command.arg("-F").arg(&host.path);
    // One socket per peer, so a live master never carries a request meant for another device
    // that took over the address. The name is the validated id, with no `%` token in it. A
    // pairing shares no connection.
    // A try has a connection of its own, so a live master never answers for another address.
    // A link (`stream`) has a connection of its own as well: it is one session that lives long and
    // carries all the connections of one service (`super::mux`), so it never shares a master.
    // A shell has one too: the line of the key and the grant are checked when a connection is made,
    // so a shared one could carry a shell that a grant no longer allows.
    let own_connection = matches!(mode, Mode::Try | Mode::Remote(RemoteCommand::Stream | RemoteCommand::Shell));
    if let (Profile::Device, Some(directory), false) = (profile, layout.control_dir(), own_connection) {
        command.arg("-o").arg(format!("ControlPath={}", quote(directory, &format!("/{}", peer.as_str()))?));
    }
    if logs_in {
        command.args(["-o", "BatchMode=no"]);
    }
    match mode {
        Mode::Remote(RemoteCommand::Stream | RemoteCommand::Shell) => {
            // It connects alone and never becomes a master. The session carries any bytes, and no
            // tilde in them is an escape of ssh.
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
    command.arg("--").arg(&host.alias);
    match mode {
        Mode::Remote(_) | Mode::Try => {
            command.arg(REMOTE_WORD);
        }
        Mode::ControlExit | Mode::ControlCheck | Mode::PrintConfig(_) => {}
    }
    Ok(command)
}

/// The host file of a device and the command of `mode` on it.
fn device_command(layout: &Layout, destination: &Destination, peer: &DeviceId, mode: Mode) -> Result<(HostFile, Command), &'static str> {
    let host = HostFile::device(layout, destination, peer, mode)?;
    let command = build(layout, &host, peer, mode)?;
    Ok((host, command))
}

/// True while a multiplexing master for this peer is alive. It sends nothing over the network.
#[cfg(test)]
pub fn master_alive(layout: &Layout, destination: &Destination, peer: &DeviceId) -> bool {
    if layout.control_dir().is_none() {
        return false;
    }
    device_command(layout, destination, peer, Mode::ControlCheck)
        .and_then(|(_host, command)| execute(command, &[], Duration::from_secs(5)))
        .is_ok_and(|done| done.success)
}

/// Tries one address of a peer: a dispatch session that sends only its first line, on a connection
/// of its own, through a host file of its own that goes after the try. A host whose key is not the
/// pinned one fails in the key exchange, before our key is offered. `Ok` means that the pinned host
/// key matched and our key got in. The helper there may still say that its app is not running,
/// which is a working link all the same.
pub fn try_address(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
) -> Result<(), &'static str> {
    let host = HostFile::temporary(layout, destination, peer, Mode::Try)?;
    let done = execute(build(layout, &host, peer, Mode::Try)?, Opening::Dispatch.line().as_bytes(), TRY_TIMEOUT)?;
    drop(host);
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

/// The call that runs a dispatch session or a pairing on the destination. Data travels on stdin,
/// after the first line. A pairing has a host file of its own, for the pin of this pairing, which
/// goes with the call. A link needs its name, so it has `stream_command`.
pub fn command(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
    remote: RemoteCommand,
) -> Result<Call, &'static str> {
    let mode = Mode::Remote(remote);
    let (host, opening) = match remote {
        RemoteCommand::Dispatch => (HostFile::device(layout, destination, peer, mode)?, Opening::Dispatch),
        RemoteCommand::Pair => (HostFile::temporary(layout, destination, peer, mode)?, Opening::Pair),
        RemoteCommand::Stream | RemoteCommand::Shell => return Err("commandNotAllowed"),
    };
    let command = build(layout, &host, peer, mode)?;
    Ok(Call { command, opening, _host: host })
}

/// The call that opens one link to a named service of the destination, on a connection of its
/// own. The name comes from a validated `StreamName` only, in the first line.
pub fn stream_command(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
    name: &super::stream::StreamName,
) -> Result<Call, &'static str> {
    let mode = Mode::Remote(RemoteCommand::Stream);
    let (host, command) = device_command(layout, destination, peer, mode)?;
    Ok(Call { command, opening: Opening::Stream(name.clone()), _host: host })
}

/// The call that opens one full shell on the destination, on a connection of its own, so the
/// target checks the key line and the grant when it connects and no shared master carries it. The
/// app starts it and logs in through its askpass. The session asks for no terminal: the helper there
/// opens its own, and the rest of the session is the frames of `super::terminal`.
pub fn shell_command(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
) -> Result<Call, &'static str> {
    let (host, command) = device_command(layout, destination, peer, Mode::Remote(RemoteCommand::Shell))?;
    Ok(Call { command, opening: Opening::Shell, _host: host })
}

/// Closes the multiplexing master of a destination, for example when its device is removed.
/// Succeeds when there is none.
pub fn stop_master(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
) -> Result<(), &'static str> {
    let (_host, command) = device_command(layout, destination, peer, Mode::ControlExit)?;
    let done = execute(command, &[], Duration::from_secs(5))?;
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
    } else if has("connection refused") {
        // The host answers, but nothing listens on its SSH port: remote access is off there.
        "sshRefused"
    } else if has("no route to host")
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

    /// A host file that names `alias`, as the argument tests see it. Nothing is written.
    fn host(alias: &str) -> HostFile {
        HostFile { alias: alias.to_owned(), path: PathBuf::from(format!("/r s/hosts/{alias}")), temporary: false }
    }

    fn device_host() -> HostFile {
        host(&format!("lw-{}", "ab".repeat(16)))
    }

    fn args_of(layout: &Layout, host: &HostFile, mode: Mode) -> Vec<String> {
        build(layout, host, &peer(), mode).unwrap().get_args().map(|arg| arg.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn a_try_and_a_master_check_have_their_own_arguments() {
        let layout = layout_at("/r s", Some("/tmp/lw-501"));
        let tried = args_of(&layout, &host("lw-0123"), Mode::Try);
        // Its own connection and its own host block: no socket path, no master, and the one word.
        assert!(!tried.iter().any(|arg| arg.starts_with("ControlPath")), "{tried:?}");
        assert!(tried.windows(2).any(|pair| pair == ["-o", "ControlMaster=no"]));
        assert!(tried.windows(2).any(|pair| pair == ["-F", "/r s/hosts/lw-0123"]));
        assert!(tried.ends_with(&["--".into(), "lw-0123".into(), "lw".into()]), "{tried:?}");
        let checked = args_of(&layout, &device_host(), Mode::ControlCheck);
        assert!(checked.iter().any(|arg| arg.starts_with("ControlPath=")));
        assert!(checked.windows(2).any(|pair| pair == ["-O", "check"]));
        assert_eq!(checked.last(), Some(&format!("lw-{}", "ab".repeat(16))));
    }

    #[test]
    fn a_host_block_holds_the_destination_and_no_value_can_add_a_line() {
        let key = format!("lw-{}", "ab".repeat(16));
        assert_eq!(
            host_block(&key, "studio.local", "me", 22, &key).unwrap(),
            format!("Host {key}\n    HostName studio.local\n    User me\n    Port 22\n    HostKeyAlias {key}\n    AddressFamily inet\n")
        );
        // A token sign is doubled where ssh expands it, and other addresses stay on the config of the profile.
        assert_eq!(
            host_block("lw-1", "fe80::1%en0", "me", 2222, &key).unwrap(),
            format!("Host lw-1\n    HostName fe80::1%%en0\n    User me\n    Port 2222\n    HostKeyAlias {key}\n")
        );
        for (alias, host, user) in [
            ("lw-a\n    ProxyCommand sh", "studio.local", "me"),
            ("lw-a", "studio.local\n    ProxyCommand sh -c id", "me"),
            ("lw-a", "studio.local", "me\nHost *\n    ProxyCommand sh"),
            ("lw-a", "studio.local\rProxyCommand x", "me"),
            ("lw-a", "studio.local ProxyCommand=x", "me"),
            ("lw-a", "studio.local\tx", "me"),
            ("lw-a", "\"studio.local\"", "me"),
            ("lw-a", "studio.local#x", "me"),
            ("lw-a", "-oProxyCommand=x", "me"),
            ("lw-a", "", "me"),
            ("lw-a", "studio.local", ""),
            ("lw-a", "studio.local", "m%e"),
            ("lw-*", "studio.local", "me"),
            ("!lw-a", "studio.local", "me"),
            ("lw-a", "studio.local", "me=x"),
            ("lw-a", "studio.local\0", "me"),
            ("lw-a", &"a".repeat(256), "me"),
        ] {
            assert_eq!(host_block(alias, host, user, 22, &key), Err("destinationInvalid"), "{alias:?} {host:?} {user:?}");
        }
        assert_eq!(host_block("lw-a", "studio.local", "me", 0, &key), Err("destinationInvalid"));
        assert_eq!(host_block("lw-a", "studio.local", "me", 22, "lw-a\nProxyCommand x"), Err("destinationInvalid"));
    }

    /// The process list of either Mac shows no device name, account, address, port, or service in
    /// any call: only the alias and the one word.
    #[test]
    fn no_argument_names_the_device_the_account_or_the_service() {
        let base = scratch("argv");
        let remote = base.join("remote");
        ensure_private_dir(&remote).unwrap();
        let layout = Layout::for_paths(remote.clone(), Some(base.join("c")));
        // The config of each profile is there, so writing a host file asks nothing of ssh.
        fs::write(layout.config_file(), "Host *\n    BatchMode yes\n").unwrap();
        fs::write(layout.pairing_config_file(), "Host *\n    BatchMode yes\n").unwrap();
        let destination = Destination::parse("cristobal@macbook-cristobal-nakama.local:2222").unwrap();
        let secret = ["cristobal", "macbook", "nakama", "2222", "dispatch", "pair", "stream", "mux", "screen", "passthrough", "provider", "hub", "shell", "-l", "-p"];
        let check = |args: Vec<String>, what: &str| {
            for arg in &args {
                for word in secret {
                    assert!(!arg.contains(word), "{what}: {word} in {arg:?} of {args:?}");
                }
            }
        };
        let names = ["mux:screen", "mux:passthrough", "mux:provider:p-kimi", "mux:hub:passthrough", "mux:hub:provider:p-kimi"];
        for name in names {
            let call = stream_command(&layout, &destination, &peer(), &crate::remote::stream::StreamName::parse(name).unwrap()).unwrap();
            assert!(call.args().ends_with(&["--".into(), format!("lw-{}", "ab".repeat(16)), "lw".into()]));
            check(call.args(), name);
            assert_eq!(call.opening, Opening::Stream(crate::remote::stream::StreamName::parse(name).unwrap()));
        }
        for remote in [RemoteCommand::Dispatch, RemoteCommand::Pair] {
            let call = command(&layout, &destination, &peer(), remote).unwrap();
            check(call.args(), &format!("{remote:?}"));
            assert_eq!(call.args().last().map(String::as_str), Some("lw"));
        }
        let shell = shell_command(&layout, &destination, &peer()).unwrap();
        check(shell.args(), "shell");
        assert_eq!(shell.opening, Opening::Shell);
        for mode in [Mode::ControlCheck, Mode::ControlExit] {
            let (_host, command) = device_command(&layout, &destination, &peer(), mode).unwrap();
            check(command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect(), "master");
        }
        // The destination is in the private host file of the device, and nowhere else.
        let file = layout.hosts_dir().join(format!("lw-{}", "ab".repeat(16)));
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.starts_with(&format!("Host lw-{}\n    HostName macbook-cristobal-nakama.local\n    User cristobal\n    Port 2222\n", "ab".repeat(16))), "{text}");
        assert!(text.ends_with("Host *\n    BatchMode yes\n"), "{text}");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(layout.hosts_dir()).unwrap().permissions().mode() & 0o777, 0o700);
        fs::remove_dir_all(base).unwrap();
    }

    /// At launch, the host file of a try or a pairing that a crash left behind goes, and so does the
    /// file of a device that is gone. The file of each device that is kept stays as it is.
    #[test]
    fn the_sweep_at_launch_keeps_only_the_host_files_of_current_devices() {
        let base = scratch("sweep");
        let remote = base.join("remote");
        ensure_private_dir(&remote).unwrap();
        let layout = Layout::for_paths(remote, None);
        fs::write(layout.config_file(), "Host *\n    BatchMode yes\n").unwrap();
        fs::write(layout.pairing_config_file(), "Host *\n    IdentityFile pair\n").unwrap();
        let destination = Destination::parse("me@studio.local").unwrap();
        let gone = DeviceId::parse(&"cd".repeat(16)).unwrap();
        let kept = HostFile::device(&layout, &destination, &peer(), Mode::Remote(RemoteCommand::Dispatch)).unwrap();
        let saved = fs::read(&kept.path).unwrap();
        drop(HostFile::device(&layout, &destination, &gone, Mode::Remote(RemoteCommand::Dispatch)).unwrap());
        // A try and a pairing that a crash ended: their files were never dropped.
        std::mem::forget(HostFile::temporary(&layout, &destination, &peer(), Mode::Try).unwrap());
        std::mem::forget(HostFile::temporary(&layout, &destination, &peer(), Mode::Remote(RemoteCommand::Pair)).unwrap());
        fs::write(layout.hosts_dir().join("stray"), "x").unwrap();
        assert_eq!(fs::read_dir(layout.hosts_dir()).unwrap().count(), 5);
        sweep_hosts(&layout, &[peer()]);
        let left: Vec<_> = fs::read_dir(layout.hosts_dir()).unwrap().map(|entry| entry.unwrap().path()).collect();
        assert_eq!(left, [kept.path.clone()]);
        assert_eq!(fs::read(&kept.path).unwrap(), saved);
        // No devices: nothing stays. No folder: nothing to do.
        sweep_hosts(&layout, &[]);
        assert_eq!(fs::read_dir(layout.hosts_dir()).unwrap().count(), 0);
        fs::remove_dir_all(layout.hosts_dir()).unwrap();
        sweep_hosts(&layout, &[peer()]);
        fs::remove_dir_all(base).unwrap();
    }

    /// A trial address and a pairing never touch the host file of the device, so its calls keep
    /// going where they went, and each has a file of its own that goes when it ends.
    #[test]
    fn a_try_and_a_pairing_have_host_files_of_their_own_that_go_after() {
        let base = scratch("hosts");
        let remote = base.join("remote");
        ensure_private_dir(&remote).unwrap();
        let layout = Layout::for_paths(remote, None);
        fs::write(layout.config_file(), "Host *\n    BatchMode yes\n").unwrap();
        fs::write(layout.pairing_config_file(), "Host *\n    IdentityFile pair\n").unwrap();
        let home = Destination::parse("me@studio.local").unwrap();
        let trial = Destination::parse("me@10.0.0.9").unwrap();
        let device = HostFile::device(&layout, &home, &peer(), Mode::Remote(RemoteCommand::Dispatch)).unwrap();
        let saved = fs::read_to_string(&device.path).unwrap();
        let first = HostFile::temporary(&layout, &trial, &peer(), Mode::Try).unwrap();
        let second = HostFile::temporary(&layout, &trial, &peer(), Mode::Try).unwrap();
        assert_ne!(first.alias, second.alias);
        assert!(first.alias.starts_with("lw-") && first.alias.len() == "lw-".len() + 32 && DeviceId::parse(&first.alias[3..]).is_ok());
        let text = fs::read_to_string(&first.path).unwrap();
        // Its own alias and address, the pinned key of the device, and the config of the device.
        assert!(text.starts_with(&format!("Host {}\n    HostName 10.0.0.9\n", first.alias)), "{text}");
        assert!(text.contains(&format!("    HostKeyAlias lw-{}\n", "ab".repeat(16))) && text.ends_with("BatchMode yes\n"), "{text}");
        assert_eq!(fs::read_to_string(&device.path).unwrap(), saved);
        let (one, two) = (first.path.clone(), second.path.clone());
        drop(first);
        assert!(!one.exists() && two.exists());
        drop(second);
        assert!(!two.exists());
        // A pairing reads the config of the pairing key.
        let pairing = HostFile::temporary(&layout, &trial, &peer(), Mode::Remote(RemoteCommand::Pair)).unwrap();
        assert!(DeviceId::parse(&pairing.alias[3..]).is_ok());
        assert!(fs::read_to_string(&pairing.path).unwrap().ends_with("IdentityFile pair\n"));
        let path = pairing.path.clone();
        drop(pairing);
        assert!(!path.exists());
        // A check of the master keeps the file as it is; a call that connects writes its address.
        let (_h, _c) = device_command(&layout, &trial, &peer(), Mode::ControlCheck).unwrap();
        assert_eq!(fs::read_to_string(&device.path).unwrap(), saved);
        let (_h, _c) = device_command(&layout, &trial, &peer(), Mode::Remote(RemoteCommand::Stream)).unwrap();
        assert!(fs::read_to_string(&device.path).unwrap().contains("HostName 10.0.0.9\n"));
        drop(device);
        // The device file stays until the device is removed.
        assert!(layout.hosts_dir().join(format!("lw-{}", "ab".repeat(16))).exists());
        forget_host(&layout, &peer());
        assert_eq!(fs::read_dir(layout.hosts_dir()).unwrap().count(), 0);
        fs::remove_dir_all(base).unwrap();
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
        let device = device_host();
        let alias = format!("lw-{}", "ab".repeat(16));
        let expect = |middle: &[&str], word: Option<&str>| -> Vec<String> {
            let mut all: Vec<String> = vec!["-F".into(), format!("/r s/hosts/{alias}"), "-o".into()];
            all.push(format!("ControlPath=\"/tmp/lw-501/{}\"", "ab".repeat(16)));
            all.extend(middle.iter().map(|s| s.to_string()));
            all.extend(["--".to_owned(), alias.clone()]);
            all.extend(word.map(str::to_owned));
            all
        };
        // A request may open the master, so it alone may ask our askpass for the passphrase.
        assert_eq!(args_of(&layout, &device, Mode::Remote(RemoteCommand::Dispatch)), expect(&["-o", "BatchMode=no"], Some("lw")));
        // A link connects alone, never becomes a master, and may log in. Its name is in its first line.
        let mut expected = expect(&["-o", "BatchMode=no", "-o", "ControlMaster=no", "-o", "EscapeChar=none"], Some("lw"));
        expected.drain(2..4);
        assert_eq!(args_of(&layout, &device, Mode::Remote(RemoteCommand::Stream)), expected);
        assert_eq!(args_of(&layout, &device, Mode::ControlExit), expect(&["-O", "exit"], None));
        assert_eq!(args_of(&layout, &device, Mode::PrintConfig(Profile::Device)), expect(&["-G"], None));
        // A pairing has its own host file, over the config of the pairing key, and no socket path.
        assert_eq!(
            args_of(&layout, &host("lw-01"), Mode::Remote(RemoteCommand::Pair)),
            ["-F", "/r s/hosts/lw-01", "--", "lw-01", "lw"]
        );
        // A shell connects alone as a link does, and may log in. It asks for no terminal: the helper
        // there opens its own, and sshd never makes one.
        assert_eq!(args_of(&layout, &device, Mode::Remote(RemoteCommand::Shell)), expected);
        assert!(!expected.iter().any(|arg| arg == "-t" || arg.contains("RequestTTY")));
        let command = build(&layout, &device, &peer(), Mode::Remote(RemoteCommand::Dispatch)).unwrap();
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
        // Only a dispatch and a pairing are plain calls: a link needs its name, and a shell has its own call.
        let base = scratch("argv exact");
        let layout = Layout::for_paths(base.clone(), None);
        fs::write(layout.config_file(), "Host *\n").unwrap();
        let destination = Destination::parse("me@studio.local").unwrap();
        for remote in [RemoteCommand::Stream, RemoteCommand::Shell] {
            assert_eq!(super::command(&layout, &destination, &peer(), remote).err(), Some("commandNotAllowed"));
        }
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_local_name_connects_over_ipv4_in_every_profile() {
        let layout = layout_at("/r s", Some("/tmp/lw-501"));
        // Every profile says it for every host, and a Bonjour name says it again in its block.
        for profile in [Profile::Device, Profile::Pairing] {
            let text = render_config(&layout, profile, &modern(), &[]).unwrap();
            assert!(text.contains("    AddressFamily inet\n"), "{profile:?}");
            let option = options(&layout, profile, &modern()).unwrap().into_iter().find(|option| option.name == "AddressFamily").unwrap();
            assert!(option.required);
        }
        let key = format!("lw-{}", "ab".repeat(16));
        for host in ["studio.local", "studio.local."] {
            assert!(host_block(&key, host, "me", 22, &key).unwrap().ends_with("    AddressFamily inet\n"), "{host}");
        }
        for host in ["100.64.1.2", "fe80::1%en0", "studio.example.com", "mylocal", "local.example.com"] {
            assert!(!host_block(&key, host, "me", 22, &key).unwrap().contains("AddressFamily"), "{host}");
        }
        // No argument names the family: it is in the files.
        for mode in [Mode::Remote(RemoteCommand::Dispatch), Mode::Remote(RemoteCommand::Pair), Mode::ControlExit, Mode::Try] {
            assert!(!args_of(&layout, &device_host(), mode).iter().any(|arg| arg.contains("AddressFamily")));
        }
    }

    #[test]
    fn peers_at_one_destination_get_different_sockets_and_percent_is_escaped() {
        let other = DeviceId::parse(&"cd".repeat(16)).unwrap();
        let socket = |layout: &Layout, peer: &DeviceId| -> String {
            build(layout, &host(&known_hosts::alias(peer)), peer, Mode::Remote(RemoteCommand::Dispatch))
                .unwrap()
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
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
        let none = build(&layout_at("/r", None), &device_host(), &peer(), Mode::Remote(RemoteCommand::Dispatch)).unwrap();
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
            ("ssh: connect to host 10.0.0.9 port 22: Connection refused", "sshRefused"),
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
        let destination = Destination::new("someone", "studio.local", Some(2222)).unwrap();
        let mode = Mode::PrintConfig(Profile::Device);
        let host = HostFile::device(&layout, &destination, &peer(), mode).unwrap();
        let output = run(build(&layout, &host, &peer(), mode).unwrap(), b"", Duration::from_secs(5)).unwrap();
        let text = String::from_utf8(output).unwrap();
        // The alias resolves through its block.
        for expected in ["hostname studio.local", "user someone", "port 2222", "addressfamily inet"] {
            assert!(text.lines().any(|line| line == expected), "missing {expected}\n{text}");
        }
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
        let destination = Destination::new("user", "10.0.0.9", Some(22)).unwrap();
        let mode = Mode::PrintConfig(Profile::Pairing);
        let host = HostFile::temporary(&layout, &destination, &peer(), mode).unwrap();
        let output = run(build(&layout, &host, &peer(), mode).unwrap(), b"", Duration::from_secs(5)).unwrap();
        let text = String::from_utf8(output).unwrap();
        for expected in ["hostname 10.0.0.9", "user user", "port 22", &format!("hostkeyalias lw-{}", "ab".repeat(16))] {
            assert!(text.lines().any(|line| line == expected), "missing {expected}\n{text}");
        }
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
        let made = crate::spawn::command("/usr/bin/ssh-keygen")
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
        let checked = crate::spawn::command("/usr/sbin/sshd").arg("-t").arg("-f").arg(&config).output().ok()?;
        if !checked.status.success() {
            eprintln!("skipped: {}", String::from_utf8_lossy(&checked.stderr));
            return None;
        }
        let log = dir.join("sshd.log");
        let child = crate::spawn::command("/usr/sbin/sshd")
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

    /// A pairing reaches the other side through its own host block: sshd hears `lw` alone, the
    /// pairing comes as the first line, and the block goes when the call does.
    #[test]
    fn a_pairing_sends_lw_and_its_first_line_and_its_host_file_goes_after() {
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let Some(user) = crate::remote::access::current_user() else { return };
        let base = scratch("pair-line");
        let remote = base.join("remote");
        ensure_private_dir(&remote).unwrap();
        let layout = Layout::for_paths(remote, None);
        write_pairing_config(&layout).unwrap();
        super::super::write_atomic(&layout.pairing_key_file(), crate::remote::pairing_key::PRIVATE.as_bytes()).unwrap();
        let host = keygen(&base.join("host_key"));
        let forced = r#"printf '%s|' \"$SSH_ORIGINAL_COMMAND\"; head -n 1"#;
        let Some(sshd) = server_with(&base, &base.join("host_key"), crate::remote::pairing_key::PUBLIC, forced) else { return };
        let temporary = crate::remote::identity::random_id().unwrap();
        known_hosts::pin(&layout, &temporary, &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        let destination = Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap();
        let mut call = command(&layout, &destination, &temporary, RemoteCommand::Pair).unwrap();
        let path = call._host.path.clone();
        assert!(path.exists());
        assert!(call.args().iter().all(|arg| !arg.contains(&user) && !arg.contains("127.0.0.1") && !arg.contains(&sshd.port.to_string())));
        let mut child = call.spawn().unwrap();
        drop(child.stdin.take());
        let output = child.wait_with_output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout), "lw|{\"op\":\"pair\"}\n", "{}", String::from_utf8_lossy(&output.stderr));
        drop(call);
        assert!(!path.exists());
        drop(sshd);
        fs::remove_dir_all(base).unwrap();
    }

    /// Answers askpass the way the app does, and nothing else.
    struct Answering {
        key: PathBuf,
        device: String,
        answered: Arc<std::sync::atomic::AtomicUsize>,
        layout: Layout,
        tokens: Arc<crate::remote::attach::Tokens>,
        destination: Arc<Mutex<Option<Destination>>>,
        /// The provider server that this device serves to a stream, with its providers.
        provider: Arc<Mutex<Option<(crate::providers::Providers, crate::providers::ProviderServer)>>>,
        /// The Pass-through of this device, while it is on.
        pass_through: Arc<Mutex<Option<crate::proxy::TestPassThrough>>>,
        log: Arc<crate::remote::log::Log>,
        /// The links that a hub opened here, as `Service` keeps them.
        hub_channels: Arc<crate::remote::hub_channels::HubChannels>,
    }

    impl crate::remote::server::Handler for Answering {
        fn handle(&self, _: crate::dispatch::Origin, _: crate::dispatch::Request) -> Result<serde_json::Value, &'static str> {
            Err("notPermitted")
        }

        /// The app's check, with the sshd of the test, which runs as this user.
        fn confirms(&self, caller: Option<&crate::remote::askpass::Caller>, claim: crate::remote::askpass::Claim) -> Result<(), &'static str> {
            crate::remote::askpass::check_under(caller, claim, &crate::platform::this_user())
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
        fn attach(&self, peer_id: &str, token: &str) -> Result<crate::remote::server::StreamServe, &'static str> {
            self.tokens.take(peer_id, token)?;
            let destination = self.destination.lock().unwrap().clone().ok_or("notPermitted")?;
            let opened = crate::remote::attach::open(&self.layout, &destination, &peer())?;
            Ok(Box::new(move |socket| opened.serve(socket)))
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

        /// What `Dispatcher::hub_link` does.
        fn hub_link(&self, peer: &str, service: &crate::remote::stream::Service) -> Result<crate::remote::server::StreamServe, &'static str> {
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
        /// The devices that this one knows as peers, as the app socket reads them.
        peers: Arc<crate::remote::peers::Peers>,
        provider: Arc<Mutex<Option<(crate::providers::Providers, crate::providers::ProviderServer)>>>,
        pass_through: Arc<Mutex<Option<crate::proxy::TestPassThrough>>>,
        hub_channels: Arc<crate::remote::hub_channels::HubChannels>,
    }

    impl Rig {
        /// A peer whose stored key is the key that logs in to the sshd of the test, as pairing
        /// stores it, so the app socket finds that sshd accepted its key.
        fn known(&self, id: &str, name: &str) -> crate::remote::peers::Peer {
            let id = crate::remote::identity::DeviceId::parse(id).unwrap();
            crate::remote::peers::Peer::new(&id, name, crate::devices::Kind::Laptop, &self.identity.public_key, 1_700_000_000).unwrap()
        }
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
                let mut shell = crate::spawn::command(&built);
                shell.arg(crate::remote::attach::WORD).env_clear();
                // The askpass mode finds no app and answers nothing.
                let mut ask = crate::spawn::command(&built);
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
        // The folder carries the backup mark already, so the identity does not wait on `tmutil`,
        // which takes about 12 s for a new folder.
        let marked = crate::spawn::command("/usr/bin/xattr")
            .args(["-w", crate::remote::identity::EXCLUDE_ATTRIBUTE, "com.apple.backupd"])
            .arg(&remote)
            .status()
            .ok()?;
        assert!(marked.success());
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
            provider: provider.clone(),
            pass_through: pass_through.clone(),
            log: log.clone(),
            hub_channels: hub_channels.clone(),
        };
        if layout.socket_file() != crate::remote::helper::socket_path(&home) {
            eprintln!("skipped: the app socket does not fit where the program looks for it");
            return None;
        }
        let app = Server::start(layout.socket_file(), peers.clone(), log.clone(), pairing, answering, crate::platform::system().processes).ok()?;
        write_config(&layout).ok()?;
        Some(Rig { base, remote, layout, identity, log, app, answered, home, tokens, destination, peers, provider, pass_through, hub_channels })
    }

    /// The first line of a link to `name`.
    fn opening(name: &str) -> String {
        Opening::Stream(crate::remote::stream::StreamName::parse(name).unwrap()).line()
    }

    /// The helper of the built program with the remote command `original` and `input`: its exit
    /// code and what it printed.
    fn helper_answer(built: &Path, original: &str, input: &str) -> (Option<i32>, String) {
        let mut probe = crate::spawn::command(built);
        probe
            .args(["remote", "--peer", crate::remote::peers::testing::ID_A])
            .env_clear()
            .env("HOME", "/nonexistent")
            .env("SSH_ORIGINAL_COMMAND", original)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let done = execute(probe, input.as_bytes(), Duration::from_secs(10)).unwrap();
        assert!(!done.timed_out);
        (done.code, String::from_utf8_lossy(&done.stdout).into_owned())
    }

    /// The helper takes only `lw`, then only an exact first line, and refuses the rest before it
    /// asks the app. The words of older builds are refused too.
    #[test]
    fn the_built_helper_takes_lw_and_one_exact_first_line_only() {
        let Some(built) = stream_program() else { return };
        let refused = (Some(crate::remote::helper::EXIT_REFUSED), "{\"error\":\"commandNotAllowed\"}\n".to_owned());
        for old in ["stream mux:passthrough", "stream mux:hub:passthrough", "dispatch", "shell", "pair", "lw "] {
            assert_eq!(helper_answer(&built, old, &opening("mux:passthrough")), refused, "{old}");
        }
        for line in ["", "\n", "dispatch\n", "{\"op\":\"pair\"}\n", "{\"op\":\"stream\",\"name\":\"mux:hub:screen\"}\n", "{\"op\":\"exec\"}\n"] {
            assert_eq!(helper_answer(&built, "lw", line), refused, "{line:?}");
        }
        // A good line reaches the point where the app is asked: here there is none.
        for line in [Opening::Dispatch.line(), opening("mux:screen")] {
            let (code, text) = helper_answer(&built, "lw", &line);
            assert_eq!(code, Some(crate::remote::helper::EXIT_APP_NOT_RUNNING), "{line}");
            assert!(text.contains("appNotRunning"), "{text}");
        }
        // A shell line asks the app as well, which says whether the shell is granted.
        assert_eq!(helper_answer(&built, "lw", &Opening::Shell.line()), (Some(crate::remote::helper::EXIT_REFUSED), "{\"error\":\"appNotRunning\"}\n".to_owned()));
    }

    /// The built app program, when it has the links of this protocol: it takes `lw` and a first line
    /// that names `mux:provider:<id>` and, with no app to ask, says so at once. A program built before
    /// it refuses the command.
    fn stream_program() -> Option<PathBuf> {
        static CHECKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let built = built_program()?;
        let ready = *CHECKED.get_or_init(|| {
            let mut probe = crate::spawn::command(&built);
            probe
                .args(["remote", "--peer", crate::remote::peers::testing::ID_A])
                .env_clear()
                .env("HOME", "/nonexistent")
                .env("SSH_ORIGINAL_COMMAND", "lw")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let ready = execute(probe, opening("mux:provider:p-probe").as_bytes(), Duration::from_secs(10)).is_ok_and(|done| {
                !done.timed_out && done.code == Some(1) && String::from_utf8_lossy(&done.stdout).contains("appNotRunning")
            });
            if !ready {
                eprintln!("skipped: the app program was built before the links. Run `cargo build --manifest-path src-tauri/Cargo.toml` first.");
            }
            ready
        });
        ready.then_some(built)
    }

    /// The built app program, when it also accepts a link to `mux:passthrough`: with no app to ask, it says
    /// so at once. A program built before it refuses the command, so the test skips.
    fn pass_through_program() -> Option<PathBuf> {
        static CHECKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let built = stream_program()?;
        let ready = *CHECKED.get_or_init(|| {
            let mut probe = crate::spawn::command(&built);
            probe
                .args(["remote", "--peer", crate::remote::peers::testing::ID_A])
                .env_clear()
                .env("HOME", "/nonexistent")
                .env("SSH_ORIGINAL_COMMAND", "lw")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let ready = execute(probe, opening("mux:passthrough").as_bytes(), Duration::from_secs(10)).is_ok_and(|done| {
                !done.timed_out && done.code == Some(1) && String::from_utf8_lossy(&done.stdout).contains("appNotRunning")
            });
            if !ready {
                eprintln!("skipped: the app program was built before the Pass-through stream. Run `cargo build --manifest-path src-tauri/Cargo.toml` first.");
            }
            ready
        });
        ready.then_some(built)
    }

    /// The built app program, when it also accepts the link of a hub (`mux:hub:<service>`): with
    /// no app to ask, it says so at once. A program built before it refuses the command, so the test
    /// skips and says why.
    fn hub_program() -> Option<PathBuf> {
        static CHECKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let built = pass_through_program()?;
        let ready = *CHECKED.get_or_init(|| {
            let mut probe = crate::spawn::command(&built);
            probe
                .args(["remote", "--peer", crate::remote::peers::testing::ID_A])
                .env_clear()
                .env("HOME", "/nonexistent")
                .env("SSH_ORIGINAL_COMMAND", "lw")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let ready = execute(probe, opening("mux:hub:passthrough").as_bytes(), Duration::from_secs(10)).is_ok_and(|done| {
                !done.timed_out && done.code == Some(1) && String::from_utf8_lossy(&done.stdout).contains("appNotRunning")
            });
            if !ready {
                eprintln!("skipped: the app program was built before the link of a hub. Run `cargo build --manifest-path src-tauri/Cargo.toml` first.");
            }
            ready
        });
        ready.then_some(built)
    }

    /// The hub opens its links over its own ssh, keeping every byte that crosses.
    struct HubOpener {
        streams: crate::remote::stream::SshStreams,
        seen: Arc<Mutex<Vec<u8>>>,
        opened: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl crate::remote::hub::LinkOpener for HubOpener {
        fn open(&self, device: &str, service: &crate::remote::stream::Service) -> Result<crate::providers::DeviceStream, &'static str> {
            self.opened.fetch_add(1, Ordering::SeqCst);
            let stream = self.streams.open_link(device, service)?;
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
                crate::remote::stream::Service::Screen | crate::remote::stream::Service::Bridged { .. } => Err("hubUnavailable"),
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
    /// process as the hub. The hub opens one link for each service to the device over its own ssh;
    /// the device app holds them, and each connection of an app there is one stream in a link. A
    /// provider answers with the key of the hub, which never crosses; the Pass-through of the hub
    /// refuses a target on its own machine; thirty tunnels at once share one link; unsharing ends the
    /// links at once; and with nothing shared the device reaches nothing.
    #[test]
    fn the_hub_serves_a_device_over_one_link_for_each_service_that_only_the_hub_opens() {
        use crate::{
            providers::{launch::{self, Client}, test_providers, DeviceStreams, MemoryKeys, ProviderServer, StreamTarget},
            remote::{
                hub::{Hub, Limits, LIMITS},
                mux,
                hub_channels::HubStreams,
                peers::testing::ID_A,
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
        // The device reaches the server over the link, never at its port. A port that the system
        // gives its gateway was free a moment before, which the probe of `suggest_port` cannot say.
        let server = ProviderServer { port: 0, ..server };
        let hub_providers = test_providers(Box::new(MemoryKeys::default()), &rig.base.join("hub"));
        hub_providers.set_key(&server.id, KEY).unwrap();
        hub_providers.start(&server).unwrap();
        let pass_through = crate::proxy::TestPassThrough::start(false);

        // The device knows the hub as ID_A, with Control.
        rig.peers.insert(rig.known(ID_A, "Studio")).unwrap();
        rig.peers.set_permissions(ID_A, crate::capabilities::Level::from_legacy(true, false, false, false), false).unwrap();
        let host = keygen(&rig.base.join("host_key"));
        let forced = format!("HOME='{}' exec '{}' remote --peer {ID_A}", rig.home.display(), program.display());
        let Some(sshd) = server_with(&rig.base, &rig.base.join("host_key"), &rig.identity.public_key, &forced) else { return };
        known_hosts::pin(&rig.layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        let destination = Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap();

        let shared = Arc::new(Mutex::new(vec![Service::PassThrough, Service::Provider(server.id.clone())]));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::new(Mutex::new(Vec::new()));
        let found = destination.clone();
        let sessions = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let opener = HubOpener {
            streams: crate::remote::stream::SshStreams::new(rig.layout.clone(), Box::new(move |_| Ok(found.clone()))),
            seen: seen.clone(),
            opened: sessions.clone(),
        };
        let services = TestHub {
            device: peer().as_str().to_owned(),
            shared: shared.clone(),
            pass_through: pass_through.streams(),
            provider: (hub_providers.clone(), server.clone()),
            channels: rig.hub_channels.clone(),
            events: events.clone(),
        };
        let hub = Hub::start(opener, services, Limits { tick: Duration::from_millis(50), ..LIMITS });
        let until = |what: &str, check: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(30);
            while !check() {
                assert!(Instant::now() < deadline, "timed out: {what}");
                thread::sleep(Duration::from_millis(20));
            }
        };
        let provider = Service::Provider(server.id.clone());
        until("links on the device", &|| rig.hub_channels.ready(ID_A, &Service::PassThrough) && rig.hub_channels.ready(ID_A, &provider));
        until("the device was told", &|| rig.hub_channels.shares(ID_A).is_some_and(|shares| shares.providers.len() == 1));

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
        device.launch_device(ID_A, &stand_in, &Client::ClaudeCode, None, "/bin/zsh", crate::providers::Delivery::Open(&open, None), streams.clone()).unwrap();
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
        until("the stream ended", &|| rig.hub_channels.streams(ID_A, &provider) == 0);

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

        // Thirty tunnels at once, as a desktop app opens them, all ride the one link of the Pass-through.
        let tunnels: Vec<Result<crate::providers::DeviceStream, &'static str>> = thread::scope(|scope| {
            let handles: Vec<_> = (0..30)
                .map(|_| {
                    let streams = streams.clone();
                    scope.spawn(move || {
                        let mut tunnel = streams.open(ID_A, StreamTarget::PassThrough)?;
                        tunnel.writer.write_all(b"CONNECT 127.0.0.1:22 HTTP/1.1\r\nHost: 127.0.0.1:22\r\n\r\n").map_err(|_| "write")?;
                        let mut seen = Vec::new();
                        let mut chunk = [0u8; 512];
                        while !String::from_utf8_lossy(&seen).contains("HTTP/1.1 403") {
                            match tunnel.reader.read(&mut chunk) {
                                Ok(0) | Err(_) => return Err("no answer"),
                                Ok(read) => seen.extend_from_slice(&chunk[..read]),
                            }
                        }
                        Ok(tunnel)
                    })
                })
                .collect();
            handles.into_iter().map(|handle| handle.join().unwrap()).collect()
        });
        let failed: Vec<_> = tunnels.iter().filter_map(|tunnel| tunnel.as_ref().err()).collect();
        assert!(failed.is_empty(), "{failed:?}");
        // The tunnel before them may still end.
        until("thirty streams on one link", &|| rig.hub_channels.streams(ID_A, &Service::PassThrough) == 30);
        drop(tunnels);
        assert_eq!(sessions.load(Ordering::SeqCst), 2, "one SSH session for each service");
        let log = fs::read_to_string(&sshd.log).unwrap();
        assert!(!log.contains("no more sessions") && !log.contains("Maxstartups"), "{log}");
        assert!(mux::MAX_STREAMS > 30);

        // What crossed holds the request and the answer, never the key or the token.
        let crossed = String::from_utf8_lossy(&seen.lock().unwrap()).to_string();
        assert!(crossed.contains(PROMPT) && crossed.contains("event: first"), "{crossed}");
        assert!(!crossed.contains(KEY) && !crossed.contains(&token), "{crossed}");
        assert!(!crossed.to_ascii_lowercase().contains("authorization"), "{crossed}");
        let served = events.lock().unwrap().iter().filter(|(event, outcome)| event == "hubShareServed" && outcome == "ok").count();
        assert_eq!(served, 32, "{:?}", events.lock().unwrap());

        // Unsharing ends the links at once, and then the device reaches nothing.
        let cut = Instant::now();
        shared.lock().unwrap().clear();
        hub.sync_now();
        until("cut", &|| !rig.hub_channels.ready(ID_A, &Service::PassThrough) && !rig.hub_channels.ready(ID_A, &provider));
        eprintln!("cut after {:?}", cut.elapsed());
        assert!(cut.elapsed() < Duration::from_secs(5), "the links outlived the share");
        until("told nothing", &|| rig.hub_channels.shares(ID_A).is_none());
        assert_eq!(streams.open(ID_A, StreamTarget::PassThrough).err(), Some("hubNotShared"));

        hub.stop();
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
            remote::peers::testing::ID_A,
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
        // Reached over the link only, as on the hub above: a port that the system gives its gateway.
        let server = ProviderServer { port: 0, ..server };
        let target = test_providers(Box::new(MemoryKeys::default()), &rig.base.join("target"));
        target.set_key(&server.id, KEY).unwrap();
        // A server that is off serves nobody, so its gateway runs there.
        target.start(&server).unwrap();
        *rig.provider.lock().unwrap() = Some((target.clone(), server.clone()));
        rig.peers.insert(rig.known(ID_A, "Laptop")).unwrap();
        rig.peers.set_permissions(ID_A, crate::capabilities::Level::from_legacy(true, false, false, false), false).unwrap();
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
            .launch_device(peer().as_str(), &stand_in, &Client::ClaudeCode, None, "/bin/zsh", crate::providers::Delivery::Open(&open, None), streams)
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
        rig.peers.set_permissions(ID_A, crate::capabilities::Level::from_legacy(false, false, false, false), false).unwrap();
        rig.app.close_links(ID_A);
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
        writeln!(stranger, "{}", serde_json::json!({ "hello": { "peer": ID_A, "stream": "mux:provider:p-kimi" } })).unwrap();
        let mut answer = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(&stranger), &mut answer).unwrap();
        assert!(answer.contains("streamCaller"), "{answer}");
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
            remote::peers::testing::ID_A,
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
        rig.peers.insert(rig.known(ID_A, "Laptop")).unwrap();
        rig.peers.set_permissions(ID_A, crate::capabilities::Level::from_legacy(true, false, false, false), false).unwrap();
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
        controller.launch_pass_through(peer().as_str(), &Client::ClaudeCode, "/bin/zsh", crate::providers::Delivery::Open(&open, None), streams).unwrap();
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
        rig.peers.set_permissions(ID_A, crate::capabilities::Level::from_legacy(false, false, false, false), false).unwrap();
        rig.app.close_links(ID_A);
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
        use crate::remote::peers::testing::ID_A;
        use std::io::Write;
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            eprintln!("skipped: no system ssh and sshd");
            return None;
        }
        let user = crate::remote::access::current_user()?;
        let program = pass_through_program()?;
        let rig = rig(label)?;
        *rig.pass_through.lock().unwrap() = Some(crate::proxy::TestPassThrough::start(true));
        rig.peers.insert(rig.known(ID_A, "Laptop")).unwrap();
        rig.peers.set_permissions(ID_A, crate::capabilities::Level::from_legacy(true, false, false, false), false).unwrap();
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

    /// sshd names to the session the key that it accepted (`ExposeAuthInfo` of our drop-in). The
    /// app refuses the link of a line whose stored key is another one, and logs why. With the key
    /// that logs in stored again, the same login opens it.
    #[test]
    fn a_link_whose_login_key_is_not_the_stored_key_is_refused_and_logged() {
        use crate::remote::peers::testing::{peer as stored, ID_A};
        let Some(PassThroughRig { rig, sshd, destination, upstream }) = pass_through_rig("ua") else { return };
        let tunnel = || {
            let found = destination.clone();
            let streams = crate::remote::stream::SshStreams::new(rig.layout.clone(), Box::new(move |_| Ok(found.clone())));
            Tunnel::open(&streams, upstream).map(drop)
        };
        let refused = || {
            rig.log.read().iter().filter(|entry| entry.request == "passThroughStreamRefused" && entry.outcome == "userAuthKey").count()
        };
        // The same id, with the key of another device.
        assert_ne!(rig.known(ID_A, "Laptop").public_key, stored(ID_A, "Laptop").public_key);
        rig.peers.insert(stored(ID_A, "Laptop")).unwrap();
        rig.peers.set_permissions(ID_A, crate::capabilities::Level::from_legacy(true, false, false, false), false).unwrap();
        assert!(tunnel().is_err());
        assert_eq!(refused(), 1, "{:?}", rig.log.read());
        rig.peers.insert(rig.known(ID_A, "Laptop")).unwrap();
        rig.peers.set_permissions(ID_A, crate::capabilities::Level::from_legacy(true, false, false, false), false).unwrap();
        assert_eq!(tunnel(), Ok(()));
        assert_eq!(refused(), 1);
        drop(sshd);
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

    /// Chromium opens dozens of tunnels at once. Over SSH sessions of their own, sshd refuses every
    /// session past its tenth on one connection (`MaxSessions`) and every handshake past its tenth at
    /// once (`MaxStartups`). On one link they are streams that sshd never sees: thirty tunnels at once
    /// all get through, on one login.
    #[test]
    fn thirty_tunnels_at_once_ride_one_link_on_one_login() {
        use crate::remote::stream::SshStreams;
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
        assert_eq!(streams.links(peer().as_str()), 1);
        // One login, through our askpass, for the link.
        assert_eq!(rig.answered.load(Ordering::SeqCst), 1);
        let log = fs::read_to_string(&sshd.log).unwrap();
        assert!(!log.contains("no more sessions") && !log.contains("Maxstartups"), "{log}");
        assert_eq!(log.matches("Accepted publickey").count(), 1, "{log}");
        let streamed: u32 = rig.log.read().iter().filter(|entry| entry.request == "passThroughStream").map(|entry| entry.count).sum();
        assert_eq!(streamed, 30, "each tunnel is logged");
        drop(tunnels);
        streams.stop();
        assert_eq!(streams.links(peer().as_str()), 0);
        drop(sshd);
    }

    /// A link that carries a stream stays while data flows, past its idle time. Once it carried
    /// nothing for that time it closes, and the next stream opens a new one.
    #[test]
    fn a_long_stream_keeps_its_link_and_a_quiet_link_closes() {
        use crate::remote::stream::SshStreams;
        let Some(PassThroughRig { rig, sshd, destination, upstream }) = pass_through_rig("idle") else { return };
        let found = destination.clone();
        let streams = SshStreams::with_idle(rig.layout.clone(), Box::new(move |_| Ok(found.clone())), Duration::from_secs(2));
        let mut long = Tunnel::open(&streams, upstream).unwrap();
        let started = Instant::now();
        let mut beats = 0;
        while started.elapsed() < Duration::from_secs(5) {
            assert!(long.echo(&format!("beat {beats}\n")), "the stream was cut after {:?}", started.elapsed());
            beats += 1;
            thread::sleep(Duration::from_millis(250));
        }
        assert_eq!(streams.links(peer().as_str()), 1);
        drop(long);
        let deadline = Instant::now() + Duration::from_secs(10);
        while streams.links(peer().as_str()) > 0 {
            assert!(Instant::now() < deadline, "the quiet link stayed");
            thread::sleep(Duration::from_millis(100));
        }
        let mut next = Tunnel::open(&streams, upstream).unwrap();
        assert!(next.echo("again\n"));
        let log = fs::read_to_string(&sshd.log).unwrap();
        assert_eq!(log.matches("Accepted publickey").count(), 2, "{log}");
        drop(next);
        streams.stop();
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
        let host = HostFile::temporary(layout, &destination, &peer(), Mode::Try).unwrap();
        let command = build(layout, &host, &peer(), Mode::Try).unwrap();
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
            run(call.command, Opening::Dispatch.line().as_bytes(), Duration::from_secs(20)).unwrap();
        }
        assert!(master_alive(&rig.layout, &destination, &peer()));
        assert_eq!(rig.answered.load(Ordering::SeqCst), 1);
        let log = fs::read_to_string(&sshd.log).unwrap();
        assert_eq!(log.matches("Accepted publickey").count(), 1, "{log}");
        stop_master(&rig.layout, &destination, &peer()).unwrap();
    }

    /// The built app program, when its helper opens a shell without a terminal from sshd: with no
    /// app to ask, it answers `appNotRunning` as a line. A program built before it says that a shell
    /// needs a terminal, so the test skips.
    fn shell_program() -> Option<PathBuf> {
        let built = stream_program()?;
        let (_, text) = helper_answer(&built, "lw", &Opening::Shell.line());
        if !text.contains("appNotRunning") {
            eprintln!("skipped: the app program was built before the shell passed through the app. Run `cargo build --manifest-path src-tauri/Cargo.toml` first.");
            return None;
        }
        Some(built)
    }

    /// The terminal program as Terminal runs it, with a pipe for its input, and what it prints.
    struct Terminal {
        child: std::process::Child,
        input: std::process::ChildStdin,
        screen: Arc<Mutex<Vec<u8>>>,
    }

    impl Terminal {
        fn start(program: &Path, home: &Path, token: &str) -> Self {
            let mut command = crate::spawn::command(program);
            command
                .args([crate::remote::attach::WORD, peer().as_str(), token])
                .env_clear()
                .env("HOME", home)
                .env("PATH", "/usr/bin:/bin")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = command.spawn().unwrap();
            let input = child.stdin.take().unwrap();
            let screen = Arc::new(Mutex::new(Vec::new()));
            for mut stream in [Box::new(child.stdout.take().unwrap()) as Box<dyn Read + Send>, Box::new(child.stderr.take().unwrap())] {
                let screen = screen.clone();
                thread::spawn(move || {
                    let mut chunk = [0u8; 4096];
                    while let Ok(count) = stream.read(&mut chunk) {
                        if count == 0 {
                            break;
                        }
                        screen.lock().unwrap().extend_from_slice(&chunk[..count]);
                    }
                });
            }
            Self { child, input, screen }
        }

        fn text(&self) -> String {
            String::from_utf8_lossy(&self.screen.lock().unwrap()).into_owned()
        }

        fn type_line(&mut self, line: &str) {
            self.input.write_all(line.as_bytes()).unwrap();
            self.input.flush().unwrap();
        }

        fn wait_for(&self, text: &str) {
            let until = Instant::now() + Duration::from_secs(30);
            while !self.text().contains(text) {
                assert!(Instant::now() < until, "{text:?} never came: {:?}", self.text());
                thread::sleep(Duration::from_millis(10));
            }
        }

        /// The exit code, within a bound.
        fn exit_code(&mut self) -> Option<i32> {
            let until = Instant::now() + Duration::from_secs(20);
            loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    return status.code();
                }
                if Instant::now() >= until {
                    let _ = self.child.kill();
                    panic!("the terminal program did not end: {:?}", self.text());
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
    }

    use std::io::{Read, Write};

    /// The children of a process, as the kernel lists them.
    fn children_of(pid: i32) -> Vec<i32> {
        let processes = crate::platform::system().processes;
        processes.list_own().into_iter().filter(|process| process.parent.0 as i32 == pid).map(|process| process.pid.0 as i32).collect()
    }

    /// The whole shell path with the built program as the terminal program: a token that the app
    /// issued opens it, the app logs in on an ssh connection of its own, the helper there runs the
    /// login shell in a terminal of its own, and the program exits with the shell's code. No ssh
    /// runs under the terminal program, and nothing in the arguments says what the session is.
    #[test]
    fn a_shell_passes_through_the_app_and_the_program_exits_with_its_code() {
        use crate::{devices::ShellUntil, remote::peers::testing::ID_A};
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let Some(user) = crate::remote::access::current_user() else { return };
        let Some(program) = shell_program() else { return };
        let Some(rig) = rig("sh") else { return };
        // The target knows this device as ID_A, with a shell granted.
        rig.peers.insert(rig.known(ID_A, "Studio")).unwrap();
        rig.peers.set_shell(ID_A, Some(ShellUntil::OFF)).unwrap();
        // The login shell reads no startup file of the person who runs the tests, and asks nothing.
        fs::write(rig.home.join(".zshrc"), "").unwrap();
        let host = keygen(&rig.base.join("host_key"));
        let forced = format!("HOME='{}' exec '{}' remote --peer {ID_A}", rig.home.display(), program.display());
        let Some(sshd) = server_with(&rig.base, &rig.base.join("host_key"), &rig.identity.public_key, &forced) else { return };
        known_hosts::pin(&rig.layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        *rig.destination.lock().unwrap() = Some(Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap());

        let token = rig.tokens.issue(&peer(), Duration::from_secs(60)).unwrap();
        let mut terminal = Terminal::start(&program, &rig.home, &token);
        terminal.type_line("echo out-$((6*7)) && tty\n");
        terminal.wait_for("out-42");
        // The shell has a terminal, which the helper opened. sshd made none.
        terminal.wait_for("/dev/ttys");
        assert_eq!(rig.answered.load(Ordering::SeqCst), 1, "the app logged in once, through its askpass");
        // Nothing under the terminal program: the ssh is a child of the app, and its arguments say only `lw`.
        let program_pid = i32::try_from(terminal.child.id()).unwrap();
        assert!(children_of(program_pid).is_empty(), "the terminal program started {:?}", children_of(program_pid));
        // SAFETY: `getpid` takes no arguments.
        let app = unsafe { libc::getpid() };
        let processes = crate::platform::system().processes;
        let ssh: Vec<i32> = children_of(app).into_iter().filter(|&pid| processes.program(crate::platform::ProcessId(pid as u32)).is_some_and(|path| path == Path::new(SSH))).collect();
        assert!(!ssh.is_empty(), "the app runs the ssh of the shell");
        for pid in ssh {
            let args = processes.arguments(crate::platform::ProcessId(pid as u32)).unwrap();
            let args: Vec<String> = args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
            assert_eq!(args.last().map(String::as_str), Some("lw"), "{args:?}");
            // The one path is the host file, under the app's folder, which may hold the account's name.
            let words = args.iter().filter(|arg| !arg.starts_with('/'));
            assert!(!words.into_iter().any(|arg| arg.contains(&user) || arg.contains("shell") || arg == "-t"), "{args:?}");
        }
        terminal.type_line("exit 3\n");
        assert_eq!(terminal.exit_code(), Some(3), "{}", terminal.text());
        let log = fs::read_to_string(&sshd.log).unwrap();
        assert_eq!(log.matches("Accepted publickey").count(), 1, "{log}");
        assert!(!log.contains("Allocated pty") && !log.contains("PTY allocation"), "sshd made no terminal: {log}");

        // The same token again, and a made-up one, open nothing.
        for spent in [token.clone(), "0".repeat(32)] {
            let mut again = Terminal::start(&program, &rig.home, &spent);
            assert_eq!(again.exit_code(), Some(1));
            assert!(again.text().contains("works once"), "{}", again.text());
        }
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
    }

    /// Job control and Ctrl-C in the terminal of the helper, over the real ssh and the pacer, and the
    /// end of the grant, which ends the shell at once. The terminal program then exits.
    #[test]
    fn a_shell_through_the_app_has_job_control_and_ends_when_its_grant_does() {
        use crate::{devices::ShellUntil, remote::peers::testing::ID_A};
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let Some(user) = crate::remote::access::current_user() else { return };
        let Some(program) = shell_program() else { return };
        let Some(rig) = rig("sj") else { return };
        rig.peers.insert(rig.known(ID_A, "Studio")).unwrap();
        rig.peers.set_shell(ID_A, Some(ShellUntil::OFF)).unwrap();
        // The login shell reads no startup file of the person who runs the tests, and asks nothing.
        fs::write(rig.home.join(".zshrc"), "").unwrap();
        let host = keygen(&rig.base.join("host_key"));
        let forced = format!("HOME='{}' exec '{}' remote --peer {ID_A}", rig.home.display(), program.display());
        let Some(sshd) = server_with(&rig.base, &rig.base.join("host_key"), &rig.identity.public_key, &forced) else { return };
        known_hosts::pin(&rig.layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        *rig.destination.lock().unwrap() = Some(Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap());

        let token = rig.tokens.issue(&peer(), Duration::from_secs(60)).unwrap();
        let mut terminal = Terminal::start(&program, &rig.home, &token);
        // A job in the background, brought to the foreground, and stopped with Ctrl-C.
        terminal.type_line("sleep 60 & echo job=$!\n");
        terminal.wait_for("job=");
        let until = Instant::now() + Duration::from_secs(30);
        let job: i32 = loop {
            let text = terminal.text();
            let found = text.match_indices("job=").find_map(|(at, _)| {
                text[at + 4..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
            });
            if let Some(job) = found {
                break job;
            }
            assert!(Instant::now() < until, "{text:?}");
            thread::sleep(Duration::from_millis(10));
        };
        let foreground = |pid: i32| {
            let out = crate::spawn::command("/bin/ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).contains('+')
        };
        assert!(!foreground(job));
        terminal.type_line("fg\n");
        let until = Instant::now() + Duration::from_secs(30);
        while !foreground(job) {
            assert!(Instant::now() < until, "fg did not bring the job forward: {:?}", terminal.text());
            thread::sleep(Duration::from_millis(10));
        }
        terminal.type_line("\x03");
        let until = Instant::now() + Duration::from_secs(30);
        // SAFETY: signal 0 only checks that the process exists.
        while unsafe { libc::kill(job, 0) } == 0 {
            assert!(Instant::now() < until, "Ctrl-C did not reach the foreground job");
            thread::sleep(Duration::from_millis(10));
        }
        terminal.type_line("echo after-$?\n");
        terminal.wait_for("after-130");
        // The end of the grant at the target ends the shell, and the program exits with its code.
        terminal.type_line("sleep 60 & echo second=$!\n");
        terminal.wait_for("second=");
        rig.peers.set_shell(ID_A, None).unwrap();
        rig.app.close_shell(ID_A);
        // The shell hangs up: sh reports 129 for the signal, zsh catches it and exits with 1.
        let code = terminal.exit_code();
        assert!(code.is_some_and(|code| code != 0 && code != 255), "{code:?} {}", terminal.text());
        let until = Instant::now() + Duration::from_secs(10);
        while !rig.log.read().into_iter().any(|entry| entry.request == "shellEnd") {
            assert!(Instant::now() < until, "the end of the shell is not in the log");
            thread::sleep(Duration::from_millis(20));
        }
        drop(sshd);
    }

    /// The terminal program puts its terminal in raw mode while the shell runs, sends the new size
    /// of the window on SIGWINCH, and puts the terminal back when a signal ends it, so the person's
    /// terminal is never left raw.
    #[test]
    fn the_terminal_program_sends_resizes_and_restores_its_terminal_when_a_signal_ends_it() {
        use crate::{devices::ShellUntil, remote::peers::testing::ID_A};
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        if !Path::new(SSH).exists() || !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let Some(user) = crate::remote::access::current_user() else { return };
        let Some(program) = shell_program() else { return };
        let Some(rig) = rig("sr") else { return };
        rig.peers.insert(rig.known(ID_A, "Studio")).unwrap();
        rig.peers.set_shell(ID_A, Some(ShellUntil::OFF)).unwrap();
        fs::write(rig.home.join(".zshrc"), "").unwrap();
        let host = keygen(&rig.base.join("host_key"));
        let forced = format!("HOME='{}' exec '{}' remote --peer {ID_A}", rig.home.display(), program.display());
        let Some(sshd) = server_with(&rig.base, &rig.base.join("host_key"), &rig.identity.public_key, &forced) else { return };
        known_hosts::pin(&rig.layout, &peer(), &known_hosts::HostKey::new("ssh-ed25519", &host).unwrap()).unwrap();
        *rig.destination.lock().unwrap() = Some(Destination::new(&user, "127.0.0.1", Some(sshd.port)).unwrap());

        // A terminal for the program, as Terminal gives one.
        let (mut controller, mut side) = (-1, -1);
        // SAFETY: `openpty` writes two new descriptors.
        assert_eq!(unsafe { libc::openpty(&mut controller, &mut side, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) }, 0);
        // SAFETY: both are new descriptors that nothing else owns.
        let (controller, side) = unsafe { (OwnedFd::from_raw_fd(controller), OwnedFd::from_raw_fd(side)) };
        let canonical = |fd: &OwnedFd| {
            // SAFETY: the struct is plain data, and `tcgetattr` fills it.
            let mut settings: libc::termios = unsafe { std::mem::zeroed() };
            assert_eq!(unsafe { libc::tcgetattr(fd.as_raw_fd(), &mut settings) }, 0);
            settings.c_lflag & libc::ICANON != 0 && settings.c_lflag & libc::ECHO != 0
        };
        assert!(canonical(&side));
        let token = rig.tokens.issue(&peer(), Duration::from_secs(60)).unwrap();
        let mut command = crate::spawn::command(&program);
        command
            .args([crate::remote::attach::WORD, peer().as_str(), &token])
            .env_clear()
            .env("HOME", &rig.home)
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::from(side.try_clone().unwrap()))
            .stdout(Stdio::from(side.try_clone().unwrap()))
            .stderr(Stdio::from(side.try_clone().unwrap()));
        let mut child = command.spawn().unwrap();
        // What the program prints comes out of the controlling side.
        let screen = Arc::new(Mutex::new(Vec::new()));
        {
            let (screen, mut reader) = (screen.clone(), fs::File::from(controller.try_clone().unwrap()));
            thread::spawn(move || {
                let mut chunk = [0u8; 4096];
                while let Ok(count) = std::io::Read::read(&mut reader, &mut chunk) {
                    if count == 0 {
                        break;
                    }
                    screen.lock().unwrap().extend_from_slice(&chunk[..count]);
                }
            });
        }
        let mut keyboard = fs::File::from(controller.try_clone().unwrap());
        std::io::Write::write_all(&mut keyboard, b"echo up-$((40+2))\r").unwrap();
        let until = Instant::now() + Duration::from_secs(30);
        while !String::from_utf8_lossy(&screen.lock().unwrap()).contains("up-42") {
            assert!(Instant::now() < until, "{:?}", String::from_utf8_lossy(&screen.lock().unwrap()));
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!canonical(&side), "raw while the shell runs");
        // A new size of the window reaches the terminal of the shell on the other device. The
        // resize and the keys go on two threads of the program, so a line typed right after the
        // resize may reach the shell first. The shell there waits for the change instead: its
        // terminal signals it when the new size arrives, and it prints that size.
        std::io::Write::write_all(
            &mut keyboard,
            b"sh -c 'trap \"echo size-\\$(stty size | tr \\\" \\\" x); kill \\$!; exit\" WINCH; sleep 60 & echo waits-$((1+1)); wait'\r",
        )
        .unwrap();
        let until = Instant::now() + Duration::from_secs(30);
        while !String::from_utf8_lossy(&screen.lock().unwrap()).contains("waits-2") {
            assert!(Instant::now() < until, "{:?}", String::from_utf8_lossy(&screen.lock().unwrap()));
            thread::sleep(Duration::from_millis(10));
        }
        // This terminal is not the program's controlling one, so the test sends the signal itself.
        // SAFETY: the struct is plain data; `TIOCSWINSZ` reads it, and `kill` signals our child.
        unsafe {
            let mut size: libc::winsize = std::mem::zeroed();
            (size.ws_row, size.ws_col) = (33, 77);
            libc::ioctl(controller.as_raw_fd(), libc::TIOCSWINSZ, &size);
            libc::kill(i32::try_from(child.id()).unwrap(), libc::SIGWINCH);
        }
        let until = Instant::now() + Duration::from_secs(30);
        while !String::from_utf8_lossy(&screen.lock().unwrap()).contains("size-33x77") {
            assert!(Instant::now() < until, "{:?}", String::from_utf8_lossy(&screen.lock().unwrap()));
            thread::sleep(Duration::from_millis(10));
        }
        // SAFETY: the test started this process.
        unsafe { libc::kill(i32::try_from(child.id()).unwrap(), libc::SIGTERM) };
        let status = child.wait().unwrap();
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(status.signal(), Some(libc::SIGTERM), "the signal ends it as a signal does");
        assert!(canonical(&side), "the terminal is back as it was");
        drop(sshd);
    }
}
