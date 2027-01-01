//! The Windows adapter of `MeetingAudio`, through WASAPI. A session is one thread: it looks once a second at which
//! programs use audio, and while it records it reads the streams fifty times a second.
//!
//! The microphone is one stream. The meeting is one for each of its programs (`ears`), which the mixer makes one
//! channel. They start at the first process of the program, so what it opens later is heard without a new stream.

mod ears;
mod mixer;
mod programs;

use super::registry;
use crate::platform::{echo::EchoCanceller, AudioSession, Channel, Code, Command, Event, MeetingAudio, Message, MicrophoneAccess, Source};
use ears::{now_ns, Ear};
use mixer::Mixer;
use programs::{Eyes, Scene};
use std::{
    collections::{hash_map::Entry, BTreeSet, HashMap},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::E_ACCESSDENIED,
    System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

const FAILED: Code = "meetingAudioFailed";
const NO_MICROPHONE: Code = "meetingsMicrophoneUnavailable";
const DENIED: Code = "meetingsMicrophoneDenied";
const INPUT_GONE: Code = "meetingVoiceInputGone";
/// Audio that waits for the app to read it, in samples (4 MiB). A slow reader loses audio, never memory.
const MAX_QUEUED: usize = 1 << 20;
const LOOK: Duration = Duration::from_secs(1);
const READ: Duration = Duration::from_millis(20);
/// How long the meeting waits for its programs before it goes out, so that they sound at their moments.
const LATE_NS: u64 = 100_000_000;
/// Where Windows keeps who may use the microphone, for every program and for the ones outside the store.
const CONSENT: [&str; 2] = [
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone",
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged",
];

pub fn adapter() -> Arc<dyn MeetingAudio> {
    Arc::new(Desktop)
}

struct Desktop;

impl MeetingAudio for Desktop {
    /// Windows never asks for a program outside the store: the switches of the Settings app say it.
    fn microphone_access(&self) -> MicrophoneAccess {
        let denied = [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER].into_iter().any(|root| CONSENT.iter().any(|key| registry::read_text(root, key, "Value").is_some_and(|value| value == "Deny")));
        if denied { MicrophoneAccess::Denied } else { MicrophoneAccess::Allowed }
    }

    fn open(&self) -> Result<Box<dyn AudioSession>, Code> {
        let (outbox, inbox) = Outbox::new();
        let (commands, received) = mpsc::channel();
        let (opened, answer) = mpsc::channel();
        let queued = outbox.queued.clone();
        let runner = thread::Builder::new()
            .name("meeting-audio".into())
            .spawn(move || {
                let com = Com::start();
                if let Ok(eyes) = Eyes::new(std::process::id()) {
                    let _ = opened.send(());
                    outbox.event(Event::Ready);
                    Live { eyes, outbox: outbox.clone(), scene: Scene::default(), told: Told::default(), capture: None }.run(&received);
                }
                drop(com);
                // Without an answer yet, `opened` closes and `open` fails.
                drop(opened);
                outbox.send(Message::Ended);
            })
            .map_err(|_| FAILED)?;
        let session = Session { commands: Some(commands), inbox: Mutex::new(inbox), queued, runner: Some(runner) };
        answer.recv().map_err(|_| FAILED)?;
        Ok(Box::new(session))
    }

    fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, Code> {
        Ok(Box::new(super::echo::Aec3::new()))
    }
}

/// COM in this thread, for as long as the value lives.
struct Com(bool);

impl Com {
    fn start() -> Self {
        // SAFETY: the thread is new, and what it starts here ends with the value.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: it pairs with the call that answered yes.
            unsafe { CoUninitialize() };
        }
    }
}

struct Session {
    /// The thread ends when this goes.
    commands: Option<mpsc::Sender<Command>>,
    inbox: Mutex<mpsc::Receiver<Message>>,
    queued: Arc<AtomicUsize>,
    runner: Option<thread::JoinHandle<()>>,
}

impl AudioSession for Session {
    fn send(&self, command: Command) -> Result<(), Code> {
        self.commands.as_ref().ok_or(FAILED)?.send(command).map_err(|_| FAILED)
    }

    fn receive(&self, wait: Duration) -> Option<Message> {
        let message = self.inbox.lock().unwrap().recv_timeout(wait).ok()?;
        if let Message::Audio { samples, .. } = &message {
            self.queued.fetch_sub(samples.len(), Ordering::Relaxed);
        }
        Some(message)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.commands = None;
        if let Some(runner) = self.runner.take() {
            let _ = runner.join();
        }
    }
}

/// The way to the app. Events always go; audio is dropped when the app does not keep up.
#[derive(Clone)]
struct Outbox {
    messages: mpsc::Sender<Message>,
    queued: Arc<AtomicUsize>,
}

impl Outbox {
    fn new() -> (Self, mpsc::Receiver<Message>) {
        let (messages, inbox) = mpsc::channel();
        (Self { messages, queued: Arc::default() }, inbox)
    }

    fn send(&self, message: Message) {
        if let Message::Audio { samples, .. } = &message {
            if self.queued.load(Ordering::Relaxed) > MAX_QUEUED {
                return;
            }
            self.queued.fetch_add(samples.len(), Ordering::Relaxed);
        }
        let _ = self.messages.send(message);
    }

    fn event(&self, event: Event) {
        self.send(Message::Event(event));
    }
}

/// What the app was told last, so that it hears each thing once.
#[derive(Default)]
struct Told {
    processes: Option<Vec<crate::platform::AudioProcess>>,
    inputs: Option<Vec<crate::platform::InputDevice>>,
    route: Option<crate::platform::Route>,
    input: Option<(String, bool)>,
}

struct Live {
    eyes: Eyes,
    outbox: Outbox,
    scene: Scene,
    told: Told,
    capture: Option<Capture>,
}

struct Capture {
    source: Source,
    microphone: Hearing,
    /// None when only the microphone is recorded.
    meeting: Option<Meeting>,
}

/// The microphone: the stream, and the input it comes from.
#[derive(Default)]
struct Hearing {
    ear: Option<(String, Ear)>,
    /// It was heard before, so the next stream starts it again.
    heard: bool,
    /// It cannot be heard now, and the app knows.
    failed: bool,
}

struct Meeting {
    mixer: Mixer,
    /// Everything but this program.
    rest: Option<Ear>,
    programs: HashMap<u32, Ear>,
    failed: bool,
}

/// The number of the stream of everything else in the mixer. No process of Windows has it.
const REST: u32 = 0;

impl Live {
    fn run(&mut self, commands: &mpsc::Receiver<Command>) {
        self.look();
        let mut looked = Instant::now();
        loop {
            let wait = if self.capture.is_some() { READ } else { LOOK.saturating_sub(looked.elapsed()) };
            match commands.recv_timeout(wait) {
                Ok(command) => self.command(command),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.read();
            if looked.elapsed() >= LOOK {
                self.look();
                looked = Instant::now();
            }
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Capture(source) => {
                self.told.input = None;
                let meeting = (!matches!(source, Source::Microphone(_))).then(|| Meeting { mixer: Mixer::new(now_ns()), rest: None, programs: HashMap::new(), failed: false });
                self.capture = Some(Capture { source, microphone: Hearing::default(), meeting });
                self.look();
                self.outbox.event(Event::Started);
            }
            Command::Stop => self.capture = None,
            // Windows lets a program hear what the others play without a permission.
            Command::Ask => self.outbox.event(Event::Started),
        }
    }

    /// Tells the app what changed, and opens the streams that are needed now.
    fn look(&mut self) {
        fn changed<T: PartialEq + Clone>(told: &mut Option<T>, now: &T) -> bool {
            let new = told.as_ref() != Some(now);
            if new {
                *told = Some(now.clone());
            }
            new
        }
        self.scene = self.eyes.look();
        let processes = self.scene.processes();
        if changed(&mut self.told.processes, &processes) {
            self.outbox.event(Event::Processes(processes));
        }
        if changed(&mut self.told.inputs, &self.scene.inputs) {
            self.outbox.event(Event::Inputs(self.scene.inputs.clone()));
        }
        let route = self.scene.route(self.capture.as_ref().map_or(&[], |capture| programs_of(&capture.source)));
        if changed(&mut self.told.route, &route) {
            self.outbox.event(Event::Route(route));
        }

        let Some(capture) = &mut self.capture else { return };
        if let Some(meeting) = &mut capture.meeting {
            if let Err(error) = meeting.open(&capture.source, &self.scene) {
                if !std::mem::replace(&mut meeting.failed, true) {
                    eprintln!("lazy-worker: Windows does not give what a program plays: {error}");
                    self.outbox.event(Event::Failed(Channel::Meeting, FAILED));
                }
            } else {
                meeting.failed = false;
            }
        }
        let default = self.scene.default_input.as_deref();
        let input = match &capture.source {
            // A chosen input that is gone is not replaced by another one: the app says so and the person picks again.
            Source::Microphone(Some(chosen)) => Some(chosen.as_str()),
            Source::Apps(apps) => self.scene.input_of(apps).or(default),
            Source::Everything | Source::Microphone(None) => default,
        };
        let input = input.and_then(|id| self.scene.input(id));
        let microphone = &mut capture.microphone;
        if input.is_some_and(|input| microphone.ear.as_ref().is_some_and(|(id, _)| *id == input.id)) {
            return;
        }
        microphone.ear = None;
        let opened = match input {
            Some(input) => self.eyes.device(&input.id).and_then(|device| Ear::input(&device)).map(|ear| (input, ear)).map_err(|error| if error.code() == E_ACCESSDENIED { DENIED } else { NO_MICROPHONE }),
            None => Err(if matches!(capture.source, Source::Microphone(Some(_))) { INPUT_GONE } else { NO_MICROPHONE }),
        };
        match opened {
            Ok((input, ear)) => {
                microphone.ear = Some((input.id.clone(), ear));
                microphone.failed = false;
                if std::mem::replace(&mut microphone.heard, true) {
                    self.outbox.event(Event::Rebuilt(Channel::Microphone));
                }
                let said = (input.name.clone(), default != Some(input.id.as_str()));
                if changed(&mut self.told.input, &said) {
                    self.outbox.event(Event::Input { name: said.0, followed: said.1 });
                }
            }
            Err(code) if !microphone.failed => {
                microphone.failed = true;
                self.told.input = None;
                self.outbox.event(Event::Failed(Channel::Microphone, code));
            }
            Err(_) => {}
        }
    }

    /// Sends what came since the last time. A stream that ended opens again at the next look.
    fn read(&mut self) {
        let Some(capture) = &mut self.capture else { return };
        let outbox = &self.outbox;
        if let Some((_, ear)) = &capture.microphone.ear {
            if ear.read(|at_ns, samples| outbox.send(Message::Audio { channel: Channel::Microphone, at_ns, samples })).is_err() {
                capture.microphone.ear = None;
            }
        }
        if let Some(meeting) = &mut capture.meeting {
            if let Some((at_ns, samples)) = meeting.read() {
                outbox.send(Message::Audio { channel: Channel::Meeting, at_ns, samples });
            }
        }
    }
}

/// The programs of the meeting, when they are known.
fn programs_of(source: &Source) -> &[String] {
    match source {
        Source::Apps(apps) => apps,
        _ => &[],
    }
}

impl Meeting {
    /// Opens the streams that are missing. One stays until its program ends, also while it is quiet.
    fn open(&mut self, source: &Source, scene: &Scene) -> windows::core::Result<()> {
        let wanted = match source {
            Source::Apps(apps) => scene.firsts(apps),
            Source::Everything => {
                if self.rest.is_none() {
                    self.rest = Some(Ear::all_but(std::process::id())?);
                }
                scene.started_here()
            }
            Source::Microphone(_) => BTreeSet::new(),
        };
        for first in wanted {
            if let Entry::Vacant(missing) = self.programs.entry(first) {
                missing.insert(Ear::program(first)?);
            }
        }
        Ok(())
    }

    fn read(&mut self) -> Option<(u64, Vec<f32>)> {
        let mixer = &mut self.mixer;
        if let Some(rest) = &self.rest {
            if rest.read(|at, samples| mixer.add(REST, at, &samples)).is_err() {
                mixer.end(REST);
                self.rest = None;
            }
        }
        self.programs.retain(|first, ear| {
            let there = ear.read(|at, samples| mixer.add(*first, at, &samples)).is_ok();
            if !there {
                mixer.end(*first);
            }
            there
        });
        mixer.take(now_ns().saturating_sub(LATE_NS))
    }
}

#[cfg(test)]
mod tests;
