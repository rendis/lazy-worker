//! The macOS adapter of `LinkPriority`: the radio of Apple's device-to-device links (`awdl0`) leaves the Wi-Fi channel
//! about twice a second, which stalls traffic for 25 to 100 ms. macOS raises it again within seconds when it is put
//! down, so a hold puts it down about once a second, and up again when it ends.
//!
//! Both commands need root. The person gives that once, as `lid.rs` does for the lid: a sudoers rule lets this user run
//! these two `ifconfig` commands and nothing else, without a password.

use crate::platform::{Code, LinkPriority, LINK_PRIORITY_CANCELED, LINK_PRIORITY_FAILED};
use std::{
    path::Path,
    process::Stdio,
    sync::{mpsc, Arc, OnceLock},
    thread,
    time::Duration,
};

const IFCONFIG: &str = "/sbin/ifconfig";
const RULE: &str = "/etc/sudoers.d/lazy-worker-awdl";
/// How often the radio is put down while a hold lasts.
const EVERY: Duration = Duration::from_secs(1);

pub fn adapter() -> Arc<dyn LinkPriority> {
    Arc::new(Awdl { user: OnceLock::new() })
}

struct Awdl {
    /// The user this process runs as, asked once.
    user: OnceLock<Option<String>>,
}

impl Awdl {
    fn user(&self) -> Option<&str> {
        // The name comes from the user id of this process, never from the environment, which whoever started the
        // app can set.
        self.user.get_or_init(|| crate::remote::access::current_user().filter(|user| crate::lid::safe_user(user))).as_deref()
    }
}

/// The rule file, exactly: one line, as `echo` writes it.
fn rule(user: &str) -> String {
    format!("{user} ALL=(root) NOPASSWD: {IFCONFIG} awdl0 down, {IFCONFIG} awdl0 up\n")
}

/// The script that the administrator prompt runs. The user name is its only interpolated value, and it has passed
/// `safe_user`. It holds no double quote or backslash, so it needs no AppleScript escaping. `visudo` checks the rule
/// first, so a bad file never reaches `/etc/sudoers.d`. The file is root's alone, as `lid.rs` installs its own.
fn script(user: &str) -> String {
    let line = rule(user);
    let line = line.trim_end();
    format!(
        "tmp=$(/usr/bin/mktemp) && echo '{line}' > $tmp \
         && /usr/sbin/visudo -cf $tmp && /usr/bin/install -m 0440 -o root -g wheel $tmp {RULE}; \
         status=$?; /bin/rm -f $tmp; exit $status"
    )
}

fn sudo_ifconfig(state: &str) -> bool {
    crate::spawn::command("/usr/bin/sudo")
        .args(["-n", IFCONFIG, "awdl0", state])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

impl LinkPriority for Awdl {
    /// By the rule file, never by `sudo -l`, which also succeeds for a command that still needs a password. Only
    /// root reads the file, so its being there is the answer, as for the lid; an account that is not an
    /// administrator gets the same answer.
    fn ready(&self) -> bool {
        self.user().is_some() && Path::new(RULE).exists()
    }

    fn authorize(&self) -> Result<(), Code> {
        // The rule file may be another account's, or one that the system does not take: only a command that
        // runs says so. Bringing the radio up changes nothing while nothing holds it down.
        if self.ready() && sudo_ifconfig("up") {
            return Ok(());
        }
        let user = self.user().ok_or(LINK_PRIORITY_FAILED)?;
        let script = script(user);
        let prompt = "Lazy Worker needs permission to pause AirDrop and Handoff while an application of another device is used here.";
        let result = crate::spawn::command("/usr/bin/osascript")
            .args(["-e", &format!("do shell script \"{script}\" with prompt \"{prompt}\" with administrator privileges")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .output()
            .map_err(|_| LINK_PRIORITY_FAILED)?;
        if result.status.success() && self.ready() && sudo_ifconfig("up") {
            Ok(())
        } else if String::from_utf8_lossy(&result.stderr).contains("-128") {
            Err(LINK_PRIORITY_CANCELED)
        } else {
            Err(LINK_PRIORITY_FAILED)
        }
    }

    fn hold(&self) -> Result<Box<dyn Send>, Code> {
        // The first round does not wait a second, and says whether the rule works: a hold that pauses nothing is none.
        if !self.ready() || !sudo_ifconfig("down") {
            return Err(LINK_PRIORITY_FAILED);
        }
        let (stop, stopped) = mpsc::channel::<()>();
        let worker = thread::Builder::new()
            .name("link-priority".into())
            .spawn(move || {
                // A timeout is the next round. A message or a dropped sender is the end.
                while stopped.recv_timeout(EVERY) == Err(mpsc::RecvTimeoutError::Timeout) {
                    sudo_ifconfig("down");
                }
                sudo_ifconfig("up");
            })
            .map_err(|_| {
                sudo_ifconfig("up");
                LINK_PRIORITY_FAILED
            })?;
        Ok(Box::new(Hold { stop: Some(stop), worker: Some(worker) }))
    }
}

/// The radio stays down while this lives. Dropping it brings the radio back before it returns, so a new hold
/// never meets the end of an old one.
struct Hold {
    stop: Option<mpsc::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for Hold {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_allows_the_two_commands_and_nothing_else() {
        assert_eq!(
            rule("ana"),
            "ana ALL=(root) NOPASSWD: /sbin/ifconfig awdl0 down, /sbin/ifconfig awdl0 up\n"
        );
    }

    #[test]
    fn the_script_checks_the_rule_before_it_installs_it_and_carries_only_the_user() {
        let script = script("ana");
        let check = script.find("visudo -cf").unwrap();
        let install = script.find("install -m 0440").unwrap();
        assert!(check < install);
        assert!(script.contains(&format!("echo '{}'", rule("ana").trim_end())));
        assert!(script.contains(RULE));
        assert!(!script.contains('"') && !script.contains('\\'));
    }
}
