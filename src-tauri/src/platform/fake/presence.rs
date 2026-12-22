use super::Calls;
use crate::platform::{self, Code, InputPermission, KeepAwake, PresenceSession};

/// Records each session. A session runs until it is dropped.
#[derive(Default)]
pub struct Presence {
    pub started: Calls<KeepAwake>,
}

struct Session;

impl PresenceSession for Session {
    fn running(&mut self) -> bool {
        true
    }
}

impl platform::Presence for Presence {
    fn supported(&self) -> bool {
        true
    }

    fn permission(&self) -> InputPermission {
        InputPermission::Granted
    }

    fn request_permission(&self) -> Result<(), Code> {
        Ok(())
    }

    fn start(&self, awake: &KeepAwake) -> Result<Box<dyn PresenceSession>, Code> {
        self.started.push(*awake);
        Ok(Box::new(Session))
    }
}
