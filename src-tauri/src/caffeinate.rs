use crate::platform::{AwakeHold, Code, ExitWatch, KeepAwake, Power, ProcessId, Processes, RunningApp};
use crate::run_for::{self, RunFor, RunMode};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc, time::Instant};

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
    /// The screen stays on, and only on the charger. No system has such a hold: one for the screen lasts on battery too,
    /// and keeps the device awake with it. So the screen gets a hold of its own, which lives while the charger is
    /// connected.
    fn screen_follows_charger(&self) -> bool {
        self.d && self.s && !self.i
    }

    /// What the hold that lasts the whole session keeps awake.
    fn session(&self) -> KeepAwake {
        KeepAwake {
            system_idle: self.i,
            display: self.d && !self.screen_follows_charger(),
            disk: self.m,
            system_on_charger: self.s,
            user_active: self.u,
        }
    }

    fn any(&self) -> bool {
        self.i || self.d || self.m || self.s || self.u
    }
}

const SCREEN: KeepAwake = KeepAwake { system_idle: false, display: true, disk: false, system_on_charger: false, user_active: false };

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
        if !self.flags.any() {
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
pub fn list_processes(apps: Vec<RunningApp>, processes: &dyn Processes) -> Result<Vec<RunningProcess>, Code> {
    let mut others: Vec<_> = processes
        .list_own()
        .into_iter()
        .map(|process| {
            // A system may cut the name of a process short, but not the path of its program.
            let program = processes.program(process.pid).and_then(|path| Some(path.file_name()?.to_str()?.to_owned()));
            RunningProcess { pid: process.pid.0, name: program.unwrap_or(process.name), bundle_id: None }
        })
        .collect();
    // This app runs, so an empty list is a failed reading.
    if others.is_empty() {
        return Err("caffeinateProcessListFailed");
    }
    others.sort_unstable_by(|a, b| {
        a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()).then(a.pid.cmp(&b.pid))
    });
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

/// What a session holds, and the process it waits for.
struct Worker {
    hold: Box<dyn AwakeHold>,
    target: Option<Box<dyn ExitWatch>>,
    /// Keeps the screen on while the charger is connected.
    screen: Option<Box<dyn AwakeHold>>,
}

impl Worker {
    fn start(settings: &CaffeinateSettings, processes: &dyn Processes, power: &dyn Power) -> Result<Self, Code> {
        let target = watch(settings, processes)?;
        Ok(Self { hold: hold(settings, power)?, target, screen: None })
    }

    fn reconfigure(
        &mut self,
        settings: &CaffeinateSettings,
        target_changed: bool,
        processes: &dyn Processes,
        power: &dyn Power,
    ) -> Result<(), Code> {
        let target = target_changed.then(|| watch(settings, processes)).transpose()?;
        // Prepare the new hold before replacing the one that protects the current target.
        let mut new = hold(settings, power)?;
        if !new.held()? {
            return Err("caffeinateExited");
        }
        self.hold = new;
        if let Some(target) = target {
            self.target = target;
        }
        Ok(())
    }

    /// Starts or ends the hold of the screen. One that could not start, or that ended, is tried again on the next call.
    fn hold_screen(&mut self, on: bool, power: &dyn Power) {
        if !on {
            self.screen = None;
        } else if self.screen.as_mut().is_none_or(|screen| screen.held() != Ok(true)) {
            self.screen = power.hold(&SCREEN, None).ok();
        }
    }

    fn is_running(&mut self) -> Result<bool, Code> {
        if !self.hold.held()? {
            return Ok(false);
        }
        match &mut self.target {
            None => Ok(true),
            Some(process) => process.running(),
        }
    }
}

/// The process that a Process session waits for.
fn watch(settings: &CaffeinateSettings, processes: &dyn Processes) -> Result<Option<Box<dyn ExitWatch>>, Code> {
    if settings.run.mode != RunMode::Process {
        return Ok(None);
    }
    processes.watch_exit(ProcessId(settings.run.pid.ok_or("runForInvalidPid")?)).map(Some)
}

fn hold(settings: &CaffeinateSettings, power: &dyn Power) -> Result<Box<dyn AwakeHold>, Code> {
    power.hold(&settings.flags.session(), (settings.run.mode == RunMode::Timer).then_some(settings.run.seconds))
}

struct Session {
    worker: Worker,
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
    power: Arc<dyn Power>,
}

impl Caffeinate {
    pub fn new(processes: Arc<dyn Processes>, power: Arc<dyn Power>) -> Self {
        Self {
            session: None,
            error: None,
            processes,
            power,
        }
    }

    fn supported(&self) -> bool {
        self.power.supports() != KeepAwake::default()
    }

    pub fn status(&mut self) -> Status {
        let mut status = Status {
            mode: "off",
            supported: self.supported(),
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
    /// A reading that failed leaves the screen as it is.
    pub fn follow_charger(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !session.settings.flags.screen_follows_charger() {
            return;
        }
        if session.ticks == 0 {
            if let Some(on_charger) = self.power.on_charger() {
                session.worker.hold_screen(on_charger, &*self.power);
            }
        }
        session.ticks = (session.ticks + 1) % CHARGER_CHECK_TICKS;
    }

    /// Leaves what the session holds now for the next run of the app, for `seconds` at most. False when nothing runs,
    /// or when this system lets go of it with the app.
    pub fn hold_past_exit(&mut self, seconds: u32, lid: Option<&Path>) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let mut how = session.settings.flags.session();
        how.display |= session.worker.screen.is_some();
        self.power.hold_past_exit(&how, seconds, lid).is_ok()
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
            .reconfigure(&settings, target_changed, &*self.processes, &*self.power)
            .is_err()
        {
            self.error = Some("runForSwitchFailed");
            return;
        }
        if end_changed || settings.run.timeout().is_some() {
            session.started_at = Instant::now();
        }
        if !settings.flags.screen_follows_charger() {
            session.worker.hold_screen(false, &*self.power);
        }
        // The next tick reads the charger at once.
        session.ticks = 0;
        session.settings = settings;
    }

    fn start(&self, settings: &CaffeinateSettings) -> Result<Session, &'static str> {
        if self.supported() {
            settings.validate()?;
        }
        let worker = Worker::start(settings, &*self.processes, &*self.power)?;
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
    use crate::platform::fake;
    use std::sync::atomic::Ordering;

    #[test]
    fn what_the_session_holds_stays_for_the_next_run() {
        let power = Arc::new(fake::Power::default());
        *power.charger.lock().unwrap() = Some(true);
        let mut tool = Caffeinate::new(Arc::new(fake::Processes::default()), power.clone());
        assert!(!tool.hold_past_exit(9, None), "off, so there is nothing to leave");
        let mut settings = CaffeinateSettings::default();
        settings.flags.d = true;
        tool.set_active(true, &settings);
        tool.follow_charger();
        assert!(tool.hold_past_exit(9, Some(Path::new("lid"))));
        // The screen has a hold of its own on the charger, and it stays on too: a screen that goes off can lock.
        let held = KeepAwake { system_on_charger: true, display: true, ..KeepAwake::default() };
        assert_eq!(power.past_exit.all(), [(held, 9, Some("lid".into()))]);
        power.ends_with_app.store(true, Ordering::SeqCst);
        assert!(!tool.hold_past_exit(9, None));
    }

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
        let screen = |flags: CaffeinateFlags| flags.session().display;
        assert!(!screen(flags(false, true, true)));
        assert!(screen(flags(true, false, true)));
        assert!(screen(flags(true, true, true)));
        assert!(screen(flags(false, false, true)));
        assert!(flags(false, true, true).session().system_on_charger);
    }

    #[test]
    fn active_timer_keeps_its_elapsed_time_until_an_effective_change() {
        let mut caffeinate = Caffeinate::new(Arc::new(fake::Processes::default()), Arc::new(fake::Power::default()));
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

    #[test]
    fn the_screen_is_held_while_the_charger_is_connected() {
        let power = Arc::new(fake::Power::default());
        let mut caffeinate = Caffeinate::new(Arc::new(fake::Processes::default()), power.clone());
        let mut settings = CaffeinateSettings::default();
        settings.flags.d = true;
        assert_eq!(caffeinate.set_active(true, &settings).mode, "manual");
        // The session is one hold, and the screen is the second.
        let mut screen_after = |charger: Option<bool>| {
            *power.charger.lock().unwrap() = charger;
            (0..CHARGER_CHECK_TICKS).for_each(|_| caffeinate.follow_charger());
            power.live.load(Ordering::SeqCst) == 2
        };
        assert!(screen_after(Some(true)));
        assert!(screen_after(None));
        assert!(!screen_after(Some(false)));
        assert!(!screen_after(None));
        assert!(screen_after(Some(true)));

        // Without the screen, the session goes on and the charger is not read again.
        settings.flags.d = false;
        caffeinate.apply_settings(settings);
        assert_eq!(power.live.load(Ordering::SeqCst), 1);
        let readings = power.charger_readings.load(Ordering::SeqCst);
        caffeinate.follow_charger();
        assert_eq!(power.charger_readings.load(Ordering::SeqCst), readings);
        assert_eq!(caffeinate.status().mode, "manual");
        caffeinate.set_active(false, &CaffeinateSettings::default());
        assert_eq!(power.live.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn reconfiguring_a_process_keeps_the_target_and_a_failed_replacement_keeps_the_hold() {
        let (processes, power) = (Arc::new(fake::Processes::default()), Arc::new(fake::Power::default()));
        let process = processes.start(41);
        let mut settings = CaffeinateSettings::default();
        settings.run.mode = RunMode::Process;
        settings.run.pid = Some(41);
        let mut worker = Worker::start(&settings, &*processes, &*power).unwrap();
        settings.flags.i = true;
        worker.reconfigure(&settings, false, &*processes, &*power).unwrap();
        assert_eq!(power.held.all().len(), 2);
        assert_eq!(power.live.load(Ordering::SeqCst), 1);

        let mut missing = settings.clone();
        missing.run.pid = Some(77);
        assert_eq!(worker.reconfigure(&missing, true, &*processes, &*power), Err("runForProcessUnavailable"));
        assert_eq!(power.held.all().len(), 2);
        assert_eq!(worker.is_running(), Ok(true));

        processes.end(process.pid);
        assert_eq!(worker.is_running(), Ok(false));
    }

    #[test]
    fn the_processes_of_this_user_are_listed_by_name() {
        let system = crate::platform::system();
        let listed = list_processes(Vec::new(), &*system.processes).unwrap();
        assert!(listed.iter().any(|process| process.pid == std::process::id()));
        assert!(listed.windows(2).all(|pair| pair[0].name.to_ascii_lowercase() <= pair[1].name.to_ascii_lowercase()));
    }
}
