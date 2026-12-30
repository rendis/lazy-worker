//! Keeps the device awake with its lid closed while Caffeinate is on.
//!
//! The system has one switch for this, which the person lets the app change once. After that, the app turns it on and
//! off by itself.

use crate::platform::Power;
use std::{fs, path::PathBuf, sync::Arc};

use serde::{Deserialize, Serialize};

const MARKER: &str = "lid-awake-managed";
/// The marker while the app restarts: the next run renames it back, or it goes with the switch
/// (`Power::hold_past_exit`). Either is one step on one file, so only one of them gets it.
const HANDED: &str = "lid-awake-handed";
// Reading the power source starts a process, so the charger is checked every few ticks.
const CHARGER_CHECK_TICKS: u8 = 5;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LidMode {
    /// The device sleeps when its lid closes, as the system does by default.
    #[default]
    Sleep,
    /// Awake while the charger is connected.
    Charger,
    /// Awake on battery too.
    Always,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub supported: bool,
    /// The device already stays awake with its lid closed, and this app did not set that.
    pub external: bool,
    /// The one-time permission is in place, so a choice asks for no administrator password.
    pub authorized: bool,
}

/// Whether the system switch must be on.
fn wanted(mode: LidMode, caffeinate_active: bool, on_charger: bool) -> bool {
    caffeinate_active
        && match mode {
            LidMode::Sleep => false,
            LidMode::Charger => on_charger,
            LidMode::Always => true,
        }
}

pub struct Lid {
    power: Arc<dyn Power>,
    marker: PathBuf,
    handed: PathBuf,
    /// This app turned the system switch on, so it must turn it off again.
    /// The marker file keeps this across a forced exit.
    managed: bool,
    /// The last reading of the charger that worked.
    on_charger: bool,
    ticks: u8,
}

impl Lid {
    pub fn new(directory: PathBuf, power: Arc<dyn Power>) -> Self {
        let marker = directory.join(MARKER);
        let handed = directory.join(HANDED);
        let managed = fs::rename(&handed, &marker).is_ok() || marker.exists();
        Self {
            power,
            managed,
            marker,
            handed,
            // Until the first reading works, a switch that this app left on stays on.
            on_charger: managed,
            ticks: 0,
        }
    }

    pub fn status(&self) -> Status {
        Status {
            supported: self.power.supports_lid() && !cfg!(feature = "local-preview"),
            external: !self.managed && self.power.lid_sleep_disabled(),
            authorized: self.power.lid_authorized(),
        }
    }

    /// A reading that failed says nothing about the charger, so the last one stands. Taking it as "on battery"
    /// would let a device with its lid closed sleep.
    fn note_charger(&mut self, reading: Option<bool>) {
        self.on_charger = reading.unwrap_or(self.on_charger);
    }

    /// Takes over a switch that was already on, so the chosen mode decides from now on.
    pub fn adopt(&mut self) {
        if !self.managed && self.power.lid_sleep_disabled() {
            self.set_managed(true);
        }
    }

    /// True when this app turned the system switch on and must turn it off again.
    pub fn managed(&self) -> bool {
        self.managed
    }

    /// Leaves the switch on for the next run of the app, and gives the file that says so. This run does not touch the
    /// switch any more.
    pub fn hand_over(&mut self) -> Option<PathBuf> {
        if !self.managed || fs::rename(&self.marker, &self.handed).is_err() {
            return None;
        }
        self.managed = false;
        Some(self.handed.clone())
    }

    /// Takes back what `hand_over` left, because nothing would turn the switch off if the next run never came.
    pub fn take_back(&mut self) {
        self.managed |= fs::rename(&self.handed, &self.marker).is_ok();
    }

    /// Brings the system switch in line with the mode. Call it on every clock tick.
    /// Returns false when the switch had to change and the system refused.
    pub fn reconcile(&mut self, mode: LidMode, caffeinate_active: bool) -> bool {
        if !self.power.supports_lid() || cfg!(feature = "local-preview") {
            return true;
        }
        if mode == LidMode::Charger && caffeinate_active {
            if self.ticks == 0 {
                self.note_charger(self.power.on_charger());
            }
            self.ticks = (self.ticks + 1) % CHARGER_CHECK_TICKS;
        } else {
            self.ticks = 0;
        }

        let wanted = wanted(mode, caffeinate_active, self.on_charger);
        if wanted && !self.managed {
            // A switch that is already on belongs to the user. Leave it as it is.
            if self.power.lid_sleep_disabled() {
                return true;
            }
            if self.power.set_lid_sleep_disabled(true).is_err() {
                return false;
            }
            self.set_managed(true);
        } else if !wanted && self.managed {
            if self.power.set_lid_sleep_disabled(false).is_err() {
                return false;
            }
            self.set_managed(false);
        }
        true
    }

    fn set_managed(&mut self, managed: bool) {
        self.managed = managed;
        let _ = if managed {
            fs::write(&self.marker, [])
        } else {
            fs::remove_file(&self.marker)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::fake::Power;

    #[test]
    fn the_switch_is_wanted_only_while_caffeinate_is_on() {
        assert!(!wanted(LidMode::Always, false, true));
        assert!(!wanted(LidMode::Charger, false, true));
        assert!(!wanted(LidMode::Sleep, true, true));
        assert!(wanted(LidMode::Always, true, false));
    }

    #[test]
    fn charger_mode_follows_the_power_source() {
        assert!(wanted(LidMode::Charger, true, true));
        assert!(!wanted(LidMode::Charger, true, false));
    }

    #[test]
    fn a_failed_reading_keeps_the_last_state_of_the_charger() {
        let directory = std::env::temp_dir().join(format!("lid-charger-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let mut lid = Lid::new(directory.clone(), Arc::new(Power::default()));
        lid.note_charger(None);
        assert!(!lid.on_charger);
        lid.note_charger(Some(true));
        lid.note_charger(None);
        assert!(wanted(LidMode::Charger, true, lid.on_charger));
        lid.note_charger(Some(false));
        lid.note_charger(None);
        assert!(!wanted(LidMode::Charger, true, lid.on_charger));

        // After a forced exit with the switch on, a first reading that fails does not turn it off.
        fs::write(directory.join(MARKER), []).unwrap();
        let mut lid = Lid::new(directory.clone(), Arc::new(Power::default()));
        lid.note_charger(None);
        assert!(wanted(LidMode::Charger, true, lid.on_charger));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_switch_that_is_handed_over_stays_on_for_the_next_run_and_is_its_own() {
        let directory = crate::remote::testing::scratch("lid-handed");
        let power = Arc::new(Power::default());
        let on = || crate::platform::Power::lid_sleep_disabled(&*power);
        let mut lid = Lid::new(directory.clone(), power.clone());
        assert_eq!(lid.hand_over(), None, "a switch that this app did not turn on is not its to give");
        assert!(lid.reconcile(LidMode::Always, true));

        let file = lid.hand_over().unwrap();
        assert!(file.exists() && !lid.managed());
        assert!(lid.reconcile(LidMode::Always, false) && on(), "the run that ends leaves it on");

        let mut next = Lid::new(directory.clone(), power.clone());
        assert!(next.managed() && !file.exists());
        assert!(next.reconcile(LidMode::Always, false) && !on());

        // Nothing could hold the device meanwhile, so the run that ends turns it off as always.
        assert!(next.reconcile(LidMode::Always, true) && next.hand_over().is_some());
        next.take_back();
        assert!(next.managed() && next.reconcile(LidMode::Always, false) && !on());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_app_turns_off_only_the_switch_that_it_turned_on() {
        let directory = crate::remote::testing::scratch("lid-switch");
        let power = Arc::new(Power::default());
        let mut lid = Lid::new(directory.clone(), power.clone());
        assert!(lid.reconcile(LidMode::Always, true));
        assert!(lid.managed() && crate::platform::Power::lid_sleep_disabled(&*power));
        assert!(lid.reconcile(LidMode::Always, false));
        assert!(!lid.managed() && !crate::platform::Power::lid_sleep_disabled(&*power));

        crate::platform::Power::set_lid_sleep_disabled(&*power, true).unwrap();
        assert!(lid.reconcile(LidMode::Always, true) && !lid.managed());
        assert!(lid.reconcile(LidMode::Sleep, true));
        assert!(crate::platform::Power::lid_sleep_disabled(&*power), "a switch of the person stays as it is");
    }
}
