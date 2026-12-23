//! The Windows adapter of `LoginItem`: a value of the `Run` key of this user, which Task Manager and Settings list.

use super::registry;
use crate::platform::{login_item::AT_LOGIN, Code, LoginItem};
use std::sync::Arc;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows keeps what the person turned off in Task Manager or Settings.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

pub fn adapter() -> Arc<dyn LoginItem> {
    Arc::new(RunKey(super::IDENTIFIER))
}

struct RunKey(&'static str);

/// The first byte of an entry is odd while the person has it off.
fn turned_off(entry: Option<Vec<u8>>) -> bool {
    entry.and_then(|bytes| bytes.first().copied()).is_some_and(|first| first & 1 == 1)
}

impl LoginItem for RunKey {
    fn enabled(&self) -> Result<bool, Code> {
        Ok(registry::read_text(registry::USER, RUN, self.0).is_some() && !turned_off(registry::read_bytes(APPROVED, self.0)))
    }

    fn set(&self, on: bool) -> Result<(), Code> {
        let changed = if on {
            let program = std::env::current_exe().map_err(|_| "loginLaunchSaveFailed")?;
            let program = program.to_str().ok_or("loginLaunchSaveFailed")?;
            // The person turns it on here, so an older "off" of Task Manager no longer stands.
            registry::write_text(RUN, self.0, &format!("\"{program}\" {AT_LOGIN}")).and_then(|()| registry::delete(APPROVED, self.0))
        } else {
            registry::delete(RUN, self.0).and_then(|()| registry::delete(APPROVED, self.0))
        };
        changed.map_err(|_| "loginLaunchSaveFailed")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_starts_at_login_only_while_it_is_on() {
        let item = RunKey("com.rendis.lazyworker.test-login");
        item.set(false).unwrap();
        assert_eq!(item.enabled(), Ok(false));
        item.set(true).unwrap();
        assert_eq!(item.enabled(), Ok(true));
        let command = registry::read_text(registry::USER, RUN, item.0).unwrap();
        assert!(command.to_str().unwrap().starts_with('"') && command.to_str().unwrap().ends_with(".exe\" --at-login"));
        item.set(false).unwrap();
        assert_eq!(item.enabled(), Ok(false));
    }

    #[test]
    fn an_entry_that_the_person_turned_off_is_off() {
        assert!(turned_off(Some(vec![3, 0, 0, 0])));
        assert!(!turned_off(Some(vec![2, 0, 0, 0])));
        assert!(!turned_off(None));
    }
}
