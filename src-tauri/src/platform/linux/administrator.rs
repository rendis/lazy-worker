//! Changes that need an administrator. The desktop asks for the password (`pkexec`, polkit) and then starts this same
//! program as root for one fixed task: the package installs it where only root writes, with a policy that names each task
//! (`linux/com.rendis.lazyworker.policy`). Only the update takes data from outside, and it trusts none of it before it has
//! checked its signature (`super::install`).

use crate::platform::{own_program, Code};
use std::{
    ffi::OsString,
    io::Write,
    process::{Command, Stdio},
};

const MODE: &str = "--administer";
/// What `pkexec` gives when the person closes the question or may not answer it.
const NOT_ALLOWED: i32 = 126;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    RemoteAccessOn,
    RemoteAccessOff,
    Update,
    /// An update to an older version.
    UpdateBack,
}

const TASKS: [Task; 4] = [Task::RemoteAccessOn, Task::RemoteAccessOff, Task::Update, Task::UpdateBack];

impl Task {
    /// Its name in the policy, which matches the first argument alone.
    fn argument(self) -> &'static str {
        match self {
            Self::RemoteAccessOn => "--administer=remote-access-on",
            Self::RemoteAccessOff => "--administer=remote-access-off",
            Self::Update => "--administer=update",
            Self::UpdateBack => "--administer=update-back",
        }
    }

    /// Does it, as root, and gives its exit code.
    fn administer(self) -> i32 {
        match self {
            Self::RemoteAccessOn => script(&super::ssh_server::enable_script()),
            Self::RemoteAccessOff => script(&super::ssh_server::disable_script()),
            Self::Update => super::install::administer(false),
            Self::UpdateBack => super::install::administer(true),
        }
    }
}

fn script(text: &str) -> i32 {
    let status = Command::new("/bin/sh")
        .args(["-c", text])
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .status();
    status.ok().and_then(|status| status.code()).unwrap_or(1)
}

fn asked(arguments: &[OsString]) -> Option<Option<Task>> {
    let first = arguments.get(1)?.to_str().filter(|first| first.starts_with(MODE))?;
    Some(TASKS.into_iter().find(|task| task.argument() == first && arguments.len() == 2))
}

/// Runs the task of this process and gives its exit code, or nothing when it is no task.
pub fn run_if_requested() -> Option<i32> {
    let task = asked(&std::env::args_os().collect::<Vec<_>>())?;
    // SAFETY: the call takes nothing and always succeeds.
    let administrator = unsafe { libc::geteuid() } == 0;
    // Whatever is not a known task ends here: the app itself never opens as an administrator.
    Some(task.filter(|_| administrator).map_or(1, Task::administer))
}

/// Asks the person and runs the task. `failed` names the exit code of its script.
pub fn run(task: Task, failed: fn(i32) -> Code) -> Result<(), Code> {
    run_with(task, &[], failed)
}

/// The same, with `input` as the standard input of the task.
pub fn run_with(task: Task, input: &[&[u8]], failed: fn(i32) -> Code) -> Result<(), Code> {
    let own = own_program().map_err(|_| failed(1))?;
    let mut child = crate::spawn::command("/usr/bin/pkexec")
        .arg(own)
        .arg(task.argument())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|_| failed(1))?;
    if let Some(mut pipe) = child.stdin.take() {
        // A task that ends without reading it all says why with its exit code.
        let _ = input.iter().try_for_each(|part| pipe.write_all(part));
    }
    match child.wait().ok().and_then(|status| status.code()).unwrap_or(1) {
        0 => Ok(()),
        NOT_ALLOWED => Err("adminCanceled"),
        code => Err(failed(code)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_task_alone_is_one() {
        let asked = |arguments: &[&str]| asked(&arguments.iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(asked(&["lazy-worker"]), None);
        assert_eq!(asked(&["lazy-worker", "--at-login"]), None);
        for task in TASKS {
            assert_eq!(asked(&["lazy-worker", task.argument()]), Some(Some(task)));
            assert_eq!(asked(&["lazy-worker", task.argument(), "more"]), Some(None));
        }
        assert_eq!(asked(&["lazy-worker", "--administer=other"]), Some(None));
    }

    #[test]
    fn the_policy_of_the_package_names_every_task_of_the_installed_program() {
        let policy = include_str!("../../../linux/com.rendis.lazyworker.policy");
        for task in TASKS {
            assert!(policy.contains(&format!("exec.argv1\">{}</annotate>", task.argument())), "{task:?}");
        }
        for text in [crate::platform::linux::ssh_server::enable_script(), crate::platform::linux::ssh_server::disable_script()] {
            assert!(crate::spawn::command("/bin/sh").args(["-n", "-c", &text]).status().unwrap().success());
        }
        assert_eq!(policy.matches("exec.path\">/usr/bin/lazy-worker<").count(), TASKS.len());
        // Only a newer version of ours goes in without a password.
        assert_eq!(policy.matches("<allow_active>auth_admin</allow_active>").count(), TASKS.len() - 1);
        let update = policy.split("<action ").find(|action| action.contains(">--administer=update<")).unwrap();
        assert!(update.contains("<allow_active>yes</allow_active>") && policy.matches("<allow_active>yes<").count() == 1);
    }
}
