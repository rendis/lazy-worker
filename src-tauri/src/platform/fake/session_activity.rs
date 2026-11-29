use crate::platform;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// A session whose lock and idle time the test sets.
#[derive(Default)]
pub struct SessionActivity {
    pub locked: AtomicBool,
    pub idle: AtomicU64,
}

impl platform::SessionActivity for SessionActivity {
    fn screen_locked(&self) -> bool {
        self.locked.load(Ordering::SeqCst)
    }

    fn idle_seconds(&self) -> u64 {
        self.idle.load(Ordering::SeqCst)
    }
}
