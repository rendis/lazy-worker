use super::{CaffeinateSettings, RunningProcess};
use crate::platform::{ExitWatch, ProcessId, Processes};
use crate::run_for::RunMode;
use std::{
    path::Path,
    process::{self, Child, Stdio},
};

pub const SUPPORTED: bool = true;

pub fn list_processes() -> Result<Vec<RunningProcess>, &'static str> {
    // Darwin ps defaults to the current user. comm contains the executable name without arguments.
    let child = crate::spawn::command("/bin/ps")
        .args(["-x", "-ww", "-o", "pid=,comm="])
        .env("LC_ALL", "en_US.UTF-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "caffeinateProcessListFailed")?;
    let transient_pid = child.id();
    let output = child
        .wait_with_output()
        .map_err(|_| "caffeinateProcessListFailed")?;
    if !output.status.success() {
        return Err("caffeinateProcessListFailed");
    }
    Ok(parse_processes(
        &String::from_utf8_lossy(&output.stdout),
        transient_pid,
    ))
}

fn parse_processes(output: &str, transient_pid: u32) -> Vec<RunningProcess> {
    let mut processes: Vec<_> = output
        .lines()
        .filter_map(|line| {
            let (pid, executable) = line.trim_start().split_once(char::is_whitespace)?;
            let pid = pid.parse().ok()?;
            if pid == 0 || pid == transient_pid {
                return None;
            }
            let name = Path::new(executable.trim())
                .file_name()?
                .to_str()?
                .to_owned();
            Some(RunningProcess { pid, name, bundle_id: None })
        })
        .collect();
    processes.sort_unstable_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then(a.pid.cmp(&b.pid))
    });
    processes
}

pub struct Worker {
    assertion: Assertion,
    target: Target,
    /// Keeps the screen on while the charger is connected.
    screen: Option<Assertion>,
}

enum Target {
    None,
    Process(Box<dyn ExitWatch>),
}

impl Worker {
    pub fn start(settings: &CaffeinateSettings, processes: &dyn Processes) -> Result<Self, &'static str> {
        let target = Target::watch_process(settings, processes)?;
        let assertion = Assertion::start(settings)?;
        Ok(Self { assertion, target, screen: None })
    }

    pub fn reconfigure(
        &mut self,
        settings: &CaffeinateSettings,
        target_changed: bool,
        processes: &dyn Processes,
    ) -> Result<(), &'static str> {
        let target = target_changed
            .then(|| Target::watch_process(settings, processes))
            .transpose()?;
        // Prepare the new assertion before replacing the one that protects the current target.
        let mut assertion = Assertion::start(settings)?;
        if !assertion.is_running()? {
            return Err("caffeinateExited");
        }
        self.assertion = assertion;
        if let Some(target) = target {
            self.target = target;
        }
        Ok(())
    }

    /// Starts or ends the hold of the screen. One that could not start, or that ended, is tried again on the next call.
    pub fn hold_screen(&mut self, on: bool) {
        if !on {
            self.screen = None;
        } else if self.screen.as_mut().is_none_or(|screen| screen.is_running() != Ok(true)) {
            self.screen = Assertion::hold(["-d"], None).ok();
        }
    }

    pub fn is_running(&mut self) -> Result<bool, &'static str> {
        if !self.assertion.is_running()? {
            return Ok(false);
        }

        match &mut self.target {
            Target::None => Ok(true),
            Target::Process(process) => process.running(),
        }
    }
}

impl Target {
    fn watch_process(settings: &CaffeinateSettings, processes: &dyn Processes) -> Result<Self, &'static str> {
        if settings.run.mode == RunMode::Process {
            let pid = settings.run.pid.ok_or("runForInvalidPid")?;
            return Ok(Self::Process(processes.watch_exit(ProcessId(pid))?));
        }
        Ok(Self::None)
    }
}

struct Assertion {
    child: Child,
    timed: bool,
}

impl Assertion {
    fn start(settings: &CaffeinateSettings) -> Result<Self, &'static str> {
        let seconds = (settings.run.mode == RunMode::Timer).then_some(settings.run.seconds);
        Self::hold(settings.flags.session(), seconds)
    }

    fn hold(flags: impl IntoIterator<Item = &'static str>, seconds: Option<u32>) -> Result<Self, &'static str> {
        let mut command = crate::spawn::command("/usr/bin/caffeinate");
        // Watch the app itself so a forced exit also releases the assertion.
        command
            .args(flags)
            .arg("-w")
            .arg(process::id().to_string());
        if let Some(seconds) = seconds {
            command.arg("-t").arg(seconds.to_string());
        }
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "caffeinateStartFailed")?;
        Ok(Self { child, timed: seconds.is_some() })
    }

    fn is_running(&mut self) -> Result<bool, &'static str> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caffeinate::{Caffeinate, CHARGER_CHECK_TICKS};

    #[test]
    fn the_screen_is_held_while_the_charger_is_connected() {
        let mut caffeinate = Caffeinate::new(std::sync::Arc::new(crate::platform::fake::Processes::default()));
        let mut settings = CaffeinateSettings::default();
        settings.flags.d = true;
        assert_eq!(caffeinate.set_active(true, &settings).mode, "manual");
        let held = |caffeinate: &Caffeinate| caffeinate.session.as_ref().unwrap().worker.screen.is_some();
        let check = |caffeinate: &mut Caffeinate, on_charger: Option<bool>| {
            (0..CHARGER_CHECK_TICKS).for_each(|_| caffeinate.follow_charger(|| on_charger));
        };
        assert!(!held(&caffeinate));
        check(&mut caffeinate, Some(true));
        assert!(held(&caffeinate));
        check(&mut caffeinate, None);
        assert!(held(&caffeinate));
        check(&mut caffeinate, Some(false));
        assert!(!held(&caffeinate));
        check(&mut caffeinate, None);
        assert!(!held(&caffeinate));
        check(&mut caffeinate, Some(true));
        assert!(held(&caffeinate));

        // Without the screen, the session goes on and the charger is not read again.
        settings.flags.d = false;
        caffeinate.apply_settings(settings);
        assert!(!held(&caffeinate));
        caffeinate.follow_charger(|| panic!("the charger is read for nothing"));
        assert_eq!(caffeinate.status().mode, "manual");
    }

    #[test]
    fn reconfiguring_a_process_keeps_the_target_and_handles_failed_replacement() {
        let mut child = crate::spawn::command("/bin/cat")
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut settings = CaffeinateSettings::default();
        settings.run.mode = RunMode::Process;
        settings.run.pid = Some(child.id());
        let system = crate::platform::system();
        let processes = &*system.processes;
        let mut worker = Worker::start(&settings, processes).unwrap();
        let old_assertion = worker.assertion.child.id();
        worker.reconfigure(&settings, false, processes).unwrap();
        assert_ne!(worker.assertion.child.id(), old_assertion);

        let mut missing_process = settings.clone();
        missing_process.run.pid = Some(i32::MAX as u32);
        let new_assertion = worker.assertion.child.id();
        assert_eq!(
            worker.reconfigure(&missing_process, true, processes),
            Err("runForProcessUnavailable")
        );
        assert_eq!(worker.assertion.child.id(), new_assertion);
        assert_eq!(worker.is_running(), Ok(true));

        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        assert_eq!(worker.is_running(), Ok(false));
    }

    #[test]
    fn process_list_uses_only_executable_names_and_skips_its_own_probe() {
        let processes = parse_processes(
            " 30 /Applications/My App.app/Contents/MacOS/My App\n 8 /sbin/Alpha\n 12 /bin/ps\n 0 kernel\nunknown\n",
            12,
        );
        assert_eq!(
            processes,
            vec![
                RunningProcess {
                    pid: 8,
                    name: "Alpha".into(),
                    bundle_id: None
                },
                RunningProcess {
                    pid: 30,
                    name: "My App".into(),
                    bundle_id: None
                }
            ]
        );
    }
}
