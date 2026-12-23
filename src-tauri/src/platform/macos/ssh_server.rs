//! The macOS adapter of `SshServer`: Remote Login, with our settings.

use super::administrator::{self, group_allows, group_step, LAUNCHCTL};
use crate::platform::{safe_current_user, safe_user, unix::sshd::{self, DropIn}, Code, RemoteLoginFacts, SshServer};
use std::{
    net::{SocketAddr, TcpStream},
    sync::Arc,
    time::Duration,
};

const GROUP: &str = "com.apple.access_ssh";
const SERVICE: &str = "system/com.openssh.sshd";
const SERVICE_PLIST: &str = "/System/Library/LaunchDaemons/ssh.plist";
const FAILED: Code = "remoteAccessChangeFailed";

pub fn adapter() -> Arc<dyn SshServer> {
    Arc::new(RemoteLogin)
}

struct RemoteLogin;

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
        sshd::drop_in_steps()
    ))
}

/// Turns Remote Login off and keeps it off after a restart. Our file stays, so the protection is
/// there again the moment Remote Login comes back on, however it is turned on.
fn disable_script() -> String {
    format!("{LAUNCHCTL} bootout {SERVICE} > /dev/null 2>&1; {LAUNCHCTL} disable {SERVICE}")
}

/// Whether the server takes connections of this device.
fn listening() -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], 22));
    TcpStream::connect_timeout(&address, Duration::from_millis(500)).is_ok()
}

impl SshServer for RemoteLogin {
    fn status(&self) -> RemoteLoginFacts {
        let user = safe_current_user();
        let on = listening();
        let drop_in = sshd::drop_in();
        RemoteLoginFacts {
            on,
            password_login: user.as_deref().filter(|_| on).and_then(sshd::takes_password),
            user_allowed: user.as_deref().and_then(|user| group_allows(user, GROUP)),
            managed: drop_in != DropIn::Missing,
            managed_current: drop_in == DropIn::Current,
            settings_accepted: sshd::drop_in_valid(),
        }
    }

    fn enable(&self) -> Result<(), Code> {
        if !sshd::includes_drop_ins() {
            return Err("sshdNoInclude");
        }
        let script = safe_current_user().and_then(|user| enable_script(&user)).ok_or(FAILED)?;
        let prompt = if sshd::drop_in() != DropIn::Missing && listening() {
            "Lazy Worker needs your permission to update the SSH protection of this device: keys only, ed25519 keys only, modern encryption, and a check of which paired key logs in."
        } else {
            "Lazy Worker needs your permission to turn on remote access to this device, for ed25519 keys only."
        };
        administrator::run(&script, prompt, FAILED)
    }

    fn disable(&self) -> Result<(), Code> {
        administrator::run(&disable_script(), "Lazy Worker needs your permission to turn off remote access to this device.", FAILED)
    }

    fn names_accepted_key(&self) -> bool {
        sshd::exposes_user_auth()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scripts_are_fixed_and_safe_for_applescript() {
        let block = enable_script("first.last-2").unwrap();
        for script in [&block, &disable_script()] {
            assert!(!script.contains('"') && !script.contains('\\'));
        }
        // Turning off stops Remote Login and keeps it off, and leaves our file for the next time it is on.
        let off = disable_script();
        assert!(off.contains(&format!("bootout {SERVICE}")) && off.contains(&format!("disable {SERVICE}")));
        assert!(!off.contains("sshd_config.d"));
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
        let (enable, bootstrap) = (format!("{LAUNCHCTL} enable {SERVICE}"), format!("{LAUNCHCTL} bootstrap system {SERVICE_PLIST}"));
        let order = [
            "/usr/sbin/sshd -t",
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
}
