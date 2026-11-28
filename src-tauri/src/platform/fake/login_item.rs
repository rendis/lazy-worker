use crate::platform::{self, Code};
use std::sync::atomic::{AtomicBool, Ordering};

/// A login item in memory.
#[derive(Default)]
pub struct LoginItem(pub AtomicBool);

impl platform::LoginItem for LoginItem {
    fn enabled(&self) -> Result<bool, Code> {
        Ok(self.0.load(Ordering::SeqCst))
    }

    fn set(&self, on: bool) -> Result<(), Code> {
        self.0.store(on, Ordering::SeqCst);
        Ok(())
    }
}
