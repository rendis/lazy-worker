use crate::platform::{ExitWatch, InputPermission, KeepAwake, Presence, PresenceSession, ProcessId, Processes};
use crate::preferences::{self, ActivityAwake, Preferences};
use crate::run_for::{End, RunMode};
use chrono::Local;
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// What a session keeps awake, as Awake's own choices do.
fn keep_awake(awake: ActivityAwake) -> KeepAwake {
    match awake {
        ActivityAwake::Charger => KeepAwake { system_on_charger: true, ..KeepAwake::default() },
        ActivityAwake::Always => KeepAwake { system_idle: true, ..KeepAwake::default() },
    }
}

/// Whether the system lets this app send input, as the webview reads it.
pub fn accessibility_status(presence: &dyn Presence) -> &'static str {
    match presence.permission() {
        InputPermission::Granted => "granted",
        InputPermission::Required => "required",
        InputPermission::Unavailable => "unavailable",
        InputPermission::Unsupported => "unsupported",
    }
}

/// Says when the process of a Process session ends.
type Watch = Box<dyn ExitWatch>;

enum Mode {
    /// Started by the power button, Quick start, or a resume. It ends as its Run for says.
    Manual(End<Watch>),
    /// Started by the schedule. It ends when the schedule does.
    Scheduled,
}

struct Session {
    worker: Box<dyn PresenceSession>,
    awake: ActivityAwake,
    mode: Mode,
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

pub struct Activity {
    preferences: Preferences,
    path: PathBuf,
    session: Option<Session>,
    skip_schedule: bool,
    error: Option<&'static str>,
    processes: Arc<dyn Processes>,
    presence: Arc<dyn Presence>,
}

impl Activity {
    pub fn new(preferences: Preferences, path: PathBuf, processes: Arc<dyn Processes>, presence: Arc<dyn Presence>) -> Self {
        Self {
            preferences,
            path,
            session: None,
            skip_schedule: false,
            error: None,
            processes,
            presence,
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
            supported: self.presence.supported(),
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
            if !session.worker.running() {
                self.error = Some("workerExited");
                self.session = None;
                self.skip_schedule = in_schedule;
            } else {
                let finished = match &mut session.mode {
                    Mode::Manual(end) => end.reached(|watch| watch.running()),
                    Mode::Scheduled => !in_schedule,
                };
                if finished {
                    self.session = None;
                }
            }
        }

        if self.presence.supported() && in_schedule && !self.skip_schedule && self.session.is_none() {
            self.start(Mode::Scheduled);
            self.skip_schedule = self.session.is_none();
        }
    }

    fn in_schedule(&self) -> bool {
        self.preferences.schedule.contains(Local::now().time())
    }

    /// What ends a session that starts now, from the Run for choice. In Schedule mode it is the next end time.
    fn manual_end(&self) -> Result<End<Watch>, &'static str> {
        let run = self.preferences.activity_run;
        Ok(match run.mode {
            RunMode::UntilStopped => End::Stopped,
            RunMode::Timer => End::At(Instant::now() + Duration::from_secs(run.seconds.into())),
            RunMode::Process => End::Exit(self.processes.watch_exit(ProcessId(run.pid.ok_or("runForInvalidPid")?))?),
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

    /// Starts a worker with the new choice before the old one goes, so the device is never left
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
        match self.presence.start(&keep_awake(awake)) {
            Ok(worker) => {
                session.worker = worker;
                session.awake = awake;
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn start(&mut self, mode: Mode) {
        let awake = self.preferences.activity_awake;
        match self.presence.start(&keep_awake(awake)) {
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
    use crate::platform::fake;
    use crate::run_for::RunFor;
    use std::cell::{Cell, RefCell};

    thread_local! {
        /// The sleep assertion each live fake worker holds, in start order.
        static HELD: RefCell<Vec<ActivityAwake>> = const { RefCell::new(Vec::new()) };
        static WORKER_ALIVE: Cell<bool> = const { Cell::new(true) };
    }

    fn held() -> Vec<ActivityAwake> {
        HELD.with(|held| held.borrow().clone())
    }

    struct FakeWorker(ActivityAwake);

    impl PresenceSession for FakeWorker {
        fn running(&mut self) -> bool {
            WORKER_ALIVE.with(Cell::get)
        }
    }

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

    impl Presence for Fake {
        fn supported(&self) -> bool {
            true
        }

        fn permission(&self) -> InputPermission {
            InputPermission::Granted
        }

        fn request_permission(&self) -> Result<(), &'static str> {
            Ok(())
        }

        fn start(&self, awake: &KeepAwake) -> Result<Box<dyn PresenceSession>, &'static str> {
            let awake = if awake.system_idle { ActivityAwake::Always } else { ActivityAwake::Charger };
            WORKER_ALIVE.with(|alive| alive.set(true));
            HELD.with(|held| held.borrow_mut().push(awake));
            Ok(Box::new(FakeWorker(awake)))
        }
    }

    fn activity(name: &str) -> Activity {
        activity_with(name, Arc::default())
    }

    /// An Activity whose Process sessions watch the processes of `processes`.
    fn activity_with(name: &str, processes: Arc<fake::Processes>) -> Activity {
        let path =
            crate::remote::testing::scratch(&format!("activity-{name}")).join("preferences.json");
        Activity::new(Preferences::default(), path, processes, Arc::new(Fake))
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
            more: Vec::new(),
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

    fn run(activity: &mut Activity, run: RunFor) -> Result<(), &'static str> {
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
        let processes = Arc::new(fake::Processes::default());
        let process = processes.start(41);
        let mut activity = activity_with("process-end", processes.clone());
        run(&mut activity, RunFor { mode: RunMode::Process, seconds: 900, pid: Some(41) }).unwrap();
        assert_eq!(activity.set_active(true).mode, "manual");
        activity.tick();
        assert_eq!(activity.status().mode, "manual");
        processes.end(process.pid);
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
        let processes = Arc::new(fake::Processes::default());
        let mut activity = activity_with("process-switch", processes.clone());
        run(&mut activity, RunFor { mode: RunMode::Timer, seconds: 600, pid: None }).unwrap();
        activity.set_active(true);
        run(&mut activity, RunFor { mode: RunMode::Process, seconds: 600, pid: Some(99) }).unwrap();
        let status = activity.status();
        assert_eq!(status.mode, "manual");
        assert_eq!(status.error, Some("runForSwitchFailed"));
        assert!(status.seconds_left.is_some_and(|left| left <= 600 && left > 590));
        assert_eq!(held().len(), 1);
        // A process that lives takes over.
        processes.start(98);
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
    fn a_schedule_rests_in_the_break_between_two_ranges_and_starts_again_after_it() {
        let mut activity = activity("schedule-break");
        let now = Local::now().time();
        let at = |minutes| (now + chrono::Duration::minutes(minutes)).format("%H:%M").to_string();
        let range = |start, end| preferences::TimeRange { start: at(start), end: at(end) };
        let mut preferences = activity.preferences();
        preferences.activity_run.mode = RunMode::Schedule;
        // Now is in the break: the first range ended an hour ago, and the next one starts in an hour.
        (preferences.schedule.start, preferences.schedule.end) = (at(-180), at(-60));
        preferences.schedule.more = vec![range(60, 180)];
        activity.save_preferences(preferences.clone()).unwrap();
        assert_eq!(activity.status().mode, "off");
        assert_eq!(held(), []);
        // The second range arrives, and the break after it.
        preferences.schedule.more = vec![range(-30, 180)];
        activity.save_preferences(preferences.clone()).unwrap();
        assert_eq!(activity.status().mode, "scheduled");
        assert_eq!(held().len(), 1);
        preferences.schedule.more = vec![range(-30, -10), range(60, 180)];
        activity.save_preferences(preferences).unwrap();
        assert_eq!(activity.status().mode, "off");
        assert_eq!(held(), []);
    }

    #[test]
    fn the_assertion_is_released_when_the_app_quits() {
        let mut activity = activity("quit");
        activity.set_active(true);
        drop(activity);
        assert_eq!(held(), []);
    }
}
