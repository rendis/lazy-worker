use super::Calls;
use crate::platform::{self, Code, ScreenState};
use std::sync::Mutex;

/// A service that `enable` turns on. Records each viewer it would open.
#[derive(Default)]
pub struct ScreenSharing {
    pub state: Mutex<ScreenState>,
    pub viewed: Calls<(String, u16)>,
}

impl platform::ScreenSharing for ScreenSharing {
    fn status(&self) -> ScreenState {
        *self.state.lock().unwrap()
    }

    fn enable(&self) -> Result<ScreenState, Code> {
        let mut state = self.state.lock().unwrap();
        state.on = true;
        Ok(*state)
    }

    fn open_viewer(&self, host: &str, port: u16) -> Result<(), Code> {
        self.viewed.push((host.to_owned(), port));
        Ok(())
    }
}
