//! The state of the system SSH server on this device, and the one change we make to it.
//!
//! Other devices reach this one over Remote Login. We never turn it on: the user does that in
//! System Settings. We only read its state, and we keep passwords out of it with one drop-in file
//! of our own in `sshd_config.d`. The file is written through the administrator prompt with a
//! fixed script, and the server's own `sshd -t` must accept it before it stays.

use super::ssh::tool;
use crate::{
    devices::{PasswordLogin, RemoteAccess, RemoteLogin},
    lid::safe_user,
};
use std::{
    net::{SocketAddr, TcpStream},
    path::Path,
    process::Stdio,
    time::Duration,
};

const SSH: &str = "/usr/bin/ssh";
const SSHD_CONFIG: &str = "/etc/ssh/sshd_config";
const DROP_IN_DIR: &str = "/etc/ssh/sshd_config.d";
const DROP_IN: &str = "/etc/ssh/sshd_config.d/000-lazy-worker.conf";
/// Fixed text that every OpenSSH from 8.6 on accepts. The algorithm lines remove names from the
/// default list of the server (`-` with wildcards), so none of them depends on the local version.
/// What stays: ML-KEM, sntrup761 and curve25519 key exchange; ChaCha20-Poly1305 and AES-GCM;
/// the `-etm` SHA-2 MACs; and ed25519 for host keys and for every user key. The last one also
/// locks out the RSA and ECDSA keys of the user for any SSH login to this Mac: the owner chose
/// the strongest setting with no middle ground. `ExposeAuthInfo` (OpenSSH 7.6 on) names to the
/// session the key that sshd accepted, which the app socket checks (`super::user_auth`).
const DROP_IN_LINES: [&str; 13] = [
    "# Lazy Worker: only ed25519 keys can log in over SSH, with modern algorithms. Remove this file to allow passwords again.",
    "PasswordAuthentication no",
    "AuthenticationMethods publickey",
    "PermitRootLogin no",
    "PermitEmptyPasswords no",
    "MaxAuthTries 3",
    "LoginGraceTime 20",
    "KexAlgorithms -diffie-hellman-*,ecdh-sha2-*",
    "Ciphers -*-cbc,aes*-ctr,3des-*",
    "MACs -*-sha1*,umac-*,hmac-md5*,hmac-sha2-256,hmac-sha2-512",
    "HostKeyAlgorithms -*rsa*,*ecdsa*,*dss*",
    "PubkeyAcceptedAlgorithms -*rsa*,*ecdsa*,*dss*",
    EXPOSE_AUTH_INFO,
];
const EXPOSE_AUTH_INFO: &str = "ExposeAuthInfo yes";
/// Makes each default host key that is missing and leaves the others as they are.
const HOST_KEYS: &str = "/usr/bin/ssh-keygen -A";
/// Checks the configuration with the new file, as sshd reads it on the next login.
const SSHD_CHECK: &str = "/usr/sbin/sshd -t";

/// The file as the steps write it: each line ends with a newline.
pub(super) fn drop_in_text() -> String {
    DROP_IN_LINES.iter().map(|line| format!("{line}\n")).collect()
}

/// Where our drop-in stands: absent, written by an older version, or the current text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropIn {
    Missing,
    Outdated,
    Current,
}

/// Whether the drop-in on disk tells sshd to name the accepted key to each session. Only root can
/// change the file, so a process of this user cannot turn the check off. It is read on each check,
/// so an update applies to the next connection without a restart of the app.
pub(super) fn exposes_user_auth() -> bool {
    std::fs::read_to_string(DROP_IN).is_ok_and(|text| text_exposes_user_auth(&text))
}

/// Any version of the drop-in from this one on has the line, so a later update keeps the check.
fn text_exposes_user_auth(text: &str) -> bool {
    text.lines().any(|line| line.trim() == EXPOSE_AUTH_INFO)
}

fn drop_in_state(content: Option<&str>) -> DropIn {
    match content {
        None => DropIn::Missing,
        Some(text) if text == drop_in_text() => DropIn::Current,
        Some(_) => DropIn::Outdated,
    }
}
const GROUP: &str = "com.apple.access_ssh";
const SERVICE: &str = "system/com.openssh.sshd";
/// Starts and stops the system services, Remote Login among them.
const LAUNCHCTL: &str = "/bin/launchctl";
const SERVICE_PLIST: &str = "/System/Library/LaunchDaemons/ssh.plist";
const SHARING_URL: &str = "x-apple.systempreferences:com.apple.preferences.sharing?Services_RemoteLogin";

/// Reads the state. It starts processes, so call it off the main thread.
pub fn status() -> RemoteAccess {
    let on = remote_login_on();
    let user = current_user();
    let password_login = match (&user, on) {
        (Some(user), true) => password_login(user),
        _ => PasswordLogin::Unknown,
    };
    // A file that is there but cannot be read is not known to be ours, so it counts as outdated.
    let drop_in = drop_in_state(
        Path::new(DROP_IN)
            .exists()
            .then(|| std::fs::read_to_string(DROP_IN).unwrap_or_default())
            .as_deref(),
    );
    RemoteAccess {
        remote_login: if on { RemoteLogin::On } else { RemoteLogin::Off },
        password_login,
        user_allowed: user.as_deref().and_then(|user| group_allows(user, GROUP)),
        managed_file: drop_in != DropIn::Missing,
        managed_current: drop_in == DropIn::Current,
        ssh_protected: protected(
            on,
            password_login,
            drop_in,
            drop_in_valid(),
            super::ssh::pins().is_ok(),
        ),
        macos_major: macos_major(),
    }
}

/// "SSH protected" holds only when every check passed: Remote Login answers, the server refuses
/// passwords, our drop-in is there with the current text, the local `sshd -t` accepts that text,
/// and the local ssh can build all the pinned lists.
fn protected(
    on: bool,
    password_login: PasswordLogin,
    drop_in: DropIn,
    valid: bool,
    pinned: bool,
) -> bool {
    on && password_login == PasswordLogin::Blocked && drop_in == DropIn::Current && valid && pinned
}

/// Whether the local `sshd -t` accepts our drop-in text. It runs once for each start of the
/// app, without root: a private folder holds a throw-away host key and a config that includes
/// the drop-in alone.
fn drop_in_valid() -> bool {
    static VALID: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VALID.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("lw-sshd-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let valid = super::ensure_private_dir(&dir).is_ok() && sshd_accepts(&dir, &drop_in_text());
        let _ = std::fs::remove_dir_all(&dir);
        valid
    })
}

/// Writes `text` as the only drop-in of a config in `dir` and asks `sshd -t` about it.
fn sshd_accepts(dir: &Path, text: &str) -> bool {
    let key = dir.join("host_key");
    let drop_ins = dir.join("sshd_config.d");
    let config = dir.join("sshd_config");
    let made = crate::spawn::command("/usr/bin/ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", ""])
        .arg("-f")
        .arg(&key)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    let Some(include) = drop_ins.to_str().filter(|path| !path.contains(char::is_whitespace)) else {
        return false;
    };
    if !made
        || std::fs::create_dir(&drop_ins).is_err()
        || std::fs::write(drop_ins.join("000-lazy-worker.conf"), text).is_err()
        || std::fs::write(&config, format!("Include {include}/*\nUsePAM no\n")).is_err()
    {
        return false;
    }
    crate::spawn::command("/usr/sbin/sshd")
        .arg("-t")
        .arg("-f")
        .arg(&config)
        .arg("-h")
        .arg(&key)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn macos_major() -> Option<u32> {
    let output = tool("/usr/bin/sw_vers")
        .arg("-productVersion")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    parse_major(&String::from_utf8_lossy(&output.stdout))
}

/// `12.7.6` and `26.6.2` give 12 and 26.
fn parse_major(version: &str) -> Option<u32> {
    version.trim().split('.').next()?.parse().ok()
}

fn remote_login_on() -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], 22));
    TcpStream::connect_timeout(&address, Duration::from_millis(500)).is_ok()
}

/// The user of this process, or nothing when the name is not one that is safe to pass on.
pub(crate) fn current_user() -> Option<String> {
    let output = tool("/usr/bin/id")
        .arg("-un")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let user = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && safe_user(&user)).then_some(user)
}

/// Asks the local server which methods it offers, without trying any.
fn password_login(user: &str) -> PasswordLogin {
    let output = tool(SSH)
        .args(["-F", "/dev/null"])
        .args(["-o", "BatchMode=yes"])
        .args(["-o", "PreferredAuthentications=none"])
        .args(["-o", "StrictHostKeyChecking=no"])
        .args(["-o", "UserKnownHostsFile=/dev/null"])
        .args(["-o", "GlobalKnownHostsFile=/dev/null"])
        .args(["-o", "ConnectTimeout=3"])
        .args(["-o", "LogLevel=ERROR"])
        .args(["-l", user, "--", "127.0.0.1", "true"])
        .stdin(Stdio::null())
        .output();
    match output {
        Ok(output) => parse_methods(&String::from_utf8_lossy(&output.stderr)),
        Err(_) => PasswordLogin::Unknown,
    }
}

/// Reads `Permission denied (publickey,password).` from the client.
fn parse_methods(stderr: &str) -> PasswordLogin {
    let Some(start) = stderr.find("Permission denied (") else {
        return PasswordLogin::Unknown;
    };
    let rest = &stderr[start + "Permission denied (".len()..];
    let Some(end) = rest.find(')') else {
        return PasswordLogin::Unknown;
    };
    let methods: Vec<&str> = rest[..end].split(',').map(str::trim).collect();
    if methods.iter().any(|m| matches!(*m, "password" | "keyboard-interactive")) {
        PasswordLogin::Allowed
    } else if methods == ["publickey"] {
        PasswordLogin::Blocked
    } else {
        PasswordLogin::Unknown
    }
}

/// Whether the system lets `user` use a service that has this access group. Without the group, it lets everyone.
pub(super) fn group_allows(user: &str, group: &str) -> Option<bool> {
    let output = crate::spawn::command("/usr/sbin/dseditgroup")
        .args(["-o", "checkmember", "-m", user, group])
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .ok()?;
    parse_membership(
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
    )
}

/// `yes <user> is a member of ...` or `no <user> is NOT a member of ...`. Without the group,
/// the system lets every user in.
pub(super) fn parse_membership(stdout: &str, stderr: &str) -> Option<bool> {
    match stdout.split_whitespace().next() {
        Some("yes") => Some(true),
        Some("no") => Some(false),
        _ if stdout.contains("Group not found") || stderr.contains("Group not found") => Some(true),
        _ => None,
    }
}

/// True when the server configuration reads the drop-in folder.
fn includes_drop_ins() -> bool {
    std::fs::read_to_string(SSHD_CONFIG).is_ok_and(|text| config_includes_drop_ins(&text))
}

fn config_includes_drop_ins(config: &str) -> bool {
    config.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next().is_some_and(|word| word.eq_ignore_ascii_case("Include"))
            && words.any(|word| word.starts_with(DROP_IN_DIR))
    })
}

/// The steps that write our drop-in. The text holds no double quote and no backslash, so it
/// needs no AppleScript escaping, and no data from outside. A copy of the file that is there
/// is kept first. The new file is copied in place and `sshd -t` checks it. When the server
/// refuses it, the kept copy comes back, or the file goes when there was none, so an update
/// never leaves passwords open. The steps end with `status` at 0 only when the new file stays.
/// A Mac that never had Remote Login on has no host keys, and `sshd -t` refuses any text
/// without one, so the missing default keys are made first, as macOS does when sshd first starts.
fn drop_in_steps() -> String {
    let lines = DROP_IN_LINES
        .iter()
        .map(|line| format!("echo '{line}'"))
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "/usr/bin/grep -Eqi '^[[:space:]]*Include[[:space:]].*{DROP_IN_DIR}/' {SSHD_CONFIG} || exit 3; \
         [ -d {DROP_IN_DIR} ] || /bin/mkdir -m 755 {DROP_IN_DIR} || exit 1; \
         tmp=$(/usr/bin/mktemp) || exit 1; \
         old=$(/usr/bin/mktemp) || exit 1; \
         had=0; [ -f {DROP_IN} ] && /bin/cp {DROP_IN} $old && had=1; \
         {{ {lines}; }} > $tmp; \
         /usr/bin/install -m 0644 -o root -g wheel $tmp {DROP_IN}; status=$?; \
         /bin/rm -f $tmp; \
         [ $status -eq 0 ] && {HOST_KEYS} > /dev/null && {SSHD_CHECK}; status=$?; \
         if [ $status -ne 0 ]; then \
         if [ $had -eq 1 ]; then /usr/bin/install -m 0644 -o root -g wheel $old {DROP_IN}; \
         else /bin/rm -f {DROP_IN}; fi; fi; \
         /bin/rm -f $old; "
    )
}

/// Adds `user` to the access group when the group exists and the user is not in it. It changes no other user.
/// The caller has checked the user name with `safe_user`.
pub(super) fn group_step(user: &str, group: &str) -> String {
    format!(
        "if /usr/sbin/dseditgroup -o read {group} > /dev/null 2>&1; then \
         /usr/sbin/dseditgroup -o checkmember -m {user} {group} > /dev/null 2>&1 \
         || /usr/sbin/dseditgroup -o edit -a {user} -t user {group} || exit 4; fi"
    )
}

/// Keys only, then the user in the access group, then Remote Login itself. Every step can run
/// again. `systemsetup` is not used because it needs Full Disk Access. The user name is the one
/// value that comes from outside, and `safe_user` has checked it.
fn enable_script(user: &str) -> Option<String> {
    if !safe_user(user) {
        return None;
    }
    let group = group_step(user, GROUP);
    Some(format!(
        "{} [ $status -eq 0 ] || exit $status; {group}; \
         {LAUNCHCTL} enable {SERVICE}; \
         {LAUNCHCTL} bootstrap system {SERVICE_PLIST} > /dev/null 2>&1; exit 0",
        drop_in_steps()
    ))
}

/// Turns Remote Login off and keeps it off after a restart. Our file stays, so the protection is
/// there again the moment Remote Login comes back on, however it is turned on.
fn disable_script() -> String {
    format!("{LAUNCHCTL} bootout {SERVICE} > /dev/null 2>&1; {LAUNCHCTL} disable {SERVICE}")
}

/// Runs a script through the macOS administrator prompt.
/// `failed` is the error for any failure that is not a cancelled prompt.
pub(super) fn run_as_administrator(script: &str, prompt: &str, failed: &'static str) -> Result<(), &'static str> {
    let result = crate::spawn::command("/usr/bin/osascript")
        .args([
            "-e",
            &format!("do shell script \"{script}\" with prompt \"{prompt}\" with administrator privileges"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .map_err(|_| failed)?;
    if result.status.success() {
        Ok(())
    } else if String::from_utf8_lossy(&result.stderr).contains("-128") {
        Err("adminCanceled")
    } else {
        Err(failed)
    }
}

/// Checks that the device ended up as `enable_remote_access` meant.
fn verdict(status: &RemoteAccess) -> Result<(), &'static str> {
    if status.remote_login != RemoteLogin::On {
        Err("remoteLoginStillOff")
    } else if status.user_allowed == Some(false) {
        Err("userStillNotAllowed")
    } else if status.password_login != PasswordLogin::Blocked {
        Err("passwordLoginStillAllowed")
    } else if !status.managed_current {
        Err("sshProtectionStillOutdated")
    } else {
        Ok(())
    }
}

/// Turns on remote access with one administrator prompt: keys only, this user allowed, Remote
/// Login on. The same prompt brings an outdated drop-in up to date. Returns the new state, or
/// the first thing that is still wrong.
pub fn enable_remote_access() -> Result<RemoteAccess, &'static str> {
    if !includes_drop_ins() {
        return Err("sshdNoInclude");
    }
    let script = current_user()
        .and_then(|user| enable_script(&user))
        .ok_or("remoteAccessChangeFailed")?;
    let updating = Path::new(DROP_IN).exists() && remote_login_on();
    let prompt = if updating {
        "Lazy Worker needs your permission to update the SSH protection of this device: keys only, ed25519 keys only, modern encryption, and a check of which paired key logs in."
    } else {
        "Lazy Worker needs your permission to turn on remote access to this device, for ed25519 keys only."
    };
    run_as_administrator(&script, prompt, "remoteAccessChangeFailed")?;
    // The server needs a moment to listen after it starts.
    let mut status = status();
    for _ in 0..6 {
        if status.remote_login == RemoteLogin::On {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        status = self::status();
    }
    verdict(&status).map(|()| status)
}

/// Turns remote access off: no device can log in to this one until it is turned on again.
pub fn disable_remote_access() -> Result<RemoteAccess, &'static str> {
    let prompt = "Lazy Worker needs your permission to turn off remote access to this device.";
    run_as_administrator(&disable_script(), prompt, "remoteAccessChangeFailed")?;
    // The server takes a moment to stop listening.
    let mut status = status();
    for _ in 0..6 {
        if status.remote_login == RemoteLogin::Off {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        status = self::status();
    }
    Ok(status)
}

/// Opens Sharing in System Settings. On macOS 13 and later the system turns this older address
/// into the Sharing pane with the Remote Login sheet open.
pub fn open_sharing_settings() -> Result<(), &'static str> {
    let opened = crate::spawn::command("/usr/bin/open")
        .arg(SHARING_URL)
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if opened { Ok(()) } else { Err("sharingSettingsFailed") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::testing::scratch;
    use std::fs;

    #[test]
    fn reads_the_methods_a_server_offers() {
        // OpenSSH 8.6 on macOS 12 with its defaults.
        let open = "alex@127.0.0.1: Permission denied (publickey,password,keyboard-interactive).\n";
        assert_eq!(parse_methods(open), PasswordLogin::Allowed);
        // OpenSSH 10 with the drop-in.
        assert_eq!(parse_methods("alex@127.0.0.1: Permission denied (publickey).\n"), PasswordLogin::Blocked);
        assert_eq!(parse_methods("Permission denied (publickey,password).\n"), PasswordLogin::Allowed);
        assert_eq!(parse_methods("Permission denied (keyboard-interactive).\n"), PasswordLogin::Allowed);
        assert_eq!(parse_methods("Permission denied (gssapi-with-mic).\n"), PasswordLogin::Unknown);
        assert_eq!(parse_methods("Permission denied (publickey,gssapi-with-mic).\n"), PasswordLogin::Unknown);
        assert_eq!(parse_methods("ssh: connect to host 127.0.0.1 port 22: Connection refused\n"), PasswordLogin::Unknown);
        assert_eq!(parse_methods("Permission denied (publickey"), PasswordLogin::Unknown);
        assert_eq!(parse_methods(""), PasswordLogin::Unknown);
    }

    #[test]
    fn reads_the_group_answer() {
        assert_eq!(parse_membership("yes alex is a member of com.apple.access_ssh\n", ""), Some(true));
        assert_eq!(parse_membership("no alex is NOT a member of com.apple.access_ssh\n", ""), Some(false));
        assert_eq!(parse_membership("Group not found.\n", ""), Some(true));
        assert_eq!(parse_membership("", "Group not found.\n"), Some(true));
        assert_eq!(parse_membership("Unable to find the user record\n", ""), None);
        assert_eq!(parse_membership("", ""), None);
    }

    #[test]
    fn finds_the_include_line_and_ignores_comments() {
        assert!(config_includes_drop_ins("Include /etc/ssh/sshd_config.d/*\nUsePAM yes\n"));
        assert!(config_includes_drop_ins("  include /etc/ssh/sshd_config.d/*\n"));
        assert!(!config_includes_drop_ins("# Include /etc/ssh/sshd_config.d/*\n"));
        assert!(!config_includes_drop_ins("UsePAM yes\n"));
    }

    #[test]
    fn the_scripts_are_fixed_and_safe_for_applescript() {
        let block = enable_script("first.last-2").unwrap();
        for script in [&block, &disable_script()] {
            assert!(!script.contains('"') && !script.contains('\\'));
        }
        assert!(block.contains(DROP_IN));
        assert!(block.contains(SSHD_CHECK));
        assert!(block.contains("-o root -g wheel"));
        for line in DROP_IN_LINES {
            assert!(block.contains(&format!("echo '{line}'")));
        }
        assert!(!block.contains("KbdInteractiveAuthentication"));
        // Turning off stops Remote Login and keeps it off, and leaves our file for the next time it is on.
        let off = disable_script();
        assert!(off.contains(&format!("bootout {SERVICE}")) && off.contains(&format!("disable {SERVICE}")));
        assert!(!off.contains(DROP_IN));
        // The shell accepts both as they are.
        for script in [block, off] {
            let check = crate::spawn::command("/bin/sh").args(["-n", "-c", &script]).status().unwrap();
            assert!(check.success());
        }
    }

    #[test]
    fn the_enable_script_has_one_interpolated_value_and_the_steps_in_order() {
        let script = enable_script("first.last-2").unwrap();
        assert!(!script.contains('"') && !script.contains('\\'));
        let host_keys = format!("{HOST_KEYS} > /dev/null");
        let (enable, bootstrap) = (format!("{LAUNCHCTL} enable {SERVICE}"), format!("{LAUNCHCTL} bootstrap system {SERVICE_PLIST}"));
        let order = [
            host_keys.as_str(),
            SSHD_CHECK,
            "dseditgroup -o edit -a first.last-2 -t user com.apple.access_ssh",
            enable.as_str(),
            bootstrap.as_str(),
        ];
        let at: Vec<usize> = order.iter().map(|part| script.find(part).unwrap()).collect();
        assert!(at.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(!script.contains("systemsetup"));
        // Without the user name the script is the same as for any other user.
        assert_eq!(script.replace("first.last-2", "x"), enable_script("x").unwrap());
        assert!(enable_script("a; reboot").is_none());
        assert!(enable_script("").is_none());
        let check = crate::spawn::command("/bin/sh").args(["-n", "-c", &script]).status().unwrap();
        assert!(check.success());
    }

    #[test]
    fn the_verdict_names_the_first_thing_still_wrong() {
        let good = RemoteAccess {
            remote_login: RemoteLogin::On,
            password_login: PasswordLogin::Blocked,
            user_allowed: Some(true),
            managed_file: true,
            managed_current: true,
            ssh_protected: true,
            macos_major: Some(26),
        };
        let outdated = RemoteAccess { managed_current: false, ssh_protected: false, ..good };
        assert_eq!(verdict(&outdated), Err("sshProtectionStillOutdated"));
        assert_eq!(verdict(&good), Ok(()));
        let off = RemoteAccess { remote_login: RemoteLogin::Off, password_login: PasswordLogin::Unknown, ..good };
        assert_eq!(verdict(&off), Err("remoteLoginStillOff"));
        let user = RemoteAccess { user_allowed: Some(false), password_login: PasswordLogin::Allowed, ..good };
        assert_eq!(verdict(&user), Err("userStillNotAllowed"));
        let open = RemoteAccess { password_login: PasswordLogin::Allowed, ..good };
        assert_eq!(verdict(&open), Err("passwordLoginStillAllowed"));
        assert_eq!(verdict(&RemoteAccess { user_allowed: None, ..good }), Ok(()));
    }

    #[test]
    fn an_older_drop_in_is_outdated_and_only_the_exact_text_is_current() {
        assert_eq!(drop_in_state(None), DropIn::Missing);
        assert_eq!(drop_in_state(Some(&drop_in_text())), DropIn::Current);
        // The text of 0.7.0, before the algorithm lines.
        let old = "# Lazy Worker: only keys can log in over SSH. Remove this file to allow passwords again.\n\
                   PasswordAuthentication no\nAuthenticationMethods publickey\n";
        assert_eq!(drop_in_state(Some(old)), DropIn::Outdated);
        assert_eq!(drop_in_state(Some("")), DropIn::Outdated);
        assert_eq!(drop_in_state(Some(drop_in_text().trim_end())), DropIn::Outdated);
        assert_eq!(drop_in_state(Some(&(drop_in_text() + "PasswordAuthentication yes\n"))), DropIn::Outdated);
        // The text of 0.8.3, before `ExposeAuthInfo`: outdated, and it does not name the key.
        let before = DROP_IN_LINES[..12].iter().map(|line| format!("{line}\n")).collect::<String>();
        assert_eq!(drop_in_state(Some(&before)), DropIn::Outdated);
        assert!(!text_exposes_user_auth(&before) && !text_exposes_user_auth(old) && !text_exposes_user_auth(""));
        assert!(text_exposes_user_auth(&drop_in_text()));
        assert!(text_exposes_user_auth(&(before + "ExposeAuthInfo yes\nSomeLaterLine x\n")));
        assert!(!text_exposes_user_auth("# ExposeAuthInfo yes\nExposeAuthInfo no\n"));
    }

    #[test]
    fn protected_needs_every_check() {
        use PasswordLogin::*;
        assert!(protected(true, Blocked, DropIn::Current, true, true));
        for (on, password, drop_in, valid, pinned) in [
            (false, Blocked, DropIn::Current, true, true),
            (true, Allowed, DropIn::Current, true, true),
            (true, Unknown, DropIn::Current, true, true),
            (true, Blocked, DropIn::Outdated, true, true),
            (true, Blocked, DropIn::Missing, true, true),
            (true, Blocked, DropIn::Current, false, true),
            (true, Blocked, DropIn::Current, true, false),
        ] {
            assert!(!protected(on, password, drop_in, valid, pinned));
        }
    }

    #[test]
    fn a_refused_update_brings_the_old_file_back_and_keeps_no_copy() {
        let steps = drop_in_steps();
        let order = [
            "/bin/cp /etc/ssh/sshd_config.d/000-lazy-worker.conf $old && had=1",
            "/usr/bin/install -m 0644 -o root -g wheel $tmp /etc/ssh/sshd_config.d/000-lazy-worker.conf",
            SSHD_CHECK,
            "if [ $had -eq 1 ]; then /usr/bin/install -m 0644 -o root -g wheel $old /etc/ssh/sshd_config.d/000-lazy-worker.conf",
            "else /bin/rm -f /etc/ssh/sshd_config.d/000-lazy-worker.conf",
            "/bin/rm -f $old",
        ];
        let at: Vec<usize> = order.iter().map(|part| steps.find(part).expect(part)).collect();
        assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "{steps}");
        // The kept copy and the restore run only when the server refused the new text.
        assert!(steps.contains("if [ $status -ne 0 ]; then"));
    }

    #[test]
    fn the_steps_run_as_written_against_a_folder_of_our_own() {
        // The same steps with the system paths moved to a scratch folder, and `sshd -t` and
        // `install` replaced by plain commands, show that a refused text restores the old file.
        let dir = scratch("steps");
        let run = |accept: bool, before: Option<&str>| -> Option<String> {
            let file = dir.join("000-lazy-worker.conf");
            let _ = fs::remove_file(&file);
            if let Some(text) = before {
                fs::write(&file, text).unwrap();
            }
            let script = drop_in_steps()
                .replace(DROP_IN, file.to_str().unwrap())
                .replace(DROP_IN_DIR, dir.to_str().unwrap())
                .replace(SSHD_CONFIG, dir.join("sshd_config").to_str().unwrap())
                .replace("/usr/bin/install -m 0644 -o root -g wheel", "/bin/cp")
                // `:` does nothing in sh, as the keys of a Mac that has them.
                .replace(HOST_KEYS, ":")
                .replace(SSHD_CHECK, if accept { "/usr/bin/true" } else { "/usr/bin/false" });
            fs::write(dir.join("sshd_config"), format!("Include {}/*\n", dir.display())).unwrap();
            let status = crate::spawn::command("/bin/sh").args(["-c", &format!("{script} exit $status")]).status().unwrap();
            assert_eq!(status.success(), accept);
            fs::read_to_string(&file).ok()
        };
        assert_eq!(run(true, None), Some(drop_in_text()));
        assert_eq!(run(true, Some("old\n")), Some(drop_in_text()));
        assert_eq!(run(false, Some("old\n")).as_deref(), Some("old\n"));
        assert_eq!(run(false, None), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_the_macos_major_version() {
        assert_eq!(parse_major("12.7.6\n"), Some(12));
        assert_eq!(parse_major("26.6.2"), Some(26));
        assert_eq!(parse_major(""), None);
    }

    #[test]
    fn the_sshd_test_accepts_the_drop_in_and_applies_it() {
        if !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let dir = scratch("sshd");
        let key = dir.join("host_key");
        let keygen = crate::spawn::command("/usr/bin/ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", ""])
            .arg("-f")
            .arg(&key)
            .status()
            .unwrap();
        assert!(keygen.success());
        let drop_ins = dir.join("sshd_config.d");
        fs::create_dir(&drop_ins).unwrap();
        fs::write(drop_ins.join("000-lazy-worker.conf"), DROP_IN_LINES.join("\n") + "\n").unwrap();
        let config = dir.join("sshd_config");
        fs::write(
            &config,
            format!("Include {}/*\nPasswordAuthentication yes\nUsePAM no\n", drop_ins.display()),
        )
        .unwrap();
        let sshd = |flag: &str| {
            crate::spawn::command("/usr/sbin/sshd")
                .arg(flag)
                .arg("-f")
                .arg(&config)
                .arg("-h")
                .arg(&key)
                .output()
                .unwrap()
        };
        let checked = sshd("-t");
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
        let effective = String::from_utf8_lossy(&sshd("-T").stdout).to_lowercase();
        let value = |name: &str| -> String {
            effective
                .lines()
                .find_map(|line| line.strip_prefix(&format!("{name} ")))
                .unwrap_or_else(|| panic!("no {name}\n{effective}"))
                .to_owned()
        };
        assert_eq!(value("passwordauthentication"), "no");
        assert_eq!(value("authenticationmethods"), "publickey");
        assert_eq!(value("permitrootlogin"), "no");
        assert_eq!(value("permitemptypasswords"), "no");
        assert_eq!(value("maxauthtries"), "3");
        assert_eq!(value("logingracetime"), "20");
        assert_eq!(value("exposeauthinfo"), "yes");
        // What stays of each default list on this sshd.
        let list = |name: &str| -> Vec<String> { value(name).split(',').map(str::to_owned).collect() };
        for kex in list("kexalgorithms") {
            assert!(kex.starts_with("curve25519-") || kex.starts_with("sntrup761x25519-") || kex.starts_with("mlkem768x25519-"), "{kex}");
        }
        assert!(list("kexalgorithms").contains(&"curve25519-sha256".to_owned()));
        let mut ciphers = list("ciphers");
        ciphers.sort();
        assert_eq!(ciphers, ["aes128-gcm@openssh.com", "aes256-gcm@openssh.com", "chacha20-poly1305@openssh.com"]);
        let mut macs = list("macs");
        macs.sort();
        assert_eq!(macs, ["hmac-sha2-256-etm@openssh.com", "hmac-sha2-512-etm@openssh.com"]);
        for name in ["hostkeyalgorithms", "pubkeyacceptedalgorithms"] {
            let keys = list(name);
            assert!(keys.contains(&"ssh-ed25519".to_owned()), "{name}");
            for key in keys {
                assert!(key.starts_with("ssh-ed25519") || key.starts_with("sk-ssh-ed25519"), "{name}: {key}");
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_validity_check_runs_without_root_and_refuses_a_bad_line() {
        if !Path::new("/usr/sbin/sshd").exists() {
            return;
        }
        let good = scratch("sshd-good");
        assert!(sshd_accepts(&good, &drop_in_text()));
        let bad = scratch("sshd-bad");
        assert!(!sshd_accepts(&bad, &(drop_in_text() + "KexAlgorithms no-such-kex\n")));
        assert!(drop_in_valid());
        fs::remove_dir_all(good).unwrap();
        fs::remove_dir_all(bad).unwrap();
    }
}
