use super::Calls;
use crate::platform::{self, Code, ScreenHost, ScreenState};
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

    fn enable(&self) -> Result<(), Code> {
        self.state.lock().unwrap().on = true;
        Ok(())
    }

    fn host(&self) -> Result<ScreenHost, Code> {
        Err("screenOff")
    }

    fn open_viewer(&self, seen: &platform::SeenScreen<'_>) -> Result<(), Code> {
        self.viewed.push((seen.user.to_owned(), seen.port));
        Ok(())
    }
}
