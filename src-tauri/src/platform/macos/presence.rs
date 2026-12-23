//! The macOS adapter of `Presence`: the activity helper moves the pointer, which needs the Accessibility permission.

use super::activity_helper;
use crate::platform::{Code, InputPermission, KeepAwake, Pane, Presence, PresenceSession};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Stdio},
    sync::Arc,
};

pub fn adapter() -> Arc<dyn Presence> {
    Arc::new(Helper)
}

struct Helper;

/// The helper holds the sleep assertion for as long as it runs.
fn awake_argument(awake: &KeepAwake) -> &'static str {
    if awake.system_idle {
        "always"
    } else {
        "charger"
    }
}

struct Worker(Child);

impl PresenceSession for Worker {
    fn running(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.0.stdin.take();
        if self.running() {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

impl Presence for Helper {
    fn supported(&self) -> bool {
        true
    }

    fn permission(&self) -> InputPermission {
        let Ok(output) = activity_helper::command()
            .and_then(|mut command| command.arg("--accessibility-status").stderr(Stdio::null()).output())
        else {
            return InputPermission::Unavailable;
        };
        match (output.status.success(), output.stdout.as_slice()) {
            (true, b"granted\n") => InputPermission::Granted,
            (true, b"required\n") => InputPermission::Required,
            _ => InputPermission::Unavailable,
        }
    }

    fn request_permission(&self) -> Result<(), Code> {
        super::settings().open(Pane::Accessibility).map_err(|_| "accessibilityRequestFailed")
    }

    fn start(&self, awake: &KeepAwake) -> Result<Box<dyn PresenceSession>, Code> {
        let child = activity_helper::command()
            .map_err(|_| "workerUnavailable")?
            .arg("--awake")
            .arg(awake_argument(awake))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "workerUnavailable")?;

        let mut worker = Worker(child);
        let mut response = String::new();
        let Some(stdout) = worker.0.stdout.take() else {
            return Err("workerUnavailable");
        };
        if BufReader::new(stdout).read_line(&mut response).is_err() {
            return Err("workerUnavailable");
        }

        match response.trim() {
            "ready" => Ok(Box::new(worker)),
            "permissionRequired" => Err("permissionRequired"),
            "idleMonitorUnavailable" => Err("idleMonitorUnavailable"),
            _ => Err("workerUnavailable"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_awake_choice_reaches_the_helper_as_its_own_word() {
        assert_eq!(awake_argument(&KeepAwake { system_on_charger: true, ..KeepAwake::default() }), "charger");
        assert_eq!(awake_argument(&KeepAwake { system_idle: true, ..KeepAwake::default() }), "always");
    }
}
