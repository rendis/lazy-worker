//! How long a tool runs: until stopped, for a time, while a process lives, or on a daily schedule.
//! Caffeinate and Activity share these rules. Each tool states which modes it offers.

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
#[path = "run_for/macos.rs"]
mod platform;

#[cfg(not(target_os = "macos"))]
#[path = "run_for/unsupported.rs"]
mod platform;

/// Watches a process of this Mac and says when it has ended, without signaling it.
pub use platform::ProcessExit;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RunMode {
    #[default]
    #[serde(alias = "command")]
    UntilStopped,
    Timer,
    Process,
    /// Every day between two times. Only Activity offers it.
    Schedule,
}

impl RunMode {
    pub const ALL: [Self; 4] = [
        Self::UntilStopped,
        Self::Timer,
        Self::Process,
        Self::Schedule,
    ];
}

/// How long a tool runs. `seconds` and `pid` are kept while another mode is chosen, so a return to it finds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RunFor {
    pub mode: RunMode,
    pub seconds: u32,
    pub pid: Option<u32>,
}

impl Default for RunFor {
    fn default() -> Self {
        Self {
            mode: RunMode::UntilStopped,
            seconds: 1800,
            pid: None,
        }
    }
}

impl RunFor {
    /// Checks the mode against the modes a tool offers, and the field that mode needs.
    pub fn validate(&self, offers: &[RunMode]) -> Result<(), &'static str> {
        if !offers.contains(&self.mode) {
            return Err("badRequest");
        }
        match self.mode {
            RunMode::Timer if self.seconds == 0 => Err("runForInvalidDuration"),
            RunMode::Process if !self.pid.is_some_and(valid_pid) => Err("runForInvalidPid"),
            _ => Ok(()),
        }
    }

    pub fn timeout(&self) -> Option<Duration> {
        (self.mode == RunMode::Timer).then(|| Duration::from_secs(self.seconds.into()))
    }

    /// The process a session waits for, in Process mode.
    pub fn process(&self) -> Option<u32> {
        (self.mode == RunMode::Process)
            .then_some(self.pid)
            .flatten()
    }

    /// True when a running session must start its end again: another mode, another process, or another timer.
    pub fn changes_end(&self, other: &Self) -> bool {
        self.mode != other.mode
            || (self.mode == RunMode::Process && self.pid != other.pid)
            || (self.mode == RunMode::Timer && self.seconds != other.seconds)
    }
}

pub fn valid_pid(pid: u32) -> bool {
    (1..=i32::MAX as u32).contains(&pid)
}

/// The whole seconds left until `end`, rounded up, so a timer shows 1 until it ends.
pub fn seconds_left(end: Instant) -> u64 {
    let remaining = end.saturating_duration_since(Instant::now());
    remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0)
}

/// What ends a running session. `W` watches a process, through the adapter of each platform.
pub enum End<W> {
    Stopped,
    At(Instant),
    Exit(W),
}

impl<W> End<W> {
    /// The seconds left, for an end at a time.
    pub fn seconds_left(&self) -> Option<u64> {
        match self {
            Self::At(end) => Some(seconds_left(*end)),
            _ => None,
        }
    }

    /// True once the session must end. `running` asks whether the watched process still lives.
    pub fn reached(&mut self, running: impl FnOnce(&mut W) -> Result<bool, &'static str>) -> bool {
        match self {
            Self::Stopped => false,
            Self::At(end) => Instant::now() >= *end,
            // A watch that fails ends the session, as an exited process does.
            Self::Exit(watch) => !running(watch).unwrap_or(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_checks_only_its_own_field_and_the_modes_offered() {
        let caffeinate = [RunMode::UntilStopped, RunMode::Timer, RunMode::Process];
        let mut run = RunFor {
            seconds: 0,
            pid: Some(u32::MAX),
            ..RunFor::default()
        };
        assert_eq!(run.validate(&caffeinate), Ok(()));
        run.mode = RunMode::Timer;
        assert_eq!(run.validate(&caffeinate), Err("runForInvalidDuration"));
        run.mode = RunMode::Process;
        assert_eq!(run.validate(&caffeinate), Err("runForInvalidPid"));
        run.pid = Some(0);
        assert_eq!(run.validate(&caffeinate), Err("runForInvalidPid"));
        run.pid = Some(i32::MAX as u32);
        assert_eq!(run.validate(&caffeinate), Ok(()));
        run.mode = RunMode::Schedule;
        assert_eq!(run.validate(&caffeinate), Err("badRequest"));
        assert_eq!(run.validate(&RunMode::ALL), Ok(()));
    }

    #[test]
    fn an_end_at_a_time_counts_down_and_is_reached() {
        let mut end: End<()> = End::At(Instant::now() + Duration::from_millis(1500));
        assert_eq!(end.seconds_left(), Some(2));
        assert!(!end.reached(|_| Ok(true)));
        let mut past: End<()> = End::At(Instant::now());
        assert_eq!(past.seconds_left(), Some(0));
        assert!(past.reached(|_| Ok(true)));
    }

    #[test]
    fn a_process_end_is_reached_when_the_process_exits_or_its_watch_fails() {
        let mut end = End::Exit(true);
        assert!(!end.reached(|alive| Ok(*alive)));
        assert!(End::Exit(false).reached(|alive| Ok(*alive)));
        assert!(End::Exit(true).reached(|_| Err("runForProcessUnavailable")));
        assert!(!End::<bool>::Stopped.reached(|_| Ok(false)));
    }

    #[test]
    fn only_a_change_of_what_ends_the_session_restarts_it() {
        let run = RunFor {
            mode: RunMode::Timer,
            seconds: 60,
            pid: Some(4),
        };
        assert!(!run.changes_end(&RunFor {
            pid: Some(9),
            ..run
        }));
        assert!(run.changes_end(&RunFor { seconds: 61, ..run }));
        assert!(run.changes_end(&RunFor {
            mode: RunMode::Process,
            ..run
        }));
        let process = RunFor {
            mode: RunMode::Process,
            ..run
        };
        assert!(process.changes_end(&RunFor {
            pid: Some(5),
            ..process
        }));
        assert!(!process.changes_end(&RunFor {
            seconds: 5,
            ..process
        }));
    }
}
