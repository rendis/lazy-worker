//! Shared screens and speaker names (stage S7): what a recording takes from the meeting window.
//!
//! While a meeting is recorded (and not paused), one thread watches the window of the meeting program through the
//! platform (`MeetingScreen`):
//! - **Pictures** (setting "Pantallas compartidas"): the platform sends a small picture of each frame, `change` hashes it
//!   (a perceptual hash), and only a window that changed is shown to the engine of shared screens (`Command::Analyze` gives
//!   the frame with the faces it found covered, at most 512 pixels wide; `look` asks the engine on a thread of its own).
//!   `rule` takes its answer as untrusted data: shared content, no people, a box inside the window. The platform then
//!   looks for faces in that cut (`Command::Screen`, the gate: a face, a doubtful score or no answer drops the frame),
//!   `change` says whether the cut is a new picture, and only then the platform cuts the area out of the frame it holds.
//!   The cut becomes a WebP picture sealed in the vault. A frame that is dropped is gone: it is never cut, encoded or
//!   written.
//! - **Names** (setting "Proponer nombres de voces", Zoom and Meet): every few seconds the window is read once, the
//!   name on the tile that the program marks is a sighting for `naming`, and the frame is gone at once.
//!
//! The kept pictures never go to the AI engine (only the covered glance does), and nothing here reaches a log, a title or a
//! notification. The system's
//! permission to read other programs' windows is asked when the watch starts, which only happens while the person
//! records with a setting on.
//!
//! The thread owns its session. It opens one when a recording that may show a screen runs, and ends it when the
//! recording stops or pauses, or when both settings are off.

pub mod change;
pub mod look;
pub mod picture;
pub mod protocol;
pub mod reading;
pub mod rule;

use super::{
    diagnostics,
    naming::Naming,
    recorder::{Recorder, Watching},
    settings::Settings,
    vault::{PictureInfo, Vault},
};
use crate::platform::{
    meeting_screen::{Analysis, Command, Event as ScreenEvent, Layout, Look, MeetingScreen, Message, Picture, Rect, ScreenModels, ScreenSession, Thumb},
    Code,
};
use change::{Fingerprint, Fingerprinter, Kept, Verdict};
use serde::Serialize;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, Sender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// How long the thread waits for the window before it looks at the recording again.
const TICK: Duration = Duration::from_millis(500);
/// The window is read for a name this often while a voice waits for one. p8 took a frame every 8 s inside a turn; this is
/// more often so that short turns vote too, and it stops once every voice is named.
pub const READ_EVERY: Duration = Duration::from_secs(4);
/// A helper that could not start is tried again after this.
const RETRY: Duration = Duration::from_secs(30);
/// The longest wait between two tries after a helper that keeps failing.
const RETRY_MAX: Duration = Duration::from_secs(300);

/// The wait before the next try after `failures` in a row for one recording: it doubles from `RETRY` up to `RETRY_MAX`,
/// so a helper that ends again and again is not started every half minute for the whole call.
fn retry_after(failures: u32) -> Duration {
    RETRY.saturating_mul(1u32 << failures.saturating_sub(1).min(4)).min(RETRY_MAX)
}
/// A cut that the platform never answers (no picture and no `Dropped`) frees the way for the next one after this.
const KEEP_WAIT: Duration = Duration::from_secs(5);
/// The least time between two analyses of the window: a model takes seconds, and a window that keeps changing is not
/// worth a call for each change. The newest frame waits for the time.
pub const ANALYZE_EVERY: Duration = Duration::from_secs(3);
/// The model and the face gate may take a while (the first call loads the model).
const ANALYZE_WAIT: Duration = Duration::from_secs(90);
/// A reading that was asked for and never came back is forgotten after this, so the next one is stamped right.
const READ_WAIT: Duration = Duration::from_secs(15);

/// The message key of a missing permission to read windows.
pub const DENIED: Code = "meetingsScreenDenied";
/// The person chose no window for this recording, or the one they chose closed.
pub const NOT_CHOSEN: Code = "meetingsScreenNotChosen";
/// The models of the pictures are not on this device (the store says `meetingsModelsMissing`): the person downloads them in the settings.
pub const MODELS_MISSING: Code = "meetingsScreenModelsMissing";
/// No engine of shared screens is chosen, so no frame can be judged.
pub const NO_ENGINE: Code = "meetingsSlidesNoEngine";
const MODELS_MISSING_FILES: Code = super::models::MISSING;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    /// A picture of shared content was kept. The view loads it through the picture scheme.
    Picture { meeting: String, picture: PictureInfo },
    /// What the watcher does now, for the status line of the live view. It carries no content.
    Screen { meeting: String, status: Status },
}

/// What the watcher of the meeting window does, in words the live view can say. Names of programs only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    /// No recording, or none that a window could belong to.
    #[default]
    Idle,
    /// "Pantallas compartidas" and "Proponer nombres" are both off in Settings.
    Off,
    /// The recording is paused, so nothing is watched.
    Paused,
    /// The recording follows no program that has a window to read.
    Unwatched,
    /// Looking for the window of the call.
    Searching,
    /// The window of this program is followed (`zoom`, `meet`, `teams`, or none when its layout is not known).
    Following { app: Option<&'static str> },
    /// The system's Screen Recording permission is missing, so the window cannot be read.
    Denied,
    /// The watcher could not start or stopped, and tries again.
    Failed,
}

/// A fixed word for a status, for the dev-only diagnostics.
fn status_word(status: &Status) -> &'static str {
    match status {
        Status::Idle => "idle",
        Status::Off => "off",
        Status::Paused => "paused",
        Status::Unwatched => "unwatched",
        Status::Searching => "searching",
        Status::Following { .. } => "following",
        Status::Denied => "denied",
        Status::Failed => "failed",
    }
}

type Events = Arc<dyn Fn(Event) + Send + Sync>;
type Reading = Arc<dyn Fn() -> Settings + Send + Sync>;
type Warn = Arc<dyn Fn(Code) + Send + Sync>;
/// Whether frames are taken: the setting is on and an engine is chosen to judge them.
fn pictures(settings: &Settings) -> bool {
    settings.shared_screens && settings.slides.engine != super::settings::Engine::Unset
}

/// Opens the model files of the pictures, or says which are missing. `Ok(None)` for no models at all (tests).
type Models = Arc<dyn Fn() -> Result<Option<ScreenModels>, Code> + Send + Sync>;
/// The engine's answer about a frame, or why there is none.
pub type Seen = Result<Option<Analysis>, Code>;
/// The engine's answer about a frame, as its thread sends it back.
type Answer = (u64, Seen);
/// Asks the engine of shared screens about a frame of a meeting (`look::ask`, with what the call used kept in the meeting),
/// and gives the answer to the reply. The app asks on a thread of its own, so the window is still followed while the engine
/// thinks; a reply that never comes frees the way after `ANALYZE_WAIT`.
pub type Eyes = Arc<dyn Fn(String, Picture, Box<dyn FnOnce(Seen) + Send>) + Send + Sync>;

pub struct Screens {
    screen: Arc<dyn MeetingScreen>,
    recorder: Arc<Recorder>,
    vault: Arc<Vault>,
    naming: Arc<Naming>,
    settings: Mutex<Reading>,
    events: Mutex<Events>,
    warn: Mutex<Warn>,
    models: Mutex<Models>,
    eyes: Mutex<Option<Eyes>>,
    status: Mutex<(String, Status)>,
    /// The person wants to choose another window (`choose_window`).
    choose: AtomicBool,
    analyze_every: Mutex<Duration>,
}

/// A frame that waits for the model or for the face gate.
struct Pending {
    thumb: Thumb,
    /// The shared area, once the model gave it.
    area: Option<Rect>,
    at_ms: u64,
    since: Instant,
}

/// What the thread holds for the recording it follows.
struct Following {
    /// The recording and the settings that this session was opened for.
    key: (String, bool, bool),
    meeting: String,
    session: Box<dyn ScreenSession>,
    pictures: bool,
    names: bool,
    layout: Option<Layout>,
    next_picture: u64,
    /// The frame that was asked for, the clock at that moment, and the time of the ask.
    keeping: Option<(u64, u64, Instant)>,
    /// What changed lately: the hasher, the newest frame that waits for the next analysis, the hash of the last window
    /// that was analyzed, and when.
    hasher: Fingerprinter,
    latest: Option<Thumb>,
    analyzed: Option<Fingerprint>,
    analyzed_at: Instant,
    /// The frame in analysis or at the face gate.
    pending: Option<Pending>,
    /// The engine's answers, from the thread that asked it: the frame, and the answer or why there is none.
    answers: (Sender<Answer>, Receiver<Answer>),
    /// The engine failed once for this recording and the person was told.
    told_eyes: bool,
    /// The pictures kept lately, the hash of the one in flight, and the older ones that it replaces.
    kept: Kept,
    in_flight: Option<(Fingerprint, Vec<usize>)>,
    /// The meeting clock and the time at which the reading in flight was asked: the sighting is of that moment, not of the
    /// moment the reading (a shot and a text pass) comes back.
    reading: Option<(u64, Instant)>,
    last_read: Instant,
    told_failed: bool,
    /// How many times the program's window was found and not found, and how many reads and frames were judged (diagnostics only).
    windows: (u32, u32),
    reads: u32,
}

impl Screens {
    /// Starts the thread that follows the recordings.
    pub fn start(screen: Arc<dyn MeetingScreen>, recorder: Arc<Recorder>, vault: Arc<Vault>, naming: Arc<Naming>) -> Arc<Self> {
        let this = Arc::new(Self {
            screen,
            recorder,
            vault,
            naming,
            settings: Mutex::new(Arc::new(Settings::default)),
            events: Mutex::new(Arc::new(|_| {})),
            warn: Mutex::new(Arc::new(|_| {})),
            models: Mutex::new(Arc::new(|| Ok(None))),
            eyes: Mutex::default(),
            status: Mutex::default(),
            choose: AtomicBool::new(false),
            analyze_every: Mutex::new(ANALYZE_EVERY),
        });
        let worker = this.clone();
        thread::Builder::new().name("meeting-screens".into()).spawn(move || worker.run()).ok();
        this
    }

    pub fn set_settings(&self, settings: Reading) {
        *self.settings.lock().unwrap() = settings;
    }

    /// The least time between two analyses (tests shorten it).
    #[cfg(test)]
    pub fn set_analyze_every(&self, every: Duration) {
        *self.analyze_every.lock().unwrap() = every;
    }

    pub fn set_events(&self, events: Events) {
        *self.events.lock().unwrap() = events;
    }

    /// Where the model files of the pictures come from. Without them (or when they are missing) no picture is ever kept.
    pub fn set_models(&self, models: Models) {
        *self.models.lock().unwrap() = models;
    }

    /// How a frame is shown to the engine of shared screens. Without it no frame is judged, so no picture is kept.
    pub fn set_eyes(&self, eyes: Eyes) {
        *self.eyes.lock().unwrap() = Some(eyes);
    }

    pub fn set_warning(&self, warn: Warn) {
        *self.warn.lock().unwrap() = warn;
    }

    /// Lets the person choose the window of the call again. `false` where the app finds it by itself.
    pub fn choose_window(&self) -> bool {
        let asks = self.screen.asks_for_window();
        self.choose.store(asks, Ordering::SeqCst);
        asks
    }

    fn settings(&self) -> Settings {
        (self.settings.lock().unwrap().clone())()
    }

    fn warn(&self, code: Code) {
        (self.warn.lock().unwrap().clone())(code);
    }

    /// What the watcher does now, for the live view when it opens. Later changes arrive as `Event::Screen`.
    pub fn status(&self, meeting: &str) -> Status {
        let held = self.status.lock().unwrap();
        if held.0 == meeting { held.1.clone() } else { Status::Idle }
    }

    /// Records the status and says it when it changed.
    fn publish(&self, meeting: &str, status: Status) {
        {
            let mut held = self.status.lock().unwrap();
            if held.0 == meeting && held.1 == status {
                return;
            }
            diagnostics::note(format_args!("screens status={}", status_word(&status)));
            *held = (meeting.to_owned(), status.clone());
        }
        (self.events.lock().unwrap().clone())(Event::Screen { meeting: meeting.to_owned(), status });
    }

    fn run(self: Arc<Self>) {
        let mut following: Option<Following> = None;
        // The recording that a session failed for, so a broken helper is not started again every half second, and the
        // person is told once.
        let mut failed: Option<(String, Instant)> = None;
        let mut failures = 0u32;
        let mut told_denied: Option<String> = None;
        // The recording that a chosen window belongs to.
        let mut chosen_for: Option<String> = None;
        loop {
            let settings = self.settings();
            let recording = self.recorder.recording().map(|recording| recording.id);
            let again = self.choose.swap(false, Ordering::SeqCst);
            if again || recording != chosen_for {
                (following, failed) = (None, None);
                self.screen.forget_window();
                if let Some(meeting) = recording.as_ref().filter(|_| again) {
                    self.publish(meeting, Status::Searching);
                }
                chosen_for = recording;
            }
            let want = self.recorder.watching().filter(|_| settings.shared_screens || settings.propose_names);
            let key = want.as_ref().map(|watch| (watch.id.clone(), pictures(&settings), settings.propose_names));
            // Another recording, a setting that changed, or none: the session ends here (its helper stops capturing).
            if following.as_ref().map(|current| &current.key) != key.as_ref() {
                following = None;
            }
            let Some(watch) = want else {
                // Nothing is watched: say why, for the recording that runs.
                if let Some(recording) = self.recorder.recording() {
                    let why = if !settings.shared_screens && !settings.propose_names {
                        Status::Off
                    } else if recording.paused {
                        Status::Paused
                    } else {
                        Status::Unwatched
                    };
                    self.publish(&recording.id, why);
                }
                thread::sleep(TICK);
                continue;
            };
            let Some(current) = following.as_mut() else {
                match failed.as_ref() {
                    Some((meeting, at)) if *meeting == watch.id && at.elapsed() < retry_after(failures) => thread::sleep(TICK),
                    _ => match self.follow(&watch, &settings) {
                        Ok(started) => {
                            // A refusal that the last session met stays said until a window is read.
                            if self.status(&watch.id) != Status::Denied {
                                self.publish(&watch.id, Status::Searching);
                            }
                            following = Some(started);
                        }
                        Err(code) => {
                            self.publish(&watch.id, Status::Failed);
                            if failed.as_ref().is_none_or(|(meeting, _)| *meeting != watch.id) {
                                self.warn(code);
                                failures = 0;
                            }
                            failures += 1;
                            failed = Some((watch.id.clone(), Instant::now()));
                        }
                    },
                }
                continue;
            };
            if let Some(message) = current.session.receive(TICK) {
                if matches!(message, Message::Ended) {
                    if self.status(&current.meeting) != Status::Denied {
                        self.publish(&current.meeting, Status::Failed);
                    }
                    failures = if failed.as_ref().is_some_and(|(meeting, _)| *meeting == current.meeting) { failures + 1 } else { 1 };
                    failed = Some((current.meeting.clone(), Instant::now()));
                    following = None;
                    continue;
                }
                if matches!(message, Message::Event(ScreenEvent::Denied)) {
                    // The helper cannot read windows. A grant may need a new process to take effect, so the session ends and the
                    // retry opens a new one; the person is told once.
                    self.publish(&current.meeting, Status::Denied);
                    if told_denied.as_deref() != Some(current.meeting.as_str()) {
                        self.warn(if self.screen.asks_for_window() { NOT_CHOSEN } else { DENIED });
                        told_denied = Some(current.meeting.clone());
                    }
                    failed = Some((current.meeting.clone(), Instant::now()));
                    following = None;
                    continue;
                }
                self.handle(current, message);
            }
            while let Ok((frame, answer)) = current.answers.1.try_recv() {
                let answer = answer.unwrap_or_else(|code| {
                    if !std::mem::replace(&mut current.told_eyes, true) {
                        self.warn(code);
                    }
                    None
                });
                self.analysis(current, frame, answer.as_ref());
            }
            self.advance(current);
            self.read_names(current);
        }
    }

    fn follow(&self, watch: &Watching, settings: &Settings) -> Result<Following, Code> {
        // Without an engine that looks at the frames, no frame is taken: told once, and the names still work. The models
        // only matter for pictures. A missing file is told once, and the session still serves the names.
        let pictures = pictures(settings);
        if settings.shared_screens && !pictures {
            self.warn(NO_ENGINE);
        }
        let models = if pictures {
            let opened = (self.models.lock().unwrap().clone())();
            match opened {
                Ok(models) => models,
                Err(code) => {
                    diagnostics::note(format_args!("screens models missing={}", code == MODELS_MISSING_FILES));
                    self.warn(if code == MODELS_MISSING_FILES { MODELS_MISSING } else { code });
                    None
                }
            }
        } else {
            None
        };
        let session = self.screen.open(models)?;
        session.send(Command::Watch { apps: watch.apps.clone(), browsers: watch.browsers.clone(), pictures })?;
        Ok(Following {
            key: (watch.id.clone(), pictures, settings.propose_names),
            meeting: watch.id.clone(),
            session,
            pictures,
            names: settings.propose_names,
            layout: None,
            next_picture: 1,
            keeping: None,
            hasher: Fingerprinter::default(),
            latest: None,
            analyzed: None,
            analyzed_at: Instant::now() - ANALYZE_EVERY,
            pending: None,
            answers: channel(),
            told_eyes: false,
            kept: Kept::default(),
            in_flight: None,
            reading: None,
            // The first reading waits a little: the window may not be there yet.
            last_read: Instant::now() - READ_EVERY + Duration::from_secs(1),
            told_failed: false,
            windows: (0, 0),
            reads: 0,
        })
    }

    /// The meeting clock now, for the thing that just arrived.
    fn clock(&self, meeting: &str) -> Option<u64> {
        self.recorder.watching().filter(|watch| watch.id == meeting).map(|watch| watch.at_ms)
    }

    fn handle(&self, current: &mut Following, message: Message) {
        match message {
            Message::Event(ScreenEvent::Window(layout)) => {
                current.windows.0 += 1;
                diagnostics::note(format_args!("screens window found={} not_found={} layout={layout:?}", current.windows.0, current.windows.1));
                current.layout = Some(layout);
                let app = match layout {
                    Layout::Zoom => Some("zoom"),
                    Layout::Meet => Some("meet"),
                    Layout::Teams => Some("teams"),
                    Layout::Other => None,
                };
                self.publish(&current.meeting, Status::Following { app });
            }
            Message::Event(ScreenEvent::NoWindow) => {
                current.windows.1 += 1;
                diagnostics::note(format_args!("screens window found={} not_found={}", current.windows.0, current.windows.1));
                current.layout = None;
                self.publish(&current.meeting, Status::Searching);
            }
            // The call window of the program: the recording ends with it (`Recorder::call_window`), and its name is the
            // meeting's title to propose.
            Message::Event(ScreenEvent::Call { open, title }) => {
                self.recorder.call_window(&current.meeting, open);
                if let Some(title) = title {
                    if self.vault.name_from_window(&current.meeting, &title).unwrap_or(false) {
                        self.recorder.host().changed();
                    }
                }
            }
            // `run` ends the session on a denial, so it never gets here.
            Message::Event(ScreenEvent::Denied) => {}
            Message::Event(ScreenEvent::Dropped(frame)) => {
                if current.keeping.is_some_and(|(asked, ..)| asked == frame) {
                    current.keeping = None;
                }
                // A frame that could not be shown to the engine frees the way for the next one.
                if current.pending.as_ref().is_some_and(|pending| pending.area.is_none() && pending.thumb.frame == frame) {
                    current.pending = None;
                }
            }
            Message::Glance(glance) => self.glance(current, glance),
            Message::Event(ScreenEvent::Faces { frame, scores }) => self.faces(current, frame, scores.as_deref()),
            Message::Frame(thumb) => {
                if current.pictures {
                    current.latest = Some(thumb);
                }
            }
            // Said once for the recording: a stream that keeps failing is tried again every few seconds.
            Message::Event(ScreenEvent::Failed(code)) => {
                if !std::mem::replace(&mut current.told_failed, true) {
                    self.warn(code);
                }
            }
            Message::Event(ScreenEvent::Ready) | Message::Ended => {}
            Message::Look(look) => self.look(current, look),
            Message::Picture(picture) => self.keep(current, picture),
        }
    }

    fn look(&self, current: &mut Following, look: Look) {
        // A reading for a name (frame 0) says nothing about pictures, and a frame for pictures says nothing about names.
        if look.frame == 0 {
            current.reads += 1;
            if look.layout == Layout::Teams {
                // How many speaker rings (the highlight) and tiles a read of the Teams window sighted, never a name.
                diagnostics::note(format_args!(
                    "screens teams read={} ring={} tiles={} faces={} texts={} named={}",
                    current.reads,
                    u8::from(look.highlight.is_some()),
                    look.tiles.len(),
                    look.faces.len(),
                    look.texts.len(),
                    u8::from(reading::highlighted_name(&look).is_some())
                ));
            }
            let asked = current.reading.take().map(|(at_ms, _)| at_ms);
            if let (true, Some(name), Some(at_ms)) = (current.names, reading::highlighted_name(&look), asked.or_else(|| self.clock(&current.meeting))) {
                self.naming.sighted(&current.meeting, at_ms, &name, match look.layout { Layout::Meet => "meet", Layout::Teams => "teams", _ => "zoom" });
            }
        }
    }

    /// Takes the newest frame when nothing is in analysis and the time is up: a window that changed is analyzed.
    fn advance(&self, current: &mut Following) {
        if current.keeping.is_some_and(|(.., since)| since.elapsed() >= KEEP_WAIT) {
            current.keeping = None;
        }
        if current.pending.as_ref().is_some_and(|pending| pending.since.elapsed() >= ANALYZE_WAIT) {
            current.pending = None;
        }
        if !current.pictures || current.pending.is_some() || current.keeping.is_some() || current.analyzed_at.elapsed() < *self.analyze_every.lock().unwrap() {
            return;
        }
        let Some(thumb) = current.latest.take() else { return };
        let Some(hash) = current.hasher.of(&thumb, None) else { return };
        if current.analyzed.as_ref().is_some_and(|last| hash.distance(last) < change::TRIGGER) {
            return;
        }
        let Some(at_ms) = self.clock(&current.meeting) else { return };
        if current.session.send(Command::Analyze { frame: thumb.frame }).is_ok() {
            current.analyzed = Some(hash);
            current.analyzed_at = Instant::now();
            current.pending = Some(Pending { thumb, area: None, at_ms, since: Instant::now() });
        }
    }

    /// The frame to show the engine came: the engine is asked, and its answer comes back through `answers`.
    fn glance(&self, current: &mut Following, glance: Picture) {
        if !current.pending.as_ref().is_some_and(|pending| pending.area.is_none() && pending.thumb.frame == glance.frame) {
            return;
        }
        let Some(eyes) = self.eyes.lock().unwrap().clone() else {
            current.pending = None;
            return;
        };
        let (answers, frame) = (current.answers.0.clone(), glance.frame);
        eyes(current.meeting.clone(), glance, Box::new(move |seen| {
            let _ = answers.send((frame, seen));
        }));
    }

    /// The engine's answer: the area to look for faces in, or the end of this frame.
    fn analysis(&self, current: &mut Following, frame: u64, answer: Option<&Analysis>) {
        let Some(pending) = current.pending.as_mut().filter(|pending| pending.area.is_none() && pending.thumb.frame == frame) else { return };
        match rule::shared_area(answer) {
            Ok(area) if current.session.send(Command::Screen { frame, rect: area }).is_ok() => pending.area = Some(area),
            Ok(_) => {
                diagnostics::note(format_args!("screens frame={frame} dropped=send_failed"));
                current.pending = None;
            }
            Err(why) => {
                diagnostics::note(format_args!("screens frame={frame} dropped={}", why.code()));
                current.pending = None;
            }
        }
    }

    /// The face gate's answer: a clear cut that is a new picture is asked for; anything else ends the frame.
    fn faces(&self, current: &mut Following, frame: u64, scores: Option<&[f32]>) {
        let Some(pending) = current.pending.take().filter(|pending| pending.area.is_some() && pending.thumb.frame == frame) else { return };
        let Some(area) = pending.area else { return };
        if let Err(why) = rule::faces_clear(scores) {
            diagnostics::note(format_args!("screens frame={frame} dropped={}", why.code()));
            return;
        }
        let Some(cut) = current.hasher.of(&pending.thumb, Some(area)) else {
            diagnostics::note(format_args!("screens frame={frame} dropped=no_hash"));
            return;
        };
        let Verdict::New { similar } = current.kept.judge(&cut, Instant::now()) else {
            diagnostics::note(format_args!("screens frame={frame} dropped=not_new"));
            return;
        };
        diagnostics::note(format_args!("screens frame={frame} decision=keep"));
        if current.session.send(Command::Keep { frame, rect: area }).is_ok() {
            current.keeping = Some((frame, pending.at_ms, Instant::now()));
            current.in_flight = Some((cut, similar));
        }
    }

    /// A cut that was asked for arrived: it becomes a WebP picture in the vault.
    fn keep(&self, current: &mut Following, cut: Picture) {
        let Some((_, at_ms, _)) = current.keeping.take().filter(|(frame, ..)| *frame == cut.frame) else { return };
        let Some(bytes) = picture::encode(&cut.rgba, cut.width, cut.height) else { return };
        let info = PictureInfo { id: current.next_picture, at_ms, mime: picture::MIME.to_owned(), width: cut.width, height: cut.height };
        if self.vault.put_picture(&current.meeting, &info, &bytes).is_ok() {
            if let Some((hash, similar)) = current.in_flight.take() {
                current.kept.record(hash, &similar, Instant::now());
            }
            current.next_picture += 1;
            (self.events.lock().unwrap().clone())(Event::Picture { meeting: current.meeting.clone(), picture: info });
        }
    }

    /// Asks the platform for one reading of the window, now and then, while a voice still waits for a name.
    fn read_names(&self, current: &mut Following) {
        if !current.names || !matches!(current.layout, Some(Layout::Zoom | Layout::Meet | Layout::Teams)) || current.last_read.elapsed() < READ_EVERY {
            return;
        }
        current.last_read = Instant::now();
        if current.reading.is_some_and(|(_, since)| since.elapsed() >= READ_WAIT) {
            current.reading = None;
        }
        if self.naming.wants_names(&current.meeting) && current.reading.is_none() {
            if let Some(at_ms) = self.clock(&current.meeting) {
                if current.session.send(Command::Read).is_ok() {
                    current.reading = Some((at_ms, Instant::now()));
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
