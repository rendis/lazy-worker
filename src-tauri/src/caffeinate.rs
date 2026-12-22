use crate::platform::{Processes, RunningApp};
use crate::run_for::{self, RunFor, RunMode};
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Instant};

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::{CaffeinateSettings, RunningProcess};
    use crate::platform::Processes;

    pub const SUPPORTED: bool = false;

    pub fn list_processes() -> Result<Vec<RunningProcess>, &'static str> {
        Err("caffeinateUnsupported")
    }

    pub struct Worker;

    impl Worker {
        pub fn start(_settings: &CaffeinateSettings, _processes: &dyn Processes) -> Result<Self, &'static str> {
            Err("caffeinateUnsupported")
        }

        pub fn is_running(&mut self) -> Result<bool, &'static str> {
            Ok(false)
        }

        pub fn reconfigure(
            &mut self,
            _settings: &CaffeinateSettings,
            _target_changed: bool,
            _processes: &dyn Processes,
        ) -> Result<(), &'static str> {
            Err("caffeinateUnsupported")
        }

        pub fn hold_screen(&mut self, _on: bool) {}
    }
}

// Reading the power source starts a process, so the charger is checked every few ticks.
const CHARGER_CHECK_TICKS: u8 = 5;

#[derive(Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct CaffeinateFlags {
    pub i: bool,
    pub d: bool,
    pub m: bool,
    pub s: bool,
    pub u: bool,
}

impl Default for CaffeinateFlags {
    fn default() -> Self {
        // A new installation stays awake on the charger and sleeps as usual on battery.
        Self {
            i: false,
            d: false,
            m: false,
            s: true,
            u: false,
        }
    }
}

impl CaffeinateFlags {
    /// The screen stays on, and only on the charger. macOS has no such assertion: `-d` holds on battery too, and keeps
    /// the device awake with it. So the screen gets an assertion of its own, which lives while the charger is connected.
    fn screen_follows_charger(&self) -> bool {
        self.d && self.s && !self.i
    }

    /// The flags of the assertion that lasts the whole session.
    fn session(&self) -> impl Iterator<Item = &'static str> {
        let screen = !self.screen_follows_charger();
        self.enabled().filter(move |flag| screen || *flag != "-d")
    }

    fn enabled(&self) -> impl Iterator<Item = &'static str> {
        [
            (self.i, "-i"),
            (self.d, "-d"),
            (self.m, "-m"),
            (self.s, "-s"),
            (self.u, "-u"),
        ]
        .into_iter()
        .filter_map(|(enabled, flag)| enabled.then_some(flag))
    }
}

/// The modes Caffeinate offers. A schedule belongs to Activity.
pub const OFFERS: [RunMode; 3] = [RunMode::UntilStopped, RunMode::Timer, RunMode::Process];

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CaffeinateSettings {
    /// How long it runs, saved as `mode`, `seconds`, and `pid` beside the flags.
    #[serde(flatten)]
    pub run: RunFor,
    pub flags: CaffeinateFlags,
}

impl CaffeinateSettings {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.flags.enabled().next().is_none() {
            return Err("caffeinateNoFlags");
        }

        self.run.validate(&OFFERS)
    }
}

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunningProcess {
    pub pid: u32,
    pub name: String,
    /// The application this process is, by its identifier. Processes that are not an application have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
}

/// The open applications by name first, then the other processes of this user.
pub fn list_processes(apps: Vec<RunningApp>) -> Result<Vec<RunningProcess>, &'static str> {
    let others = platform::list_processes()?;
    Ok(merge(apps, others))
}

fn merge(apps: Vec<RunningApp>, others: Vec<RunningProcess>) -> Vec<RunningProcess> {
    let mut listed: Vec<RunningProcess> = apps
        .into_iter()
        .map(|app| RunningProcess { pid: app.pid.0, name: app.name, bundle_id: Some(app.id.as_str().to_owned()) })
        .collect();
    let taken: Vec<u32> = listed.iter().map(|process| process.pid).collect();
    listed.extend(others.into_iter().filter(|process| !taken.contains(&process.pid)));
    listed
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub mode: &'static str,
    pub supported: bool,
    pub seconds_left: Option<u64>,
    pub elapsed_seconds: Option<u64>,
    pub error: Option<&'static str>,
}

struct Session {
    worker: platform::Worker,
    started_at: Instant,
    settings: CaffeinateSettings,
    /// Counts the ticks between two readings of the charger.
    ticks: u8,
}

pub struct Caffeinate {
    session: Option<Session>,
    error: Option<&'static str>,
    /// Watches the process of a Process session.
    processes: Arc<dyn Processes>,
}

impl Caffeinate {
    pub fn new(processes: Arc<dyn Processes>) -> Self {
        Self {
            session: None,
            error: None,
            processes,
        }
    }

    pub fn status(&mut self) -> Status {
        let mut status = Status {
            mode: "off",
            supported: platform::SUPPORTED,
            seconds_left: None,
            elapsed_seconds: None,
            error: self.error,
        };
        if let Some(session) = &mut self.session {
            match session.worker.is_running() {
                Ok(true) => {
                    let elapsed = session.started_at.elapsed();
                    status.mode = "manual";
                    status.elapsed_seconds = Some(elapsed.as_secs());
                    status.seconds_left = session
                        .settings
                        .run
                        .timeout()
                        .map(|timeout| run_for::seconds_left(session.started_at + timeout));
                }
                finished => {
                    self.error = finished.err();
                    self.session = None;
                    status.error = self.error;
                }
            }
        }
        status
    }

    /// Keeps the screen on while the charger is connected, for a session that asks for it. Call it on every clock tick.
    /// A reading of `None` failed, and leaves the screen as it is.
    pub fn follow_charger(&mut self, on_charger: impl FnOnce() -> Option<bool>) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !session.settings.flags.screen_follows_charger() {
            return;
        }
        if session.ticks == 0 {
            if let Some(on_charger) = on_charger() {
                session.worker.hold_screen(on_charger);
            }
        }
        session.ticks = (session.ticks + 1) % CHARGER_CHECK_TICKS;
    }

    pub fn set_active(&mut self, active: bool, settings: &CaffeinateSettings) -> Status {
        if !active {
            self.session = None;
            self.error = None;
        } else if self.status().mode == "off" {
            self.error = match self.start(settings) {
                Ok(session) => {
                    self.session = Some(session);
                    None
                }
                Err(error) => Some(error),
            };
        }
        self.status()
    }

    pub fn apply_settings(&mut self, settings: CaffeinateSettings) {
        self.status();
        let Some(session) = &mut self.session else {
            return;
        };

        self.error = None;
        let end_changed = session.settings.run.changes_end(&settings.run);
        let target_changed = session.settings.run.mode != settings.run.mode
            || session.settings.run.process() != settings.run.process();
        if !end_changed && session.settings.flags == settings.flags {
            return;
        }

        if session
            .worker
            .reconfigure(&settings, target_changed, &*self.processes)
            .is_err()
        {
            self.error = Some("runForSwitchFailed");
            return;
        }
        if end_changed || settings.run.timeout().is_some() {
            session.started_at = Instant::now();
        }
        if !settings.flags.screen_follows_charger() {
            session.worker.hold_screen(false);
        }
        // The next tick reads the charger at once.
        session.ticks = 0;
        session.settings = settings;
    }

    fn start(&self, settings: &CaffeinateSettings) -> Result<Session, &'static str> {
        if platform::SUPPORTED {
            settings.validate()?;
        }
        let worker = platform::Worker::start(settings, &*self.processes)?;
        Ok(Session {
            worker,
            started_at: Instant::now(),
            settings: settings.clone(),
            ticks: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_apps_come_first_by_name_and_are_not_listed_twice() {
        let apps = vec![RunningApp { id: crate::platform::AppId::new("com.example.app"), name: "Example".into(), pid: crate::platform::ProcessId(30) }];
        let others = vec![
            RunningProcess { pid: 8, name: "Alpha".into(), bundle_id: None },
            RunningProcess { pid: 30, name: "Example".into(), bundle_id: None },
        ];
        let listed = merge(apps, others);
        assert_eq!(listed.iter().map(|process| process.pid).collect::<Vec<_>>(), [30, 8]);
        assert_eq!(listed[0].bundle_id.as_deref(), Some("com.example.app"));
        assert_eq!(serde_json::to_value(&listed[1]).unwrap(), serde_json::json!({"pid": 8, "name": "Alpha"}));
    }

    #[test]
    fn preferences_without_caffeinate_settings_stay_awake_on_the_charger_only() {
        let settings: CaffeinateSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(
            serde_json::to_value(settings).unwrap(),
            serde_json::json!({
                "mode": "untilStopped",
                "flags": {"i": false, "d": false, "m": false, "s": true, "u": false},
                "seconds": 1800, "pid": null
            })
        );
    }

    #[test]
    fn legacy_command_migrates_without_retaining_executable_arguments() {
        let settings: CaffeinateSettings = serde_json::from_str(
            r#"{"mode":"command","executable":"/usr/bin/true","arguments":["old"],"flags":{"d":true}}"#,
        )
        .unwrap();
        assert!(matches!(settings.run.mode, RunMode::UntilStopped));
        assert!(settings.flags.d);
        let saved = serde_json::to_value(settings).unwrap();
        assert_eq!(saved["mode"], "untilStopped");
        assert!(saved.get("executable").is_none());
        assert!(saved.get("arguments").is_none());
    }

    #[test]
    fn caffeinate_offers_no_schedule_and_needs_a_flag() {
        let mut settings = CaffeinateSettings::default();
        assert_eq!(settings.validate(), Ok(()));
        settings.run.mode = RunMode::Schedule;
        assert_eq!(settings.validate(), Err("badRequest"));
        settings.run.mode = RunMode::Timer;
        settings.run.seconds = 0;
        assert_eq!(settings.validate(), Err("runForInvalidDuration"));
        settings.flags.s = false;
        assert_eq!(settings.validate(), Err("caffeinateNoFlags"));
    }

    #[test]
    fn the_screen_follows_the_charger_only_when_the_device_does() {
        let flags = |i, s, d| CaffeinateFlags { i, d, m: false, s, u: false };
        let session = |flags: CaffeinateFlags| flags.session().collect::<Vec<_>>();
        assert_eq!(session(flags(false, true, true)), ["-s"]);
        assert_eq!(session(flags(true, false, true)), ["-i", "-d"]);
        assert_eq!(session(flags(true, true, true)), ["-i", "-d", "-s"]);
        assert_eq!(session(flags(false, false, true)), ["-d"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn active_timer_keeps_its_elapsed_time_until_an_effective_change() {
        let mut caffeinate = Caffeinate::new(Arc::new(crate::platform::fake::Processes::default()));
        let mut settings = CaffeinateSettings::default();
        settings.run.mode = RunMode::Timer;
        assert_eq!(caffeinate.set_active(true, &settings).mode, "manual");
        let started_at = Instant::now() - std::time::Duration::from_secs(60);
        caffeinate.session.as_mut().unwrap().started_at = started_at;

        caffeinate.apply_settings(settings.clone());
        assert_eq!(caffeinate.session.as_ref().unwrap().started_at, started_at);

        settings.run.seconds += 60;
        caffeinate.apply_settings(settings);
        let status = caffeinate.status();
        assert_eq!(status.mode, "manual");
        assert!(caffeinate.session.as_ref().unwrap().started_at > started_at);
    }
}
