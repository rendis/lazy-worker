use crate::platform::{
    self,
    screen_cover::{Cover, Report, Watching},
    Code,
};
use std::sync::{Arc, Mutex};

/// A signal that the test sends by hand. `send(None)` ends the watch, as a helper that stops would.
#[derive(Default)]
pub struct ScreenCover {
    report: Arc<Mutex<Option<Report>>>,
}

impl ScreenCover {
    pub fn send(&self, cover: Option<Cover>) {
        if let Some(report) = self.report.lock().unwrap().as_mut() {
            report(cover);
        }
    }

    pub fn watching(&self) -> bool {
        self.report.lock().unwrap().is_some()
    }
}

struct Guard(Arc<Mutex<Option<Report>>>);

impl Watching for Guard {}

impl Drop for Guard {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = None;
    }
}

impl platform::ScreenCover for ScreenCover {
    fn watch(&self, report: Report) -> Result<Box<dyn Watching>, Code> {
        *self.report.lock().unwrap() = Some(report);
        Ok(Box::new(Guard(self.report.clone())))
    }
}
