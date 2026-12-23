use crate::platform::{self, Code, RemoteLoginFacts};
use std::sync::Mutex;

/// A server that `enable` turns on.
#[derive(Default)]
pub struct SshServer {
    pub facts: Mutex<RemoteLoginFacts>,
}

impl platform::SshServer for SshServer {
    fn status(&self) -> RemoteLoginFacts {
        *self.facts.lock().unwrap()
    }

    fn enable(&self) -> Result<(), Code> {
        *self.facts.lock().unwrap() = RemoteLoginFacts {
            on: true,
            password_login: Some(false),
            user_allowed: Some(true),
            managed: true,
            managed_current: true,
            settings_accepted: true,
        };
        Ok(())
    }

    fn disable(&self) -> Result<(), Code> {
        self.facts.lock().unwrap().on = false;
        Ok(())
    }

    fn names_accepted_key(&self) -> bool {
        self.facts.lock().unwrap().managed_current
    }
}
