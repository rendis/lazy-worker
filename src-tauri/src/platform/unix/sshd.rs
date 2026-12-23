//! The OpenSSH server of the system, which macOS and Linux both have: our settings for it, and what it lets in.
//!
//! Passwords stay out of it with one drop-in file of our own in `sshd_config.d`. The file is written with a fixed script
//! that an administrator runs, and the server's own `sshd -t` must accept it before it stays.

use super::ssh_tools;
use crate::platform::imp::posix::ROOT_GROUP;
use std::{
    net::{SocketAddr, TcpStream},
    path::Path,
    process::Stdio,
    time::Duration,
};

const SSHD: &str = "/usr/sbin/sshd";
const SSHD_CONFIG: &str = "/etc/ssh/sshd_config";
const DROP_IN_DIR: &str = "/etc/ssh/sshd_config.d";
const DROP_IN: &str = "/etc/ssh/sshd_config.d/000-lazy-worker.conf";
/// Fixed text that every OpenSSH from 8.6 on accepts. The algorithm lines remove names from the
/// default list of the server (`-` with wildcards), so none of them depends on the local version.
/// What stays: ML-KEM, sntrup761 and curve25519 key exchange; ChaCha20-Poly1305 and AES-GCM;
/// the `-etm` SHA-2 MACs; and ed25519 for host keys and for every user key. The last one also
/// locks out the RSA and ECDSA keys of the user for any SSH login to this device: the owner chose
/// the strongest setting with no middle ground. `ExposeAuthInfo` (OpenSSH 7.6 on) names to the
/// session the key that sshd accepted, which the app socket checks (`remote::user_auth`).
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
pub fn drop_in_text() -> String {
    DROP_IN_LINES.iter().map(|line| format!("{line}\n")).collect()
}

/// Where our drop-in stands: absent, written by an older version, or the current text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropIn {
    Missing,
    Outdated,
    Current,
}

/// Whether the drop-in on disk tells sshd to name the accepted key to each session. Only root can
/// change the file, so a process of this user cannot turn the check off. It is read on each check,
/// so an update applies to the next connection without a restart of the app.
pub fn exposes_user_auth() -> bool {
    std::fs::read_to_string(DROP_IN).is_ok_and(|text| text_exposes_user_auth(&text))
}

/// Any version of the drop-in from this one on has the line, so a later update keeps the check.
fn text_exposes_user_auth(text: &str) -> bool {
    text.lines().any(|line| line.trim() == EXPOSE_AUTH_INFO)
}

/// Where our file stands now. One that is there but cannot be read is not known to be ours, so it counts as outdated.
pub fn drop_in() -> DropIn {
    let there = Path::new(DROP_IN).exists();
    drop_in_state(there.then(|| std::fs::read_to_string(DROP_IN).unwrap_or_default()).as_deref())
}

fn drop_in_state(content: Option<&str>) -> DropIn {
    match content {
        None => DropIn::Missing,
        Some(text) if text == drop_in_text() => DropIn::Current,
        Some(_) => DropIn::Outdated,
    }
}

/// Whether the local `sshd -t` accepts our drop-in text. It runs once for each start of the
/// app, without root: a private folder holds a throw-away host key and a config that includes
/// the drop-in alone.
pub fn drop_in_valid() -> bool {
    static VALID: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VALID.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("lw-sshd-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let valid = crate::platform::ensure_private_dir(&dir).is_ok() && sshd_accepts(&dir, &drop_in_text());
        let _ = std::fs::remove_dir_all(&dir);
        valid
    })
}

/// Writes `text` as the only drop-in of a config in `dir` and asks `sshd -t` about it.
fn sshd_accepts(dir: &Path, text: &str) -> bool {
    let key = dir.join("host_key");
    let drop_ins = dir.join("sshd_config.d");
    let config = dir.join("sshd_config");
    let made = crate::spawn::command(ssh_tools::keygen())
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
    crate::spawn::command(SSHD)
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

/// Whether the server takes connections of this device.
pub fn listening() -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], 22));
    TcpStream::connect_timeout(&address, Duration::from_millis(500)).is_ok()
}

/// Whether the server takes a password from `user`. It asks which methods the server offers, without trying any.
pub fn takes_password(user: &str) -> Option<bool> {
    let output = crate::spawn::command(ssh_tools::client())
        .env_clear()
        .envs(ssh_tools::environment())
        .args(["-F", ssh_tools::NO_FILE])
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
    parse_methods(&String::from_utf8_lossy(&output.ok()?.stderr))
}

/// Reads `Permission denied (publickey,password).` from the client.
fn parse_methods(stderr: &str) -> Option<bool> {
    let (_, rest) = stderr.split_once("Permission denied (")?;
    let methods: Vec<&str> = rest.split_once(')')?.0.split(',').map(str::trim).collect();
    if methods.iter().any(|method| matches!(*method, "password" | "keyboard-interactive")) {
        Some(true)
    } else {
        (methods == ["publickey"]).then_some(false)
    }
}

/// True when the server configuration reads the drop-in folder.
pub fn includes_drop_ins() -> bool {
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
/// needs no escaping where a system wraps the script, and no data from outside. A copy of the file that is there
/// is kept first. The new file is copied in place and `sshd -t` checks it. When the server
/// refuses it, the kept copy comes back, or the file goes when there was none, so an update
/// never leaves passwords open. The steps end with `status` at 0 only when the new file stays.
/// A device that never had its server on may have no host keys, and `sshd -t` refuses any text
/// without one, so the missing default keys are made first, as the system does when sshd first starts.
pub fn drop_in_steps() -> String {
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
         /usr/bin/install -m 0644 -o root -g {ROOT_GROUP} $tmp {DROP_IN}; status=$?; \
         /bin/rm -f $tmp; \
         [ $status -eq 0 ] && {HOST_KEYS} > /dev/null && {SSHD_CHECK}; status=$?; \
         if [ $status -ne 0 ]; then \
         if [ $had -eq 1 ]; then /usr/bin/install -m 0644 -o root -g {ROOT_GROUP} $old {DROP_IN}; \
         else /bin/rm -f {DROP_IN}; fi; fi; \
         /bin/rm -f $old; "
    )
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
        assert_eq!(parse_methods(open), Some(true));
        // OpenSSH 10 with the drop-in.
        assert_eq!(parse_methods("alex@127.0.0.1: Permission denied (publickey).\n"), Some(false));
        assert_eq!(parse_methods("Permission denied (publickey,password).\n"), Some(true));
        assert_eq!(parse_methods("Permission denied (keyboard-interactive).\n"), Some(true));
        assert_eq!(parse_methods("Permission denied (gssapi-with-mic).\n"), None);
        assert_eq!(parse_methods("Permission denied (publickey,gssapi-with-mic).\n"), None);
        assert_eq!(parse_methods("ssh: connect to host 127.0.0.1 port 22: Connection refused\n"), None);
        assert_eq!(parse_methods("Permission denied (publickey"), None);
        assert_eq!(parse_methods(""), None);
    }

    #[test]
    fn finds_the_include_line_and_ignores_comments() {
        assert!(config_includes_drop_ins("Include /etc/ssh/sshd_config.d/*\nUsePAM yes\n"));
        assert!(config_includes_drop_ins("  include /etc/ssh/sshd_config.d/*\n"));
        assert!(!config_includes_drop_ins("# Include /etc/ssh/sshd_config.d/*\n"));
        assert!(!config_includes_drop_ins("UsePAM yes\n"));
    }

    #[test]
    fn the_steps_are_fixed_and_a_shell_accepts_them() {
        let steps = drop_in_steps();
        assert!(!steps.contains('"') && !steps.contains('\\'));
        assert!(steps.contains(DROP_IN) && steps.contains(SSHD_CHECK));
        for line in DROP_IN_LINES {
            assert!(steps.contains(&format!("echo '{line}'")));
        }
        assert!(!steps.contains("KbdInteractiveAuthentication"));
        assert!(crate::spawn::command("/bin/sh").args(["-n", "-c", &steps]).status().unwrap().success());
    }

    #[test]
    fn a_refused_update_brings_the_old_file_back_and_keeps_no_copy() {
        let steps = drop_in_steps();
        let order = [
            "/bin/cp /etc/ssh/sshd_config.d/000-lazy-worker.conf $old && had=1",
            &format!("{} $tmp /etc/ssh/sshd_config.d/000-lazy-worker.conf", install()),
            SSHD_CHECK,
            &format!("if [ $had -eq 1 ]; then {} $old /etc/ssh/sshd_config.d/000-lazy-worker.conf", install()),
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
                .replace(&install(), "/bin/cp")
                // `:` does nothing in sh, as the keys of a device that has them.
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
    fn the_sshd_test_accepts_the_drop_in_and_applies_it() {
        if !Path::new(SSHD).exists() {
            return;
        }
        let dir = scratch("sshd");
        let key = dir.join("host_key");
        let keygen = crate::spawn::command(ssh_tools::keygen())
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
            crate::spawn::command(SSHD)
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
        if !Path::new(SSHD).exists() {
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

    /// What puts a file of root in place.
    fn install() -> String {
        format!("/usr/bin/install -m 0644 -o root -g {ROOT_GROUP}")
    }
}
