use crate::platform::{self, Crash};
use std::sync::Mutex;

/// Gives the crashes that a test puts in it.
#[derive(Default)]
pub struct CrashReports(pub Mutex<Vec<Crash>>);

impl platform::CrashReports for CrashReports {
    fn since(&self, at: u64) -> Vec<Crash> {
        self.0.lock().unwrap().iter().filter(|crash| crash.at >= at).cloned().collect()
    }
}
