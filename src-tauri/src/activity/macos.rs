use crate::preferences::ActivityAwake;
use std::{
    io::{self, BufRead, BufReader},
    process::{Child, Command, Stdio},
};

pub const SUPPORTED: bool = true;

pub(crate) fn helper_command() -> io::Result<Command> {
    let executable = std::env::current_exe()?.with_file_name("activity-helper");
    Ok(crate::spawn::command(executable))
}

pub fn accessibility_status() -> &'static str {
    let Ok(output) = helper_command().and_then(|mut command| {
        command
            .arg("--accessibility-status")
            .stderr(Stdio::null())
            .output()
    }) else {
        return "unavailable";
    };

    match (output.status.success(), output.stdout.as_slice()) {
        (true, b"granted\n") => "granted",
        (true, b"required\n") => "required",
        _ => "unavailable",
    }
}

pub fn request_accessibility() -> Result<(), &'static str> {
    let status = crate::spawn::command("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    if status.is_ok_and(|status| status.success()) {
        Ok(())
    } else {
        Err("accessibilityRequestFailed")
    }
}

/// The helper holds the sleep assertion for as long as it runs.
fn awake_argument(awake: ActivityAwake) -> &'static str {
    match awake {
        ActivityAwake::Charger => "charger",
        ActivityAwake::Always => "always",
    }
}

pub struct Worker(Child);

impl Worker {
    pub fn start(awake: ActivityAwake) -> Result<Self, &'static str> {
        let child = helper_command()
            .map_err(|_| "workerUnavailable")?
            .arg("--awake")
            .arg(awake_argument(awake))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "workerUnavailable")?;

        let mut worker = Self(child);
        let mut response = String::new();
        let Some(stdout) = worker.0.stdout.take() else {
            return Err("workerUnavailable");
        };
        if BufReader::new(stdout).read_line(&mut response).is_err() {
            return Err("workerUnavailable");
        }

        match response.trim() {
            "ready" => Ok(worker),
            "permissionRequired" => Err("permissionRequired"),
            "idleMonitorUnavailable" => Err("idleMonitorUnavailable"),
            _ => Err("workerUnavailable"),
        }
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.0.stdin.take();
        if self.is_running() {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

pub struct System;

impl super::Adapter for System {
    const SUPPORTED: bool = SUPPORTED;
    type Worker = Worker;
    type Watch = crate::run_for::ProcessExit;

    fn start_worker(awake: ActivityAwake) -> Result<Worker, &'static str> {
        Worker::start(awake)
    }

    fn is_running(worker: &mut Worker) -> bool {
        worker.is_running()
    }

    fn watch_process(pid: u32) -> Result<Self::Watch, &'static str> {
        crate::run_for::ProcessExit::watch(pid)
    }

    fn process_running(watch: &mut Self::Watch) -> Result<bool, &'static str> {
        watch.is_running()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_awake_choice_reaches_the_helper_as_its_own_word() {
        assert_eq!(awake_argument(ActivityAwake::Charger), "charger");
        assert_eq!(awake_argument(ActivityAwake::Always), "always");
    }
}
