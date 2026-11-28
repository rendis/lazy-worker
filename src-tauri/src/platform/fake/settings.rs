use super::Calls;
use crate::platform::{self, Code, Pane};

/// Records each pane it would open.
#[derive(Default)]
pub struct SystemSettings {
    pub opened: Calls<Pane>,
}

impl platform::SystemSettings for SystemSettings {
    fn open(&self, pane: Pane) -> Result<(), Code> {
        self.opened.push(pane);
        Ok(())
    }
}
