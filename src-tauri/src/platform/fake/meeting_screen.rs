use super::Calls;
use crate::platform::{
    meeting_screen::{Command, MeetingScreen as Intent, Message, ScreenModels, ScreenSession},
    Code,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

/// A window that a test plays: the messages of a session in order. Every command the domain sends is kept.
pub struct MeetingScreen {
    script: Mutex<Option<VecDeque<Message>>>,
    pub commands: Arc<Calls<Command>>,
}

impl Default for MeetingScreen {
    fn default() -> Self {
        Self::scripted(Vec::new())
    }
}

impl MeetingScreen {
    pub fn scripted(messages: Vec<Message>) -> Self {
        Self { script: Mutex::new(Some(messages.into())), commands: Arc::default() }
    }
}

impl Intent for MeetingScreen {
    fn open(&self, _: Option<ScreenModels>) -> Result<Box<dyn ScreenSession>, Code> {
        let script = self.script.lock().unwrap().take().ok_or("meetingScreenFailed")?;
        Ok(Box::new(Session { script: Mutex::new(script), commands: self.commands.clone() }))
    }
}

struct Session {
    script: Mutex<VecDeque<Message>>,
    commands: Arc<Calls<Command>>,
}

impl ScreenSession for Session {
    fn send(&self, command: Command) -> Result<(), Code> {
        self.commands.push(command);
        Ok(())
    }

    fn receive(&self, wait: Duration) -> Option<Message> {
        let next = self.script.lock().unwrap().pop_front();
        if next.is_none() {
            std::thread::sleep(wait.min(Duration::from_millis(5)));
        }
        next
    }
}
