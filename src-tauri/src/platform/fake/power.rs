use super::Calls;
use crate::platform::{self, AwakeHold, Code, KeepAwake};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
};

/// Supports every field. Records each hold and counts the live ones.
#[derive(Default)]
pub struct Power {
    pub held: Calls<(KeepAwake, Option<u32>)>,
    pub live: Arc<AtomicUsize>,
    /// Each hold for the next run, with the file of the lid.
    pub past_exit: Calls<(KeepAwake, u32, Option<PathBuf>)>,
    /// Refuses such a hold, as a system without one does.
    pub ends_with_app: AtomicBool,
    /// What a reading of the charger answers.
    pub charger: Mutex<Option<bool>>,
    pub charger_readings: AtomicUsize,
    pub lid_sleep_disabled: AtomicBool,
    pub lid_authorized: AtomicBool,
}

struct Hold(Arc<AtomicUsize>);

impl AwakeHold for Hold {
    fn held(&mut self) -> Result<bool, Code> {
        Ok(true)
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl platform::Power for Power {
    fn supports(&self) -> KeepAwake {
        KeepAwake { system_idle: true, display: true, disk: true, system_on_charger: true, user_active: true }
    }

    fn hold(&self, how: &KeepAwake, seconds: Option<u32>) -> Result<Box<dyn AwakeHold>, Code> {
        self.held.push((*how, seconds));
        self.live.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Hold(self.live.clone())))
    }

    fn hold_past_exit(&self, how: &KeepAwake, seconds: u32, lid: Option<&Path>) -> Result<(), Code> {
        if self.ends_with_app.load(Ordering::SeqCst) {
            return Err("caffeinateStartFailed");
        }
        self.past_exit.push((*how, seconds, lid.map(Path::to_owned)));
        Ok(())
    }

    fn on_charger(&self) -> Option<bool> {
        self.charger_readings.fetch_add(1, Ordering::SeqCst);
        *self.charger.lock().unwrap()
    }

    fn supports_lid(&self) -> bool {
        true
    }

    fn lid_sleep_disabled(&self) -> bool {
        self.lid_sleep_disabled.load(Ordering::SeqCst)
    }

    fn set_lid_sleep_disabled(&self, disabled: bool) -> Result<(), Code> {
        self.lid_sleep_disabled.store(disabled, Ordering::SeqCst);
        Ok(())
    }

    fn lid_authorized(&self) -> bool {
        self.lid_authorized.load(Ordering::SeqCst)
    }

    fn authorize_lid(&self) -> Result<(), Code> {
        self.lid_authorized.store(true, Ordering::SeqCst);
        Ok(())
    }
}
