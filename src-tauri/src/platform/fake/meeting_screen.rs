use super::Calls;
use crate::platform::{
    meeting_screen::{Command, Event, MeetingScreen as Intent, Message, ScreenModels, ScreenSession},
    Code,
};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

/// A window that a test plays: the messages of a session in order. Every command the domain sends is kept. As the real
/// adapter, it answers the face gate only once it was asked: a `Faces` of a frame waits for its `Screen`.
pub struct MeetingScreen {
    /// The messages of each session, in the order in which they open.
    scripts: Mutex<VecDeque<VecDeque<Message>>>,
    pub commands: Arc<Calls<Command>>,
    /// As a system where the person chooses the window, once a test says so.
    pub asks: AtomicBool,
    /// How many times the choice was forgotten.
    pub forgotten: Calls<()>,
}

impl Default for MeetingScreen {
    fn default() -> Self {
        Self::scripted(Vec::new())
    }
}

impl MeetingScreen {
    pub fn scripted(messages: Vec<Message>) -> Self {
        Self { scripts: Mutex::new([messages.into()].into()), commands: Arc::default(), asks: AtomicBool::new(false), forgotten: Calls::default() }
    }

    /// One more session after the ones that wait.
    pub fn then(&self, messages: Vec<Message>) {
        self.scripts.lock().unwrap().push_back(messages.into());
    }
}

impl Intent for MeetingScreen {
    fn open(&self, _: Option<ScreenModels>) -> Result<Box<dyn ScreenSession>, Code> {
        let script = self.scripts.lock().unwrap().pop_front().ok_or("meetingScreenFailed")?;
        Ok(Box::new(Session { script: Mutex::new(script), commands: self.commands.clone() }))
    }

    fn asks_for_window(&self) -> bool {
        self.asks.load(Ordering::SeqCst)
    }

    fn forget_window(&self) {
        self.forgotten.push(());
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
        let next = {
            let mut script = self.script.lock().unwrap();
            let asked = |frame: u64| self.commands.all().iter().any(|command| matches!(command, Command::Screen { frame: asked, .. } if *asked == frame));
            match script.front() {
                Some(Message::Event(Event::Faces { frame, .. })) if !asked(*frame) => None,
                _ => script.pop_front(),
            }
        };
        if next.is_none() {
            std::thread::sleep(wait.min(Duration::from_millis(5)));
        }
        next
    }
}
