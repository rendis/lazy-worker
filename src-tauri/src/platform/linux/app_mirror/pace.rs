//! When a mirror sends less, gives way and ends by itself. The rules are the ones of the Mac (`native/mirror/Host.swift`).

use super::video::Quality;
use std::time::{Duration, Instant};

/// Sharp, balanced and light, as the viewer names them.
pub const LEVELS: [&str; 3] = ["sharp", "balanced", "light"];
const QUALITIES: [Quality; 3] = [Quality { rate: 40_000_000, coarsest: 22 }, Quality { rate: 12_000_000, coarsest: 30 }, Quality { rate: 4_000_000, coarsest: 38 }];

/// How long pictures must have been skipped, without a break, before the quality goes down a step.
const SKIPPING: Duration = Duration::from_millis(300);
const BETWEEN_STEPS: Duration = Duration::from_secs(1);
/// How long the connection must keep up before a step comes back. It doubles each time a step did not hold.
const STEP_UP: Duration = Duration::from_secs(30);
const MOST_STEP_UP: Duration = Duration::from_secs(480);
const DID_NOT_HOLD: Duration = Duration::from_secs(15);

/// The quality that the person picked, and the steps that a slow connection took off it.
pub struct Pace {
    chosen: usize,
    lowered: usize,
    step_up: Duration,
    skipping: Option<Instant>,
    skipped: Option<Instant>,
    stepped: Option<Instant>,
    raised: Option<Instant>,
}

impl Default for Pace {
    fn default() -> Self {
        Self { chosen: 0, lowered: 0, step_up: STEP_UP, skipping: None, skipped: None, stepped: None, raised: None }
    }
}

impl Pace {
    pub fn level(&self) -> usize {
        (self.chosen + self.lowered).min(LEVELS.len() - 1)
    }

    pub fn quality(&self) -> Quality {
        QUALITIES[self.level()]
    }

    /// The most bytes that may wait before a picture is skipped: a fifth of a second of them.
    pub fn limit(&self) -> usize {
        (self.quality().rate as usize / 40).max(150_000)
    }

    pub fn choose(&mut self, level: &str) {
        *self = Self { chosen: LEVELS.iter().position(|known| *known == level).unwrap_or(0), ..Self::default() };
    }

    /// A picture was skipped. Answers whether the quality changed.
    pub fn skipped(&mut self, now: Instant) -> bool {
        self.skipped = Some(now);
        let since = *self.skipping.get_or_insert(now);
        let soon = self.stepped.is_some_and(|at| now - at <= BETWEEN_STEPS);
        if now - since <= SKIPPING || soon || self.level() + 1 == LEVELS.len() {
            return false;
        }
        if self.raised.is_some_and(|at| now - at < DID_NOT_HOLD) {
            self.step_up = (self.step_up * 2).min(MOST_STEP_UP);
        }
        self.lowered += 1;
        self.stepped = Some(now);
        true
    }

    pub fn sent(&mut self) {
        self.skipping = None;
    }

    /// Looked at now and then. Answers whether the quality changed.
    pub fn keeps_up(&mut self, now: Instant) -> bool {
        let long = |at: Option<Instant>| at.is_none_or(|at| now - at > self.step_up);
        if self.lowered == 0 || !long(self.skipped) || !long(self.stepped) {
            return false;
        }
        self.lowered -= 1;
        (self.stepped, self.raised) = (Some(now), Some(now));
        true
    }
}

/// Input within this time makes a mirror give way.
const JUST_NOW: Duration = Duration::from_millis(500);
/// Input newer than the last one of ours by this much is of the person at the device.
const MARGIN: Duration = Duration::from_millis(150);

/// Two inputs apart by more than the first and less than the second are of a person.
const AGAIN: (Duration, Duration) = (Duration::from_millis(50), Duration::from_secs(1));

/// Tells the person at this device from all else that the desktop counts as use: what a mirror sends, a screen that comes or
/// goes, and an app that asks for the device to stay awake. The last ones come alone, and a person never does.
#[derive(Default)]
pub struct Here(Option<Instant>);

impl Here {
    /// `idle` is the time since the last input, and `posted` since the last one of ours.
    pub fn used(&mut self, now: Instant, idle: Option<Duration>, posted: Option<Duration>) -> bool {
        // Ours may say so a moment after the desktop counted it.
        self.0 = self.0.filter(|first| posted.is_none_or(|posted| posted > now - *first + MARGIN));
        let Some(idle) = idle.filter(|idle| *idle < JUST_NOW && posted.is_none_or(|posted| posted > *idle + MARGIN)) else { return false };
        let last = now - idle;
        match self.0.map(|first| last.saturating_duration_since(first)) {
            Some(apart) if apart <= AGAIN.0 => false,
            Some(apart) if apart < AGAIN.1 => std::mem::take(&mut self.0).is_some(),
            _ => {
                self.0 = Some(last);
                false
            }
        }
    }
}

/// Why a mirror ends by itself: the byte of a `reason` frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    Idle = 1,
    Hidden = 2,
}

/// Whether nobody used the mirror, or saw it, for the time that the viewer set. No time is never.
pub fn unused(minutes: u32, used: Duration, hidden: Option<Duration>) -> Option<Reason> {
    let limit = Duration::from_secs(u64::from(minutes) * 60);
    if minutes == 0 {
        None
    } else if hidden.is_some_and(|hidden| hidden >= limit) {
        Some(Reason::Hidden)
    } else {
        (hidden.is_none() && used >= limit).then_some(Reason::Idle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(count: u64) -> Duration {
        Duration::from_millis(count)
    }

    #[test]
    fn a_slow_connection_takes_one_step_at_a_time_and_gives_it_back() {
        let (mut pace, start) = (Pace::default(), Instant::now());
        assert!(!pace.skipped(start), "one large picture is no reason");
        pace.sent();
        assert!(!pace.skipped(start + ms(400)));
        assert!(pace.skipped(start + ms(800)));
        assert!(!pace.skipped(start + ms(1200)), "at most one in a second");
        assert!(pace.skipped(start + ms(2000)));
        assert!(!pace.skipped(start + ms(9000)), "there is none below");
        assert_eq!(pace.level(), 2);
        pace.sent();
        assert!(!pace.keeps_up(start + ms(30_000)));
        assert!(pace.keeps_up(start + ms(40_000)));
        assert_eq!(pace.level(), 1);
        // It did not hold, so the next one waits twice as long.
        pace.skipped(start + ms(41_000));
        assert!(pace.skipped(start + ms(42_000)));
        assert!(!pace.keeps_up(start + ms(80_000)) && pace.keeps_up(start + ms(103_000)));
        pace.choose("balanced");
        assert_eq!((pace.level(), pace.quality().rate), (1, 12_000_000));
        pace.choose("other");
        assert_eq!(pace.level(), 0);
    }

    /// Whether the person was seen, looking four times a second at inputs and marks that came at these times.
    fn seen(inputs: &[u64], marks: &[u64]) -> bool {
        let (start, mut here) = (Instant::now(), Here::default());
        (0..12).map(|look| look * 250).any(|at| {
            let age = |times: &[u64]| times.iter().filter(|time| **time <= at).max().map(|time| ms(at - time));
            here.used(start + ms(at), age(inputs), age(marks))
        })
    }

    #[test]
    fn only_input_that_nobody_of_ours_sent_is_of_the_person_here() {
        assert!(seen(&[600, 700, 800, 900, 1000], &[]), "a pointer that moves");
        assert!(seen(&[600, 900], &[100]), "two keys");
        assert!(!seen(&[600], &[]), "an app that keeps the device awake");
        assert!(!seen(&[700, 2300], &[]));
        assert!(!seen(&[740, 990, 1240], &[740, 990, 1240]), "what the viewer does");
        assert!(!seen(&[740, 1100], &[760, 1100]), "a screen that comes, which is said a moment later");
        assert!(!seen(&[], &[]));
    }

    #[test]
    fn a_mirror_ends_only_after_the_time_that_was_set() {
        let minutes = |count: u64| Duration::from_secs(count * 60);
        assert_eq!(unused(0, minutes(900), Some(minutes(900))), None);
        assert_eq!(unused(10, minutes(9), None), None);
        assert_eq!(unused(10, minutes(10), None), Some(Reason::Idle));
        assert_eq!(unused(10, minutes(30), Some(minutes(2))), None, "it was just covered");
        assert_eq!(unused(10, minutes(30), Some(minutes(10))), Some(Reason::Hidden));
    }
}
