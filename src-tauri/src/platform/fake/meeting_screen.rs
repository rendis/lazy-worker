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
/// adapter, it answers only once it was asked: a `Glance` of a frame waits for its `Analyze`, each one, and a `Faces` for its `Screen`.
pub struct MeetingScreen {
    /// One script for each session, in order.
    scripts: Mutex<VecDeque<VecDeque<Message>>>,
    /// The script of the session that runs, so that a test can add to it.
    playing: Arc<Mutex<VecDeque<Message>>>,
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
        Self { scripts: Mutex::new(VecDeque::from([messages.into()])), playing: Arc::default(), commands: Arc::default(), asks: AtomicBool::new(false), forgotten: Calls::default() }
    }

    /// More messages for the session that runs.
    pub fn feed(&self, messages: Vec<Message>) {
        self.playing.lock().unwrap().extend(messages);
    }

    /// What the next session plays.
    pub fn then(&self, messages: Vec<Message>) {
        self.scripts.lock().unwrap().push_back(messages.into());
    }
}

impl Intent for MeetingScreen {
    fn open(&self, _: Option<ScreenModels>) -> Result<Box<dyn ScreenSession>, Code> {
        let script = self.scripts.lock().unwrap().pop_front().ok_or("meetingScreenFailed")?;
        *self.playing.lock().unwrap() = script;
        Ok(Box::new(Session { script: self.playing.clone(), glances: Mutex::default(), commands: self.commands.clone() }))
    }

    fn asks_for_window(&self) -> bool {
        self.asks.load(Ordering::SeqCst)
    }

    fn forget_window(&self) {
        self.forgotten.push(());
    }
}

struct Session {
    script: Arc<Mutex<VecDeque<Message>>>,
    /// The frames whose glance was given, one entry for each time.
    glances: Mutex<Vec<u64>>,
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
            let mut glances = self.glances.lock().unwrap();
            let looks = |frame: u64| self.commands.all().iter().filter(|command| matches!(command, Command::Analyze { frame: asked } if *asked == frame)).count();
            match script.front() {
                Some(Message::Glance(glance)) => {
                    let frame = glance.frame;
                    if looks(frame) > glances.iter().filter(|given| **given == frame).count() {
                        glances.push(frame);
                        script.pop_front()
                    } else {
                        None
                    }
                }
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
