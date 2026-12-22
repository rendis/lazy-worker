//! Runs one shell command as a job of its own and keeps what it prints.
//!
//! The command runs in the login shell of the person (`UserSession::shell_command`) with no input and the home folder as
//! its working folder. Output and errors share one stream, so they stay in the order they were written. Stop and the
//! time limit end the whole job (`Job::end`), politely and then by force after a short wait.

use crate::platform::{self, Io, Jobs, Run, UserSession};
use serde::Serialize;
use std::{
    io::Read,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

/// The most output that a run keeps. The tail stays, and the run says that it was cut.
pub const MAX_OUTPUT: usize = 256 * 1024;
/// How long a command that is told to end has before it is killed.
const KILL_AFTER: Duration = Duration::from_secs(3);
/// How long the end of the output is awaited after the command ended, when a process that it started still holds the pipe.
const DRAIN: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(20);

/// How a command is started. Tests replace it so they need no login shell.
#[derive(Clone)]
pub struct Runner {
    pub jobs: Arc<dyn Jobs>,
    pub session: Arc<dyn UserSession>,
    /// Reads the startup files of the person, so the command sees the PATH that their terminal has.
    pub login: bool,
    pub kill_after: Duration,
}

impl Runner {
    /// The shell and home of the user that runs this app.
    pub fn system() -> Self {
        Self { jobs: platform::jobs(), session: platform::user_session(), login: true, kill_after: KILL_AFTER }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Running,
    Finished,
    Stopped,
    TimedOut,
    Failed,
}

struct Inner {
    state: State,
    exit_code: Option<i32>,
    output: Vec<u8>,
    truncated: bool,
    started: Instant,
    ended: Option<Instant>,
}

struct Shared {
    inner: Mutex<Inner>,
    stop: std::sync::atomic::AtomicBool,
}

/// What a run looks like at one moment.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub state: State,
    pub exit_code: Option<i32>,
    pub seconds: u64,
    pub output: String,
    pub truncated: bool,
}

/// What is left when a run ends, for the record.
#[derive(Clone, Copy, Debug)]
pub struct Done {
    pub state: State,
    pub exit_code: Option<i32>,
}

impl Done {
    pub fn timed_out(self) -> bool {
        self.state == State::TimedOut
    }

    pub fn ok(self) -> bool {
        self.state == State::Finished && self.exit_code == Some(0)
    }
}

#[derive(Clone)]
pub struct Handle(Arc<Shared>);

impl Handle {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn state(&self) -> State {
        self.lock().state
    }

    pub fn view(&self) -> View {
        let inner = self.lock();
        let end = inner.ended.unwrap_or_else(Instant::now);
        View {
            state: inner.state,
            exit_code: inner.exit_code,
            seconds: end.duration_since(inner.started).as_secs(),
            output: String::from_utf8_lossy(&inner.output).into_owned(),
            truncated: inner.truncated,
        }
    }

    /// Asks a running command to end. It does nothing once the command ended.
    pub fn stop(&self) {
        self.0.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

fn append(inner: &mut Inner, chunk: &[u8]) {
    inner.output.extend_from_slice(chunk);
    if inner.output.len() > MAX_OUTPUT {
        let extra = inner.output.len() - MAX_OUTPUT;
        inner.output.drain(..extra);
        inner.truncated = true;
    }
}

/// Starts the command and returns at once. `done` is called from the thread that watches it, after the state is final.
pub fn spawn(
    runner: &Runner,
    command: &str,
    limit: Duration,
    done: impl FnOnce(Done) + Send + 'static,
) -> Handle {
    let shared = Arc::new(Shared {
        inner: Mutex::new(Inner {
            state: State::Running,
            exit_code: None,
            output: Vec::new(),
            truncated: false,
            started: Instant::now(),
            ended: None,
        }),
        stop: std::sync::atomic::AtomicBool::new(false),
    });
    let handle = Handle(shared);
    let (runner, command, watcher) = (runner.clone(), command.to_owned(), handle.clone());
    thread::spawn(move || {
        let result = watch(&runner, &command, limit, &watcher);
        let mut inner = watcher.lock();
        inner.state = result.state;
        inner.exit_code = result.exit_code;
        inner.ended = Some(Instant::now());
        drop(inner);
        done(result);
    });
    handle
}

fn failed() -> Done {
    Done {
        state: State::Failed,
        exit_code: None,
    }
}

fn watch(runner: &Runner, command: &str, limit: Duration, handle: &Handle) -> Done {
    let run = Run { io: Io::Captured, ..runner.session.shell_command(command, runner.login) };
    let Ok(mut job) = runner.jobs.start(&run) else {
        return failed();
    };
    let Some(mut reader) = job.output() else {
        job.end(runner.kill_after);
        return failed();
    };
    let sink = handle.clone();
    let output = thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        while let Ok(read) = reader.read(&mut chunk) {
            if read == 0 {
                break;
            }
            append(&mut sink.lock(), &chunk[..read]);
        }
    });

    let started = Instant::now();
    let (state, exit_code) = loop {
        match job.try_wait() {
            Ok(Some(code)) => break (State::Finished, code),
            Ok(None) => {}
            Err(_) => break (State::Failed, None),
        }
        if handle.0.stop.load(std::sync::atomic::Ordering::SeqCst) {
            break (State::Stopped, None);
        }
        if started.elapsed() >= limit {
            break (State::TimedOut, None);
        }
        thread::sleep(POLL);
    };
    // An action ends with all it started, also after its command ended by itself, so a device that may run actions
    // cannot leave a program running here. A program that must stay is opened with `open` or launchd.
    job.end(runner.kill_after);
    // A stopped command may have handled the request to end, and then it has a code of its own.
    let exit_code = exit_code.or_else(|| job.try_wait().ok().flatten().flatten());

    // A process that left the job can still hold the stream.
    let drain_until = Instant::now() + DRAIN;
    while !output.is_finished() && Instant::now() < drain_until {
        thread::sleep(POLL);
    }
    Done { state, exit_code }
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use std::path::PathBuf;

    /// `/bin/sh` without a login shell, in a folder that the test owns.
    pub fn runner(home: PathBuf) -> Runner {
        runner_of("/bin/sh", home)
    }

    pub fn runner_of(shell: &str, home: PathBuf) -> Runner {
        Runner {
            jobs: platform::jobs(),
            session: Arc::new(platform::TestSession { shell: PathBuf::from(shell), home }),
            login: false,
            kill_after: Duration::from_millis(300),
        }
    }

    pub fn wait_done(handle: &Handle) -> View {
        let until = Instant::now() + crate::test_support::WAIT_BOUND;
        while handle.state() == State::Running {
            assert!(Instant::now() < until, "the run did not end");
            thread::sleep(Duration::from_millis(10));
        }
        handle.view()
    }

    pub fn alive(pid: i32) -> bool {
        // SAFETY: signal 0 only checks that the process exists.
        unsafe { libc::kill(pid, 0) == 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::{testing::*, *};
    use crate::remote::testing::scratch;
    use std::{fs, sync::mpsc};

    /// What `/bin/sh` sets by itself.
    const SHELL_SETS: &[&str] = &["PWD", "SHLVL", "_", "OLDPWD", "__CF_USER_TEXT_ENCODING"];

    fn run(runner: &Runner, command: &str, seconds: u64) -> View {
        let handle = spawn(runner, command, Duration::from_secs(seconds), |_| {});
        wait_done(&handle)
    }

    #[test]
    fn output_and_errors_keep_their_order_and_the_exit_code_is_kept() {
        let home = scratch("run-order");
        let view = run(&runner(home.clone()), "echo one; echo two 1>&2; echo three; exit 3", 10);
        assert_eq!(view.state, State::Finished);
        assert_eq!(view.exit_code, Some(3));
        assert_eq!(view.output, "one\ntwo\nthree\n");
        assert!(!view.truncated);
        let ok = run(&runner(home.clone()), "true", 10);
        assert_eq!((ok.state, ok.exit_code), (State::Finished, Some(0)));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_command_runs_in_the_home_folder_with_no_input() {
        let home = scratch("run-home");
        let real = fs::canonicalize(&home).unwrap();
        let view = run(&runner(home.clone()), "pwd; echo \"$HOME\"; cat; echo end", 10);
        assert_eq!(view.output, format!("{0}\n{1}\nend\n", real.display(), home.display()));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_command_gets_only_the_plain_environment_of_a_user() {
        let home = scratch("run-env");
        // Cargo gives the tests variables of its own, such as `CARGO_PKG_NAME`. None may reach a command.
        let view = run(&runner(home.clone()), "env", 10);
        let names: Vec<&str> = view.output.lines().filter_map(|line| line.split('=').next()).collect();
        assert!(names.contains(&"HOME"), "{names:?}");
        for name in &names {
            assert!(platform::user_session().base_environment().contains(name) || name.starts_with("LC_") || SHELL_SETS.contains(name), "{name}");
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_command_that_cannot_start_fails() {
        let home = scratch("run-fail");
        let bad = runner_of("/nonexistent/shell", home.clone());
        let view = run(&bad, "echo hi", 10);
        assert_eq!((view.state, view.exit_code), (State::Failed, None));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn output_past_the_cap_keeps_the_tail_and_says_it_was_cut() {
        let home = scratch("run-cap");
        let view = run(&runner(home.clone()), "seq 1 200000", 20);
        assert_eq!(view.state, State::Finished);
        assert!(view.truncated);
        assert!(view.output.len() <= MAX_OUTPUT);
        assert!(view.output.ends_with("199999\n200000\n"));
        let short = run(&runner(home.clone()), "seq 1 10", 10);
        assert!(!short.truncated);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_time_limit_ends_the_whole_group() {
        let home = scratch("run-timeout");
        let started = Instant::now();
        // The child process is in the group of the shell. Its id is printed so the test can look for it.
        let view = run(&runner(home.clone()), "sleep 30 & echo $!; wait", 1);
        assert_eq!(view.state, State::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(10));
        let child: i32 = view.output.trim().parse().unwrap();
        let until = Instant::now() + crate::test_support::WAIT_BOUND;
        while alive(child) && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(child), "the child of the shell is still running");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn what_a_command_leaves_in_its_group_ends_with_it() {
        let home = scratch("run-leftover");
        // `nohup` keeps the group, so the job is still the action's own.
        let view = run(&runner(home.clone()), "nohup sleep 30 >/dev/null 2>&1 & echo $!", 10);
        assert_eq!((view.state, view.exit_code), (State::Finished, Some(0)));
        let child: i32 = view.output.trim().parse().unwrap();
        let until = Instant::now() + crate::test_support::WAIT_BOUND;
        while alive(child) && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        let left = alive(child);
        if left {
            // SAFETY: the test started this process.
            unsafe { libc::kill(child, libc::SIGKILL) };
        }
        assert!(!left, "a process that the action started is still running");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_command_that_ignores_the_request_to_end_is_killed_after_a_wait() {
        let home = scratch("run-kill");
        let started = Instant::now();
        let view = run(&runner(home.clone()), "trap '' TERM; sleep 30 & echo $!; wait; echo never", 1);
        assert_eq!(view.state, State::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!view.output.contains("never"));
        let child: i32 = view.output.lines().next().unwrap().parse().unwrap();
        let until = Instant::now() + crate::test_support::WAIT_BOUND;
        while alive(child) && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(child));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn stop_ends_a_running_command_and_does_nothing_after() {
        let home = scratch("run-stop");
        let (sender, receiver) = mpsc::channel();
        let handle = spawn(&runner(home.clone()), "echo started; sleep 30", Duration::from_secs(60), move |done| {
            sender.send(done).unwrap();
        });
        let until = Instant::now() + crate::test_support::WAIT_BOUND;
        while !handle.view().output.contains("started") {
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(handle.state(), State::Running, "output shows before the end");
        handle.stop();
        let view = wait_done(&handle);
        assert_eq!(view.state, State::Stopped);
        assert_eq!(receiver.recv_timeout(crate::test_support::WAIT_BOUND).unwrap().state, State::Stopped);
        handle.stop();
        assert_eq!(handle.state(), State::Stopped);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_background_process_that_holds_the_pipe_does_not_hold_the_run() {
        let home = scratch("run-background");
        let started = Instant::now();
        let view = run(&runner(home.clone()), "sleep 5 & echo done", 20);
        assert_eq!((view.state, view.exit_code), (State::Finished, Some(0)));
        assert!(started.elapsed() < Duration::from_secs(3));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_system_runner_has_an_absolute_shell_and_home() {
        let runner = Runner::system();
        assert!(runner.session.login_shell().is_absolute() && runner.session.home().is_some_and(|home| home.is_absolute()));
        assert!(runner.login);
    }
}
