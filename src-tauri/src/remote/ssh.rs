//! The system SSH client, run with a configuration of our own.
//!
//! Every call passes `-F` with a file of ours, so nothing in `~/.ssh/config` or `/etc/ssh` is read.
//! Every user of the Mac can read the arguments in the process list, so none names a device, an
//! account, or a service. The host is an alias (`lw-<device id>`), and its block in a host file of
//! ours (`HostFile`) says where it goes, from a validated `Destination` only. The remote command is
//! always `lw` (`wire::REMOTE_WORD`), and what the session is for travels as its first line
//! (`wire::Opening`), inside the encrypted session. `--` stands before the alias.

use crate::platform::ssh_tools;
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
/// How long a try of one address may take. `ConnectTimeout` ends a silent address before that, but it does not count the
/// time that a name takes to resolve.
pub(super) const TRY_TIMEOUT: Duration = Duration::from_secs(if ssh_tools::NAMES_ARE_SLOW { 20 } else { 10 });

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
        let output = command.output().map_err(crate::journal::because_io("sshFailed"))?;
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
    pins_of(ssh_tools::client())
}

/// What the remote side runs. What it is for goes in the first line of the session, never in an
/// argument, and never comes from the caller's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteCommand {
    Dispatch,
    Pair,
    /// A pairing with a device that waits for this one (`super::pair_held`).
    PairHeld,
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
            Self::Remote(RemoteCommand::Pair | RemoteCommand::PairHeld) => Profile::Pairing,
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
pub(super) fn quote(path: &Path, suffix: &str) -> Result<String, &'static str> {
    let text = ssh_tools::path_text(path).ok_or("configPathInvalid")?;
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
        opt("GlobalKnownHostsFile", ssh_tools::NO_FILE, true),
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
        opt("ServerAliveInterval", "5", false),
        opt("ServerAliveCountMax", "3", false),
    ];
    match (profile, layout.control_dir()) {
        (Profile::Device, Some(directory)) => {
            // The socket path is passed per call, named by the peer. See `build`.
            quote(directory, "")?;
            list.push(opt("ControlMaster", "auto", false));
            list.push(opt("ControlPersist", "60", false));
        }
        // A client that cannot share a connection has nothing to turn off.
        _ => list.push(opt("ControlMaster", "no", ssh_tools::SHARES_CONNECTIONS)),
    }
    list.push(opt("LogLevel", ssh_tools::LOG_LEVEL, false));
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

/// A command for a system tool: fixed path, the small environment of `ssh_tools`, and piped streams.
pub(super) fn tool(program: &str) -> Command {
    let mut command = crate::spawn::command(program);
    command
        .env_clear()
        .envs(ssh_tools::environment())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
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
                fs::read_to_string(&base).map_err(crate::journal::because_io("remoteIo"))?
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
        let mut child = self.command.spawn().map_err(crate::journal::because_io("sshFailed"))?;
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
    let mut command = tool(ssh_tools::client());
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
    attempt(layout, destination, peer, "").map(|_| ())
}

/// Like `try_address`, and sends one request there. Answers what the app of that device answered.
pub fn ask_address(
    layout: &Layout,
    destination: &Destination,
    peer: &DeviceId,
    request: &serde_json::Value,
) -> Result<serde_json::Value, &'static str> {
    let output = attempt(layout, destination, peer, &format!("{}\n", serde_json::json!({ "request": request })))?;
    output.split(|byte| *byte == b'\n').next().and_then(super::client::parse).unwrap_or(Err("remoteFailed"))
}

/// One dispatch session on a connection of its own, which sends `lines` and ends. Answers what came back, once both
/// keys passed.
fn attempt(layout: &Layout, destination: &Destination, peer: &DeviceId, lines: &str) -> Result<Vec<u8>, &'static str> {
    let host = HostFile::temporary(layout, destination, peer, Mode::Try)?;
    let input = format!("{}{lines}", Opening::Dispatch.line());
    let done = execute(build(layout, &host, peer, Mode::Try)?, input.as_bytes(), TRY_TIMEOUT)?;
    drop(host);
    if done.timed_out {
        return Err("sshTimeout");
    }
    // 255 is ssh itself failing. Any other code comes from the helper, after both keys passed.
    match done.code {
        Some(255) => Err(classify_stderr(&done.stderr)),
        Some(_) => Ok(done.stdout),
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
        RemoteCommand::PairHeld => (HostFile::temporary(layout, destination, peer, mode)?, Opening::PairHeld),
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
    // Without a folder for their sockets no connection is shared, so there is none to close.
    if layout.control_dir().is_none() {
        return Ok(());
    }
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
    let mut child = command.spawn().map_err(crate::journal::because_io("sshFailed"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_vec();
        // A thread writes, so a child that does not read cannot block us.
        thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let stdout = capture(child.stdout.take().ok_or_else(crate::journal::missing("sshFailed"))?, STDOUT_CAP, true);
    let stderr = capture(child.stderr.take().ok_or_else(crate::journal::missing("sshFailed"))?, STDERR_CAP, false);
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
            break child.wait().map_err(crate::journal::because_io("sshFailed"))?;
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
    } else if text.lines().any(|line| line.contains("connect to host") && line.contains("permission denied")) {
        // A firewall here stopped the connection, so the other device never answered.
        "sshUnreachable"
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
mod tests;
