use crate::platform::{
    self,
    meeting_window::{Look, Native},
    Code,
};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A system whose material the test sets. It counts the windows it dressed.
pub struct FloatingWindow {
    pub look: Look,
    pub dressed: AtomicUsize,
    /// Each call to show (`true`) or hide (`false`).
    pub restored: AtomicUsize,
    pub shown: std::sync::Mutex<Vec<bool>>,
}

impl Default for FloatingWindow {
    fn default() -> Self {
        Self { look: Look::Glass, dressed: AtomicUsize::new(0), restored: AtomicUsize::new(0), shown: Default::default() }
    }
}

impl platform::FloatingWindow for FloatingWindow {
    fn float(&self, _: Native) -> Result<Look, Code> {
        self.dressed.fetch_add(1, Ordering::SeqCst);
        Ok(self.look)
    }

    fn present(&self, _: Native, visible: bool) -> Result<(), Code> {
        self.shown.lock().unwrap().push(visible);
        Ok(())
    }

    fn restore(&self, _: Native) -> Result<(), Code> {
        self.restored.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}
