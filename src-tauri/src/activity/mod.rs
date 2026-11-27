use crate::preferences::{self, ActivityAwake, Preferences};
use crate::run_for::{End, RunMode};
use chrono::Local;
use serde::Serialize;
use std::{
    marker::PhantomData,
    path::PathBuf,
    time::{Duration, Instant},
};

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;

#[cfg(not(target_os = "macos"))]
#[path = "unsupported.rs"]
mod platform;

#[cfg(target_os = "macos")]
pub(crate) use platform::helper_command;
pub use platform::{accessibility_status, request_accessibility};

/// What a running Activity needs from the system. The worker moves the pointer and keeps
/// the Mac from sleeping as `awake` says, and dropping it ends both. A watch says when a
/// process ends, for a session that runs while that process lives.
pub trait Adapter {
    const SUPPORTED: bool;
    type Worker;
    type Watch;
    fn start_worker(awake: ActivityAwake) -> Result<Self::Worker, &'static str>;
    fn is_running(worker: &mut Self::Worker) -> bool;
    fn watch_process(pid: u32) -> Result<Self::Watch, &'static str>;
    fn process_running(watch: &mut Self::Watch) -> Result<bool, &'static str>;
}

enum Mode<W> {
    /// Started by the power button, Quick start, or a resume. It ends as its Run for says.
    Manual(End<W>),
    /// Started by the schedule. It ends when the schedule does.
    Scheduled,
}

struct Session<A: Adapter> {
    worker: A::Worker,
    awake: ActivityAwake,
    mode: Mode<A::Watch>,
    started_at: Instant,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub supported: bool,
    pub mode: &'static str,
    pub seconds_left: Option<u64>,
    pub elapsed_seconds: Option<u64>,
    pub error: Option<&'static str>,
}

pub struct Activity<A: Adapter = platform::System> {
    preferences: Preferences,
    path: PathBuf,
    session: Option<Session<A>>,
    skip_schedule: bool,
    error: Option<&'static str>,
    adapter: PhantomData<A>,
}

impl<A: Adapter> Activity<A> {
    pub fn new(preferences: Preferences, path: PathBuf) -> Self {
        Self {
            preferences,
            path,
            session: None,
            skip_schedule: false,
            error: None,
            adapter: PhantomData,
        }
    }

    pub fn preferences(&self) -> Preferences {
        self.preferences.clone()
    }

    pub fn save_preferences(&mut self, mut preferences: Preferences) -> Result<(), &'static str> {
        preferences.sync_schedule();
        preferences::save(&self.path, &preferences)?;
        if self.preferences.schedule != preferences.schedule {
            self.skip_schedule = false;
            self.error = None;
        }
        let run_changed = self.preferences.activity_run.changes_end(&preferences.activity_run)
            || (preferences.activity_run.mode == RunMode::Schedule && self.preferences.schedule != preferences.schedule);
        self.preferences = preferences;
        self.apply_awake();
        if run_changed {
            self.apply_run();
        }
        self.tick();
        Ok(())
    }

    pub fn status(&self) -> Status {
        let (mode, seconds_left) = match self.session.as_ref().map(|session| &session.mode) {
            Some(Mode::Manual(end)) => ("manual", end.seconds_left()),
            Some(Mode::Scheduled) => ("scheduled", None),
            None => ("off", None),
        };
        Status {
            supported: A::SUPPORTED,
            mode,
            seconds_left,
            elapsed_seconds: self
                .session
                .as_ref()
                .map(|session| session.started_at.elapsed().as_secs()),
            error: self.error,
        }
    }

    pub fn set_active(&mut self, active: bool) -> Status {
        self.error = None;
        if active && self.session.is_none() {
            match self.manual_end() {
                Ok(end) => self.start(Mode::Manual(end)),
                Err(error) => self.error = Some(error),
            }
        } else if !active {
            self.session = None;
            self.skip_schedule = self.in_schedule();
        }
        self.status()
    }

    pub fn tick(&mut self) {
        let in_schedule = self.in_schedule();
        if !in_schedule {
            self.skip_schedule = false;
        }

        if let Some(session) = self.session.as_mut() {
            if !A::is_running(&mut session.worker) {
                self.error = Some("workerExited");
                self.session = None;
                self.skip_schedule = in_schedule;
            } else {
                let finished = match &mut session.mode {
                    Mode::Manual(end) => end.reached(A::process_running),
                    Mode::Scheduled => !in_schedule,
                };
                if finished {
                    self.session = None;
                }
            }
        }

        if A::SUPPORTED && in_schedule && !self.skip_schedule && self.session.is_none() {
            self.start(Mode::Scheduled);
            self.skip_schedule = self.session.is_none();
        }
    }

    fn in_schedule(&self) -> bool {
        self.preferences.schedule.contains(Local::now().time())
    }

    /// What ends a session that starts now, from the Run for choice. In Schedule mode it is the next end time.
    fn manual_end(&self) -> Result<End<A::Watch>, &'static str> {
        let run = self.preferences.activity_run;
        Ok(match run.mode {
            RunMode::UntilStopped => End::Stopped,
            RunMode::Timer => End::At(Instant::now() + Duration::from_secs(run.seconds.into())),
            RunMode::Process => End::Exit(A::watch_process(run.pid.ok_or("runForInvalidPid")?)?),
            RunMode::Schedule => End::At(
                Instant::now()
                    + self
                        .preferences
                        .schedule
                        .until_end(Local::now().time())
                        .ok_or("invalidSchedule")?,
            ),
        })
    }

    /// Gives a running manual session the end of the new Run for choice. When the new end cannot start, such as
    /// a process that is gone, the session keeps its old end and says so.
    fn apply_run(&mut self) {
        if !matches!(self.session.as_ref().map(|session| &session.mode), Some(Mode::Manual(_))) {
            return;
        }
        match self.manual_end() {
            Ok(end) => {
                if let Some(session) = self.session.as_mut() {
                    session.mode = Mode::Manual(end);
                    session.started_at = Instant::now();
                }
                self.error = None;
            }
            Err(_) => self.error = Some("runForSwitchFailed"),
        }
    }

    /// Starts a worker with the new choice before the old one goes, so the Mac is never left
    /// without a hold. If it cannot start, the old one keeps running.
    fn apply_awake(&mut self) {
        let awake = self.preferences.activity_awake;
        let Some(session) = self
            .session
            .as_mut()
            .filter(|session| session.awake != awake)
        else {
            return;
        };
        match A::start_worker(awake) {
            Ok(worker) => {
                session.worker = worker;
                session.awake = awake;
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn start(&mut self, mode: Mode<A::Watch>) {
        let awake = self.preferences.activity_awake;
        match A::start_worker(awake) {
            Ok(worker) => {
                self.session = Some(Session {
                    worker,
                    awake,
                    mode,
                    started_at: Instant::now(),
                });
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_for::RunFor;
    use std::cell::{Cell, RefCell};

    thread_local! {
        /// The sleep assertion each live fake worker holds, in start order.
        static HELD: RefCell<Vec<ActivityAwake>> = const { RefCell::new(Vec::new()) };
        static WORKER_ALIVE: Cell<bool> = const { Cell::new(true) };
        /// The processes a fake watch sees alive.
        static PROCESSES: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    fn held() -> Vec<ActivityAwake> {
        HELD.with(|held| held.borrow().clone())
    }

    struct FakeWorker(ActivityAwake);

    impl Drop for FakeWorker {
        fn drop(&mut self) {
            HELD.with(|held| {
                let mut held = held.borrow_mut();
                let index = held.iter().position(|awake| *awake == self.0).unwrap();
                held.remove(index);
            });
        }
    }

    struct Fake;

    impl Adapter for Fake {
        const SUPPORTED: bool = true;
        type Worker = FakeWorker;
        type Watch = u32;

        fn start_worker(awake: ActivityAwake) -> Result<FakeWorker, &'static str> {
            WORKER_ALIVE.with(|alive| alive.set(true));
            HELD.with(|held| held.borrow_mut().push(awake));
            Ok(FakeWorker(awake))
        }

        fn is_running(_: &mut FakeWorker) -> bool {
            WORKER_ALIVE.with(Cell::get)
        }

        fn watch_process(pid: u32) -> Result<u32, &'static str> {
            PROCESSES
                .with(|alive| alive.borrow().contains(&pid))
                .then_some(pid)
                .ok_or("runForProcessUnavailable")
        }

        fn process_running(pid: &mut u32) -> Result<bool, &'static str> {
            Ok(PROCESSES.with(|alive| alive.borrow().contains(pid)))
        }
    }

    fn activity(name: &str) -> Activity<Fake> {
        let path =
            crate::remote::testing::scratch(&format!("activity-{name}")).join("preferences.json");
        Activity::new(Preferences::default(), path)
    }

    #[test]
    fn each_awake_choice_holds_its_own_assertion() {
        let mut activity = activity("choice");
        activity.set_active(true);
        assert_eq!(held(), [ActivityAwake::Charger]);
        activity.set_active(false);

        let mut preferences = activity.preferences();
        preferences.activity_awake = ActivityAwake::Always;
        activity.save_preferences(preferences).unwrap();
        assert_eq!(held(), []);
        activity.set_active(true);
        assert_eq!(held(), [ActivityAwake::Always]);
    }

    #[test]
    fn a_change_while_active_swaps_the_assertion_at_once() {
        let mut activity = activity("swap");
        activity.set_active(true);
        let mut preferences = activity.preferences();
        preferences.activity_awake = ActivityAwake::Always;
        activity.save_preferences(preferences.clone()).unwrap();
        assert_eq!(activity.status().mode, "manual");
        assert_eq!(held(), [ActivityAwake::Always]);
        // Saving another setting keeps the running hold.
        preferences.hide_while_sharing = false;
        activity.save_preferences(preferences).unwrap();
        assert_eq!(held(), [ActivityAwake::Always]);
    }

    #[test]
    fn the_assertion_is_held_while_active_and_released_on_stop() {
        let mut activity = activity("stop");
        assert_eq!(held(), []);
        activity.set_active(true);
        activity.set_active(true);
        assert_eq!(held(), [ActivityAwake::Charger]);
        activity.set_active(false);
        assert_eq!(held(), []);
    }

    #[test]
    fn the_assertion_is_released_when_the_timer_ends() {
        let mut activity = activity("timer");
        activity.start(Mode::Manual(End::At(Instant::now())));
        assert_eq!(held().len(), 1);
        activity.tick();
        assert_eq!(activity.status().mode, "off");
        assert_eq!(held(), []);
    }

    #[test]
    fn the_assertion_is_released_when_the_schedule_ends() {
        let mut activity = activity("schedule");
        let now = Local::now().time();
        let mut preferences = Preferences::default();
        preferences.activity_run.mode = RunMode::Schedule;
        preferences.schedule = preferences::Schedule {
            enabled: true,
            start: (now - chrono::Duration::hours(1))
                .format("%H:%M")
                .to_string(),
            end: (now + chrono::Duration::hours(1))
                .format("%H:%M")
                .to_string(),
        };
        activity.save_preferences(preferences.clone()).unwrap();
        assert_eq!(activity.status().mode, "scheduled");
        assert_eq!(held().len(), 1);
        preferences.activity_run.mode = RunMode::Timer;
        activity.save_preferences(preferences).unwrap();
        assert_eq!(activity.status().mode, "off");
        assert_eq!(held(), []);
    }

    #[test]
    fn the_assertion_is_released_when_the_worker_exits() {
        let mut activity = activity("exit");
        activity.set_active(true);
        WORKER_ALIVE.with(|alive| alive.set(false));
        activity.tick();
        assert_eq!(activity.status().error, Some("workerExited"));
        assert_eq!(held(), []);
    }

    fn run(activity: &mut Activity<Fake>, run: RunFor) -> Result<(), &'static str> {
        let mut preferences = activity.preferences();
        preferences.activity_run = run;
        activity.save_preferences(preferences)
    }

    const UNTIL_STOPPED: RunFor = RunFor { mode: RunMode::UntilStopped, seconds: 900, pid: None };

    #[test]
    fn a_timer_of_any_length_counts_down_and_ends() {
        let mut activity = activity("any-timer");
        run(&mut activity, RunFor { mode: RunMode::Timer, seconds: 7, pid: None }).unwrap();
        let status = activity.set_active(true);
        assert_eq!((status.mode, status.seconds_left), ("manual", Some(7)));
        // A week is a timer like any other.
        run(&mut activity, RunFor { mode: RunMode::Timer, seconds: 7 * 86_400, pid: None }).unwrap();
        assert_eq!(activity.status().seconds_left, Some(7 * 86_400));
        if let Some(Session { mode: Mode::Manual(end), .. }) = activity.session.as_mut() {
            *end = End::At(Instant::now());
        }
        activity.tick();
        assert_eq!(activity.status().mode, "off");
        assert_eq!(held(), []);
    }

    #[test]
    fn until_stopped_runs_until_the_person_stops_it() {
        let mut activity = activity("until-stopped");
        run(&mut activity, UNTIL_STOPPED).unwrap();
        let status = activity.set_active(true);
        assert_eq!((status.mode, status.seconds_left), ("manual", None));
        activity.tick();
        assert_eq!(activity.status().mode, "manual");
        activity.set_active(false);
        assert_eq!(held(), []);
    }

    #[test]
    fn a_process_session_ends_when_the_process_exits() {
        PROCESSES.with(|alive| alive.borrow_mut().push(41));
        let mut activity = activity("process-end");
        run(&mut activity, RunFor { mode: RunMode::Process, seconds: 900, pid: Some(41) }).unwrap();
        assert_eq!(activity.set_active(true).mode, "manual");
        activity.tick();
        assert_eq!(activity.status().mode, "manual");
        PROCESSES.with(|alive| alive.borrow_mut().retain(|pid| *pid != 41));
        activity.tick();
        assert_eq!(activity.status().mode, "off");
        assert_eq!(held(), []);
    }

    #[test]
    fn a_process_that_is_gone_does_not_start() {
        let mut activity = activity("process-gone");
        run(&mut activity, RunFor { mode: RunMode::Process, seconds: 900, pid: Some(77) }).unwrap();
        let status = activity.set_active(true);
        assert_eq!((status.mode, status.error), ("off", Some("runForProcessUnavailable")));
        assert_eq!(held(), []);
    }

    #[test]
    fn a_failed_switch_to_a_process_keeps_the_session_and_its_end() {
        let mut activity = activity("process-switch");
        run(&mut activity, RunFor { mode: RunMode::Timer, seconds: 600, pid: None }).unwrap();
        activity.set_active(true);
        run(&mut activity, RunFor { mode: RunMode::Process, seconds: 600, pid: Some(99) }).unwrap();
        let status = activity.status();
        assert_eq!(status.mode, "manual");
        assert_eq!(status.error, Some("runForSwitchFailed"));
        assert!(status.seconds_left.is_some_and(|left| left <= 600 && left > 590));
        assert_eq!(held().len(), 1);
        // A process that lives takes over.
        PROCESSES.with(|alive| alive.borrow_mut().push(98));
        run(&mut activity, RunFor { mode: RunMode::Process, seconds: 600, pid: Some(98) }).unwrap();
        assert_eq!(activity.status().seconds_left, None);
        assert_eq!(activity.status().error, None);
    }

    #[test]
    fn the_schedule_mode_starts_and_ends_on_its_times_and_a_manual_start_ends_with_it() {
        let mut activity = activity("schedule-mode");
        let now = Local::now().time();
        let mut preferences = activity.preferences();
        preferences.activity_run.mode = RunMode::Schedule;
        preferences.schedule.start = (now - chrono::Duration::hours(1)).format("%H:%M").to_string();
        preferences.schedule.end = (now + chrono::Duration::hours(2)).format("%H:%M").to_string();
        activity.save_preferences(preferences.clone()).unwrap();
        assert!(activity.preferences().schedule.enabled);
        assert_eq!(activity.status().mode, "scheduled");
        // Stopped inside the schedule, it stays off until the next one. The power button starts it until the end time.
        activity.set_active(false);
        activity.tick();
        assert_eq!(activity.status().mode, "off");
        let left = activity.set_active(true).seconds_left.unwrap();
        assert!((3600..=7200).contains(&left), "{left}");
        // Another mode turns the schedule off.
        preferences.activity_run.mode = RunMode::UntilStopped;
        activity.save_preferences(preferences).unwrap();
        assert!(!activity.preferences().schedule.enabled);
        assert_eq!(activity.status().seconds_left, None);
    }

    #[test]
    fn the_assertion_is_released_when_the_app_quits() {
        let mut activity = activity("quit");
        activity.set_active(true);
        drop(activity);
        assert_eq!(held(), []);
    }
}
