//! The macOS adapter of `Power`: `caffeinate` holds the sleep assertions, and `pmset` tells the power source.
//!
//! The lid has one system-wide switch, `pmset disablesleep`, and changing it needs root. The person grants that once: a
//! sudoers rule lets this user run those two `pmset` commands without a password.

use crate::platform::{AwakeHold, Code, KeepAwake, Power};
use std::{
    os::unix::process::CommandExt,
    path::Path,
    process::{self, Child, Stdio},
    sync::Arc,
};

const PMSET: &str = "/usr/bin/pmset";
const SUDO: &str = "/usr/bin/sudo";
const CAFFEINATE: &str = "/usr/bin/caffeinate";
/// Runs on its own after the app. Its arguments: the seconds, the file of the lid or nothing, the flags of `caffeinate`,
/// and the command that lets the lid sleep. `rm` without `-f` works for one of the two that want the file: this, or
/// the next run of the app, which renames it.
const PAST_EXIT: &str = r#"seconds=$1 lid=$2 flags=$3; shift 3
/usr/bin/caffeinate $flags -t "$seconds" &
/bin/sleep "$seconds"
[ -z "$lid" ] || { /bin/rm "$lid" && exec "$@"; }"#;
const RULE: &str = "/etc/sudoers.d/lazy-worker-lid";

pub fn adapter() -> Arc<dyn Power> {
    Arc::new(Commands)
}

struct Commands;

fn flags(how: &KeepAwake) -> impl Iterator<Item = &'static str> {
    [
        (how.system_idle, "-i"),
        (how.display, "-d"),
        (how.disk, "-m"),
        (how.system_on_charger, "-s"),
        (how.user_active, "-u"),
    ]
    .into_iter()
    .filter_map(|(on, flag)| on.then_some(flag))
}

struct Assertion {
    child: Child,
    timed: bool,
}

impl AwakeHold for Assertion {
    fn held(&mut self) -> Result<bool, Code> {
        match self.child.try_wait() {
            Ok(None) => Ok(true),
            Ok(Some(status)) if self.timed && status.success() => Ok(false),
            _ => Err("caffeinateExited"),
        }
    }
}

impl Drop for Assertion {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn hold_past_exit(how: &KeepAwake, seconds: u32, lid: Option<&Path>, lid_sleeps: &[&str]) -> Result<Child, Code> {
    crate::spawn::command("/bin/sh")
        .args(["-c", PAST_EXIT, "sh", &seconds.to_string()])
        .arg(lid.unwrap_or(Path::new("")))
        .arg(flags(how).collect::<Vec<_>>().join(" "))
        .args(lid_sleeps)
        // macOS ends what is left in the group of an app that ended.
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "caffeinateStartFailed")
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let output = crate::spawn::command(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

impl Power for Commands {
    fn supports(&self) -> KeepAwake {
        KeepAwake { system_idle: true, display: true, disk: true, system_on_charger: true, user_active: true }
    }

    fn hold(&self, how: &KeepAwake, seconds: Option<u32>) -> Result<Box<dyn AwakeHold>, Code> {
        let mut command = crate::spawn::command(CAFFEINATE);
        // Watch the app itself so a forced exit also releases the assertion.
        command.args(flags(how)).arg("-w").arg(process::id().to_string());
        if let Some(seconds) = seconds {
            command.arg("-t").arg(seconds.to_string());
        }
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "caffeinateStartFailed")?;
        Ok(Box::new(Assertion { child, timed: seconds.is_some() }))
    }

    fn hold_past_exit(&self, how: &KeepAwake, seconds: u32, lid: Option<&Path>) -> Result<(), Code> {
        hold_past_exit(how, seconds, lid, &[SUDO, "-n", PMSET, "-a", "disablesleep", "0"]).map(drop)
    }

    fn on_charger(&self) -> Option<bool> {
        output(PMSET, &["-g", "batt"]).and_then(|source| parse_on_charger(&source))
    }

    fn supports_lid(&self) -> bool {
        true
    }

    fn lid_sleep_disabled(&self) -> bool {
        output(PMSET, &["-g"]).is_some_and(|settings| parse_sleep_disabled(&settings))
    }

    fn set_lid_sleep_disabled(&self, disabled: bool) -> Result<(), Code> {
        let value = if disabled { "1" } else { "0" };
        output(SUDO, &["-n", PMSET, "-a", "disablesleep", value]).map(|_| ()).ok_or("lidChangeFailed")
    }

    /// True when the rule is installed.
    /// `sudo -l` cannot answer this: it also succeeds for a command that still needs a password.
    fn lid_authorized(&self) -> bool {
        Path::new(RULE).exists()
    }

    /// Installs the sudoers rule through the macOS administrator prompt.
    /// `visudo` checks the rule first, so a bad file never reaches `/etc/sudoers.d`.
    fn authorize_lid(&self) -> Result<(), Code> {
        // The name comes from the user id of this process, never from the environment, which
        // whoever started the app can set.
        let user = crate::platform::safe_current_user().ok_or("lidAuthorizationFailed")?;
        // The script holds no double quote or backslash, so it needs no AppleScript escaping.
        let script = format!(
            "tmp=$(/usr/bin/mktemp) && echo '{user} ALL=(root) NOPASSWD: {PMSET} -a disablesleep 0, {PMSET} -a disablesleep 1' > $tmp \
             && /usr/sbin/visudo -cf $tmp && /usr/bin/install -m 0440 -o root -g wheel $tmp {RULE}; \
             status=$?; /bin/rm -f $tmp; exit $status"
        );
        let prompt = "Lazy Worker needs permission to keep your Mac awake with the lid closed.";
        let result = crate::spawn::command("/usr/bin/osascript")
            .args(["-e", &format!("do shell script \"{script}\" with prompt \"{prompt}\" with administrator privileges")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .output()
            .map_err(|_| "lidAuthorizationFailed")?;
        if result.status.success() && self.lid_authorized() {
            Ok(())
        } else if String::from_utf8_lossy(&result.stderr).contains("-128") {
            Err("lidAuthorizationCanceled")
        } else {
            Err("lidAuthorizationFailed")
        }
    }
}

/// Reads `SleepDisabled` from the output of `pmset -g`.
fn parse_sleep_disabled(settings: &str) -> bool {
    settings.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some("SleepDisabled") && words.next() == Some("1")
    })
}

/// Reads the power source from the output of `pmset -g batt`, or `None` when it names no source.
fn parse_on_charger(source: &str) -> Option<bool> {
    source
        .lines()
        .find_map(|line| line.trim().strip_prefix("Now drawing from "))
        .map(|name| name.contains("AC Power"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_field_is_its_flag_of_caffeinate() {
        let all = KeepAwake { system_idle: true, display: true, disk: true, system_on_charger: true, user_active: true };
        assert_eq!(flags(&all).collect::<Vec<_>>(), ["-i", "-d", "-m", "-s", "-u"]);
        assert_eq!(flags(&KeepAwake::default()).count(), 0);
    }

    #[test]
    fn a_hold_lasts_until_its_time_is_over() {
        let mut hold = Commands.hold(&KeepAwake { system_idle: true, ..KeepAwake::default() }, Some(1)).unwrap();
        assert_eq!(hold.held(), Ok(true));
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while hold.held() == Ok(true) && std::time::Instant::now() < limit {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(hold.held(), Ok(false));
    }

    #[test]
    fn the_lid_sleeps_again_only_when_no_new_run_came_for_it() {
        let directory = crate::remote::testing::scratch("past-exit");
        let (lid, slept) = (directory.join("handed lid"), directory.join("slept"));
        let run = |taken: bool| {
            std::fs::write(&lid, []).unwrap();
            let how = KeepAwake { system_idle: true, disk: true, ..KeepAwake::default() };
            let mut child = hold_past_exit(&how, 1, Some(&lid), &["/usr/bin/touch", slept.to_str().unwrap()]).unwrap();
            if taken {
                std::fs::rename(&lid, directory.join("taken")).unwrap();
            }
            child.wait().unwrap();
            slept.exists()
        };
        assert!(!run(true), "the new run has it, so its lid stays awake");
        assert!(run(false) && !lid.exists());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn reads_the_power_source() {
        assert_eq!(parse_on_charger("Now drawing from 'AC Power'\n -InternalBattery-0 80%; charging\n"), Some(true));
        assert_eq!(parse_on_charger("Now drawing from 'Battery Power'\n -InternalBattery-0 80%; discharging\n"), Some(false));
        assert_eq!(parse_on_charger(""), None);
        assert_eq!(parse_on_charger("No power source information\n"), None);
    }

    #[test]
    fn reads_the_system_switch() {
        assert!(parse_sleep_disabled(
            " SleepDisabled\t\t1\n Sleep On Power Button 1\n"
        ));
        assert!(!parse_sleep_disabled(" SleepDisabled\t\t0\n"));
        assert!(!parse_sleep_disabled(
            " sleep                1 (sleep prevented by caffeinate)\n"
        ));
    }
}
