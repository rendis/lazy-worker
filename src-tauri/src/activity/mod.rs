use crate::preferences::{self, ActivityAwake, Preferences};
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
/// the Mac from sleeping as `awake` says, and dropping it ends both.
pub trait Adapter {
    const SUPPORTED: bool;
    type Worker;
    fn start_worker(awake: ActivityAwake) -> Result<Self::Worker, &'static str>;
    fn is_running(worker: &mut Self::Worker) -> bool;
}

enum Mode {
    Manual(Option<Instant>),
    Scheduled,
}

struct Session<A: Adapter> {
    worker: A::Worker,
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

    pub fn save_preferences(&mut self, preferences: Preferences) -> Result<(), &'static str> {
        preferences::save(&self.path, &preferences)?;
        if self.preferences.schedule != preferences.schedule {
            self.skip_schedule = false;
            self.error = None;
        }
        self.preferences = preferences;
        self.apply_awake();
        self.tick();
        Ok(())
    }

    pub fn status(&self) -> Status {
        let (mode, seconds_left) = match self.session.as_ref().map(|session| &session.mode) {
            Some(Mode::Manual(deadline)) => (
                "manual",
                deadline.map(|end| {
                    let remaining = end.saturating_duration_since(Instant::now());
                    remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0)
                }),
            ),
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
            let deadline = self
                .preferences
                .duration
                .seconds()
                .map(|seconds| Instant::now() + Duration::from_secs(seconds));
            self.start(Mode::Manual(deadline));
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
                let finished = match session.mode {
                    Mode::Manual(Some(end)) => Instant::now() >= end,
                    Mode::Scheduled => !in_schedule,
                    Mode::Manual(None) => false,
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

    fn start(&mut self, mode: Mode) {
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

        fn start_worker(awake: ActivityAwake) -> Result<FakeWorker, &'static str> {
            WORKER_ALIVE.with(|alive| alive.set(true));
            HELD.with(|held| held.borrow_mut().push(awake));
            Ok(FakeWorker(awake))
        }

        fn is_running(_: &mut FakeWorker) -> bool {
            WORKER_ALIVE.with(Cell::get)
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
        preferences.duration = preferences::ManualDuration::Hour;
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
        activity.start(Mode::Manual(Some(Instant::now())));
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
        preferences.schedule.enabled = false;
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

    #[test]
    fn the_assertion_is_released_when_the_app_quits() {
        let mut activity = activity("quit");
        activity.set_active(true);
        drop(activity);
        assert_eq!(held(), []);
    }
}
