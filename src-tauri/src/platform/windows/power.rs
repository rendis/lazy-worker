//! The Windows adapter of `Power`: power requests, which `powercfg /requests` lists with the reason given here. Windows
//! drops them when the app ends.
//!
//! Windows has no request that lasts only on the charger, so such a hold follows the charger on each `held`. What the
//! lid does is a choice of the power plan of the person, and the app leaves it alone.

use super::identity::Handle;
use crate::platform::{AwakeHold, Code, KeepAwake, Power};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE,
    System::{
        Power::{
            GetSystemPowerStatus, PowerClearRequest, PowerCreateRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired,
            PowerSetRequest, POWER_REQUEST_TYPE, SYSTEM_POWER_STATUS,
        },
        SystemServices::POWER_REQUEST_CONTEXT_VERSION,
        Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0},
    },
};

const FAILED: Code = "caffeinateStartFailed";

pub fn adapter() -> Arc<dyn Power> {
    Arc::new(Requests)
}

struct Requests;

/// The requests that `how` makes now. A screen that stays on keeps the device awake with it.
fn wanted(how: &KeepAwake, on_charger: impl FnOnce() -> bool) -> (bool, bool) {
    let system = how.system_idle || how.display || (how.system_on_charger && on_charger());
    (system, how.display)
}

struct Hold {
    request: Handle,
    how: KeepAwake,
    until: Option<Instant>,
    system: bool,
    display: bool,
}

impl Hold {
    fn change(&self, kind: POWER_REQUEST_TYPE, on: bool) -> Result<(), Code> {
        // SAFETY: the handle is an open power request.
        let changed = unsafe { if on { PowerSetRequest(self.request.0, kind) } else { PowerClearRequest(self.request.0, kind) } };
        if changed == 0 {
            Err(FAILED)
        } else {
            Ok(())
        }
    }

    fn follow(&mut self) -> Result<(), Code> {
        // A reading that failed says nothing about the charger, so what is held now stands.
        let (system, display) = wanted(&self.how, || on_charger().unwrap_or(self.system));
        if system != self.system {
            self.change(PowerRequestSystemRequired, system)?;
            self.system = system;
        }
        if display != self.display {
            self.change(PowerRequestDisplayRequired, display)?;
            self.display = display;
        }
        Ok(())
    }
}

impl AwakeHold for Hold {
    fn held(&mut self) -> Result<bool, Code> {
        if self.until.is_some_and(|until| Instant::now() >= until) {
            return Ok(false);
        }
        self.follow().map_err(|_| "caffeinateExited")?;
        Ok(true)
    }
}

fn on_charger() -> Option<bool> {
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: the struct is valid for the call that fills it.
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return None;
    }
    match status.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

impl Power for Requests {
    fn supports(&self) -> KeepAwake {
        KeepAwake { system_idle: true, display: true, system_on_charger: true, ..KeepAwake::default() }
    }

    fn hold(&self, how: &KeepAwake, seconds: Option<u32>) -> Result<Box<dyn AwakeHold>, Code> {
        let mut reason: Vec<u16> = "Lazy Worker keeps this device awake".encode_utf16().chain([0]).collect();
        let context = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 { SimpleReasonString: reason.as_mut_ptr() },
        };
        // SAFETY: the context and its text live for the whole call, which copies them.
        let request = unsafe { PowerCreateRequest(&context) };
        if request.is_null() || request == INVALID_HANDLE_VALUE {
            return Err(FAILED);
        }
        let until = seconds.map(|seconds| Instant::now() + Duration::from_secs(seconds.into()));
        let mut hold = Hold { request: Handle(request), how: *how, until, system: false, display: false };
        hold.follow()?;
        Ok(Box::new(hold))
    }

    fn on_charger(&self) -> Option<bool> {
        on_charger()
    }

    fn supports_lid(&self) -> bool {
        false
    }

    fn lid_sleep_disabled(&self) -> bool {
        false
    }

    fn set_lid_sleep_disabled(&self, _: bool) -> Result<(), Code> {
        Err("lidChangeFailed")
    }

    fn lid_authorized(&self) -> bool {
        false
    }

    fn authorize_lid(&self) -> Result<(), Code> {
        Err("lidAuthorizationFailed")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hold_for_the_charger_follows_it_and_the_screen_keeps_the_device() {
        let charger = KeepAwake { system_on_charger: true, ..KeepAwake::default() };
        assert_eq!(wanted(&charger, || true), (true, false));
        assert_eq!(wanted(&charger, || false), (false, false));
        assert_eq!(wanted(&KeepAwake { system_idle: true, ..charger }, || false), (true, false));
        assert_eq!(wanted(&KeepAwake { display: true, ..KeepAwake::default() }, || false), (true, true));
    }

    #[test]
    fn a_hold_lasts_until_its_time_is_over() {
        let how = KeepAwake { system_idle: true, display: true, ..KeepAwake::default() };
        let mut hold = Requests.hold(&how, Some(1)).unwrap();
        assert_eq!(hold.held(), Ok(true));
        std::thread::sleep(Duration::from_millis(1100));
        assert_eq!(hold.held(), Ok(false));
        assert_eq!(Requests.hold(&how, None).unwrap().held(), Ok(true));
    }
}
