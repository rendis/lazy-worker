//! The recorder: watches for meetings while detection is on, and captures a meeting while one is recorded.
//!
//! One thread owns the audio session of the platform. It runs only while detection is on or a recording runs, and
//! it ends the helper behind the session when neither does. The thread:
//! - turns the list of audio programs into a question for the person (`detect`), through the `Host`;
//! - starts a recording the person asked for (the button, the menu, "Grabar", or "Grabar automáticamente");
//! - cleans the two channels (`capture::Pipeline`) and gives the frames to the sink of the recording, which the
//!   transcriber of stage S3 reads (see `capture` for the contract);
//! - ends a recording on "Detener", when the helper ends, or when the program that started it stops listening.
//!
//! A recording holds `Vault::recording()`, so the vault stays open for it, and it creates its meeting at once: a
//! kill leaves the meeting, with the properties it had. Nothing of the audio is written anywhere.

use super::{
    capture::{
        self,
        losses::{Losses, Reason},
        Pipeline, Signal, Sink,
    },
    detect::{self, Detector, KnownApp, Step},
    settings::{OnStart, Settings},
    vault::{Meta, RecordingGuard, Vault},
    Recording,
};
use crate::platform::{echo::{EchoCanceller, Passthrough}, AudioSession, Channel, Code, Command, Event, MeetingAudio, Message, Route, Source};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, sync_channel, Receiver, Sender, TrySendError},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// A recording that a detected program started ends when that program has not listened for this long.
const END_GRACE: Duration = Duration::from_secs(30);
/// How often the thread looks at its controls and its timers when the helper says nothing.
const TICK: Duration = Duration::from_millis(100);
/// A failed meeting channel is built again by the helper itself (its tap retries every half second, and never touches
/// the microphone): the person hears of it only when it has not come back within this time.
#[cfg(not(test))]
const RECOVER_GRACE: Duration = Duration::from_secs(10);
#[cfg(test)]
const RECOVER_GRACE: Duration = Duration::from_millis(300);
/// How long the helper session stays up after the sources were listed, for the press on Record that follows.
const KEEP: Duration = Duration::from_secs(30);
/// How long "Grabar" waits for the first list of programs with audio.
const PROBE: Duration = Duration::from_millis(1500);

pub const BUSY: Code = "meetingRecordingBusy";
pub const WARN_MICROPHONE_CUT: Code = "meetingsMicrophoneCut";
/// The echo canceller does not work, so the meeting may be transcribed twice, once as the person.
pub const WARN_ECHO: Code = "meetingsEchoFailed";
/// The meeting plays but its channel stays at exact zero: System Audio Recording may not be allowed.
pub const WARN_AUDIO_SILENT: Code = "meetingsAudioSilent";
/// How long a playing program may give exact silence before that warning.
const SILENT_AFTER: Duration = Duration::from_secs(20);

/// What the recorder needs from the app around it. The words and the windows are the app's.
pub trait Host: Send + Sync {
    /// Asks the person whether to record. The question shows no content of the meeting.
    fn ask(&self, app: &KnownApp);
    /// Takes the question away.
    fn withdraw(&self) {}
    /// Tells the person something that stops the recording from hearing them or the meeting (a message key).
    fn warn(&self, _code: Code) {}
    /// The recording or detection state changed, so the menu bar and the view read it again.
    fn changed(&self) {}
    /// How loud each channel is now, about ten times a second while a recording hears audio. Two numbers, never audio.
    fn level(&self, _level: Level) {}
}

/// How loud each channel of a recording is, from 0 (silence, under -60 dBFS) to 1 (-10 dBFS or more), the loudest of
/// the last `LEVEL_EVERY`. The waveforms of the live views follow it.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct Level {
    pub you: f32,
    pub others: f32,
}

/// How often the level reaches the views.
const LEVEL_EVERY: Duration = Duration::from_millis(90);

/// The level of some samples: their RMS in dBFS, mapped from -60..-10 onto 0..1.
fn loudness(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let rms = (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt();
    if rms <= 0.0 {
        return 0.0;
    }
    ((20.0 * rms.log10() + 60.0) / 50.0).clamp(0.0, 1.0)
}

/// The loudest level of each channel since it was last sent.
struct Meter {
    peak: Level,
    sent: Instant,
}

impl Meter {
    fn new(now: Instant) -> Self {
        Self { peak: Level::default(), sent: now }
    }

    /// Takes some samples, and gives the level when it is time to send it.
    fn hear(&mut self, channel: Channel, samples: &[f32], now: Instant) -> Option<Level> {
        let level = loudness(samples);
        let peak = match channel {
            Channel::Microphone => &mut self.peak.you,
            Channel::Meeting => &mut self.peak.others,
        };
        *peak = peak.max(level);
        if now.duration_since(self.sent) < LEVEL_EVERY {
            return None;
        }
        self.sent = now;
        Some(std::mem::take(&mut self.peak))
    }
}

/// The host of a device that has no windows or notifications to show.
pub struct Quiet;

impl Host for Quiet {
    fn ask(&self, _app: &KnownApp) {}
}

/// Gives the sink of a recording. Stage S3 sets the one that its transcriber reads. It gets the id of the meeting.
pub type Consumer = Arc<dyn Fn(&str, Arc<Losses>) -> Result<Sink, Code> + Send + Sync>;
type Preflight = Arc<dyn Fn(&Settings) -> Result<(), Code> + Send + Sync>;

/// One owner even if a detector, a manual start and voice enrollment race.
#[derive(Default, Clone)]
pub struct Microphone(Arc<AtomicBool>);

pub struct MicrophoneGuard(Microphone);

impl Microphone {
    pub fn acquire(&self) -> Result<MicrophoneGuard, Code> {
        self.0.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).map_err(|_| BUSY)?;
        Ok(MicrophoneGuard(self.clone()))
    }
}

impl Drop for MicrophoneGuard {
    fn drop(&mut self) {
        let Microphone(busy) = &self.0;
        busy.store(false, Ordering::Release);
    }
}

/// Only the fixed keys of supported programs cross the bridge, never process names or bundle identifiers.
#[derive(serde::Serialize)]
pub struct MeetingSource {
    key: &'static str,
    name: &'static str,
    browser: bool,
    shares: bool,
}

fn settings_default() -> Settings {
    Settings::default()
}

/// A recording that a watcher of the meeting window follows (`Recorder::watching`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watching {
    pub id: String,
    pub apps: Vec<String>,
    /// The browsers among `apps`: only a page that is a meeting counts there.
    pub browsers: Vec<String>,
    /// The meeting clock now, as the marks and the pictures count it.
    pub at_ms: u64,
}

struct Active {
    source: Source,
    losses: Arc<Losses>,
    missing_microphone: bool,
    _microphone: MicrophoneGuard,
    id: String,
    started: Instant,
    paused: Option<Instant>,
    paused_before: Duration,
    /// The program that started it, so the recording ends with its call.
    app: Option<&'static KnownApp>,
    warning: Option<Code>,
    /// The input device of the microphone, by name, as the capture helper last said.
    input: Option<(String, bool)>,
    /// A call window of a program was seen open during this recording (`Recorder::call_window`).
    call_seen: bool,
    /// Since when no call window is open, after one was seen: the call is over, whatever audio the program keeps.
    call_closed: Option<Instant>,
    /// Holds the vault open.
    _guard: RecordingGuard,
}

impl Active {
    fn seconds(&self) -> u64 {
        let paused = self.paused_before + self.paused.map_or(Duration::ZERO, |since| since.elapsed());
        self.started.elapsed().saturating_sub(paused).as_secs()
    }
}

#[derive(Default)]
struct Shared {
    detecting: bool,
    recording: Option<Active>,
    error: Option<Code>,
    /// The programs with audio open, as the thread saw them last. `None` until the first list.
    processes: Option<Vec<crate::platform::AudioProcess>>,
    /// "Grabar" is starting: the thread stays up, to read the list of programs and to take the capture.
    probing: usize,
    /// The thread stays up until then after the sources were listed, so the start that follows reuses the helper and its list.
    keep_until: Option<Instant>,
    /// The programs seen in a call since the app started, which outlives the thread.
    calls: detect::Calls,
}

enum Control {
    Detecting(bool),
    Capture,
    Stop,
    Pause(bool),
    Answer(bool),
    /// Only brings the thread up, so it reads the programs that have audio.
    Probe,
}

pub struct Recorder {
    pub(super) microphone: Microphone,
    preflight: Mutex<Preflight>,
    audio: Arc<dyn MeetingAudio>,
    vault: Arc<Vault>,
    consumer: Mutex<Consumer>,
    host: Mutex<Arc<dyn Host>>,
    settings: Mutex<Arc<dyn Fn() -> Settings + Send + Sync>>,
    shared: Mutex<Shared>,
    control: Mutex<Option<Sender<Control>>>,
}

impl Recorder {
    pub fn new(audio: Arc<dyn MeetingAudio>, vault: Arc<Vault>) -> Arc<Self> {
        Arc::new(Self {
            audio,
            vault,
            // Until the transcriber exists, the frames of a recording go nowhere.
            consumer: Mutex::new(Arc::new(|_, _| Ok(sync_channel(capture::QUEUE).0))),
            microphone: Microphone::default(),
            preflight: Mutex::new(Arc::new(|_| Ok(()))),
            host: Mutex::new(Arc::new(Quiet)),
            settings: Mutex::new(Arc::new(settings_default)),
            shared: Mutex::default(),
            control: Mutex::default(),
        })
    }

    pub fn set_host(&self, host: Arc<dyn Host>) {
        *self.host.lock().unwrap() = host;
    }

    pub fn set_settings(&self, settings: Arc<dyn Fn() -> Settings + Send + Sync>) {
        *self.settings.lock().unwrap() = settings;
    }

    pub fn set_preflight(&self, check: Preflight) {
        *self.preflight.lock().unwrap() = check;
    }

    pub fn set_consumer(&self, consumer: Consumer) {
        *self.consumer.lock().unwrap() = consumer;
    }

    /// Where the recorder says what the person must hear. Transcription uses it for its warnings.
    pub fn host(&self) -> Arc<dyn Host> {
        self.host.lock().unwrap().clone()
    }

    fn settings(&self) -> Settings {
        (self.settings.lock().unwrap().clone())()
    }

    /// Opens System Settings where the person allows the audio of the meeting to be recorded.
    pub fn open_audio_settings(&self) -> Result<(), Code> {
        self.audio.open_permission_settings()
    }

    pub fn recording(&self) -> Option<Recording> {
        let shared = self.shared.lock().unwrap();
        shared.recording.as_ref().map(|active| {
            let first_loss_ms = active.losses.first_ms();
            Recording {
                id: active.id.clone(),
                seconds: active.seconds(),
                microphone_only: matches!(active.source, Source::Microphone(_)),
                partial: first_loss_ms.is_some(),
                // Meetings::recording adds the current writer state to this capture snapshot.
                transcription_interrupted: false,
                first_loss_ms,
                paused: active.paused.is_some(),
                warning: active.warning,
                input: active.input.as_ref().map(|(name, _)| name.clone()),
                app: active.app.map(|app| app.name),
                browser: active.app.is_some_and(|app| app.browser),
                suggested_title: None,
                title: None,
                speech_model: None,
            }
        })
    }

    /// Whether a call window of a program is open now, as the watcher of the meeting window sees it. A program may keep
    /// its microphone after the call (Teams does), so the audio alone cannot tell the end: once a call window was seen,
    /// its absence for `END_GRACE` ends the recording (`Engine::timers`).
    pub fn call_window(&self, meeting: &str, open: bool) {
        let mut shared = self.shared.lock().unwrap();
        let Some(active) = shared.recording.as_mut().filter(|active| active.id == meeting) else { return };
        if open {
            active.call_seen = true;
            active.call_closed = None;
        } else if active.call_seen && active.call_closed.is_none() {
            active.call_closed = Some(Instant::now());
        }
    }

    /// Only a specific meeting app can supply a window. Choosing all system audio
    /// or the microphone never authorizes reading windows, even with saved screen settings.
    pub fn watching(&self) -> Option<Watching> {
        let shared = self.shared.lock().unwrap();
        let active = shared.recording.as_ref().filter(|active| active.paused.is_none() && matches!(active.source, Source::Apps(_)))?;
        let app = active.app.filter(|app| app.shares)?;
        Some(Watching {
            id: active.id.clone(),
            apps: app.ids(),
            browsers: if app.browser { app.ids() } else { Vec::new() },
            at_ms: u64::try_from(active.started.elapsed().as_millis()).unwrap_or(u64::MAX),
        })
    }

    pub fn detecting(&self) -> bool {
        self.shared.lock().unwrap().detecting
    }

    /// Why detection or the last recording failed, as a message key.
    pub fn error(&self) -> Option<Code> {
        self.shared.lock().unwrap().error
    }

    /// Turns detection on or off.
    pub fn set_detecting(self: &Arc<Self>, on: bool) {
        {
            let mut shared = self.shared.lock().unwrap();
            if shared.detecting == on {
                return;
            }
            shared.detecting = on;
            shared.error = None;
        }
        if on || self.control.lock().unwrap().is_some() {
            self.send(Control::Detecting(on));
        }
    }

    /// Starts a recording of the meeting that `source` names. Only the person at this device may ask: the caller
    /// checks that (`Access::LocalOnly`). The vault opens first, which may ask for Touch ID.
    pub fn start(self: &Arc<Self>, source: Source, app: Option<&'static KnownApp>) -> Result<Recording, Code> {
        self.prepare(&source, app)?;
        // The recording as it began, read before the capture starts: a capture that fails at once ends it on the thread
        // of the engine, which may run first, and the start that worked must not answer that the recorder is busy.
        let recording = self.recording().ok_or(BUSY)?;
        self.send(Control::Capture);
        Ok(recording)
    }

    /// A probe opens no audio inputs. The helper reports programs, never the contents of their windows.
    pub fn sources(self: &Arc<Self>) -> Vec<MeetingSource> {
        let sources = self.with_sources(std::convert::identity);
        self.shared.lock().unwrap().keep_until = Some(Instant::now() + KEEP);
        sources
    }

    /// Keep the verified helper session alive through the vault prompt and the capture command.
    fn with_sources<T>(self: &Arc<Self>, use_sources: impl FnOnce(Vec<MeetingSource>) -> T) -> T {
        let until = Instant::now() + PROBE;
        // A thread that is up has the list already: it sends one again whenever it changes, so ask no second time. Counted
        // in first: a thread that sees the count under its slot stays, so `alive` cannot go stale before the probe below.
        self.shared.lock().unwrap().probing += 1;
        let alive = self.control.lock().unwrap().is_some();
        let known = alive && self.shared.lock().unwrap().processes.is_some();
        if !known {
            self.send(Control::Probe);
        }
        let programs = loop {
            if let Some(list) = self.shared.lock().unwrap().processes.clone() {
                break list;
            }
            if Instant::now() >= until {
                break Vec::new();
            }
            thread::sleep(Duration::from_millis(10));
        };
        let suggested = detect::meeting_to_follow(&programs).map(|app| app.key);
        let mut sources: Vec<_> = detect::KNOWN.iter()
            .filter(|app| detect::has_audio(&programs, app) || detect::in_call(&programs, app))
            .map(|app| MeetingSource { key: app.key, name: app.name, browser: app.browser, shares: app.shares })
            .collect();
        sources.sort_by_key(|source| Some(source.key) != suggested);
        let result = use_sources(sources);
        self.shared.lock().unwrap().probing -= 1;
        result
    }

    pub fn start_manual(self: &Arc<Self>, source: &str) -> Result<Recording, Code> {
        match source {
            "microphone" => self.start(Source::Microphone(None), None),
            "everything" => self.start(Source::Everything, None),
            key => {
                let app = detect::KNOWN.iter().find(|app| app.key == key).ok_or("meetingSourceUnavailable")?;
                self.with_sources(|sources| {
                    if !sources.iter().any(|source| source.key == key) {
                        return Err("meetingSourceUnavailable");
                    }
                    self.start(Source::Apps(app.ids()), Some(app))
                })
            }
        }
    }

    pub fn create_notes(&self) -> Result<String, Code> {
        self.vault.unlock(self.settings().require_touch_id)?;
        let now = chrono::Local::now();
        self.vault.create_meeting(Meta {
            title: now.format("%Y-%m-%d %H:%M").to_string(),
            started_at: u64::try_from(now.timestamp()).unwrap_or(0),
            title_auto: true,
            ..Meta::default()
        })
    }

    pub fn stop(self: &Arc<Self>) {
        if self.recording().is_some() {
            self.send(Control::Stop);
        }
    }

    /// Give capture and its writers the quit grace period to seal the meeting.
    pub fn stop_and_wait(self: &Arc<Self>, wait: Duration) {
        self.stop();
        let until = Instant::now() + wait;
        while self.vault.busy() && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn pause(self: &Arc<Self>, paused: bool) -> Result<(), Code> {
        self.recording().ok_or("meetingNoRecording")?;
        self.send(Control::Pause(paused));
        Ok(())
    }

    /// The answer to the question of the detector.
    pub fn answer(self: &Arc<Self>, record: bool) {
        self.send(Control::Answer(record));
    }

    /// Opens the vault, creates the meeting, and makes it the recording. Nothing is captured yet.
    fn prepare(&self, source: &Source, app: Option<&'static KnownApp>) -> Result<(), Code> {
        let microphone = self.microphone.acquire()?;
        let settings = self.settings();
        let check = self.preflight.lock().unwrap().clone();
        check(&settings)?;
        let allowed = match self.audio.microphone_access() {
            crate::platform::MicrophoneAccess::NotAsked => self.audio.request_microphone(),
            crate::platform::MicrophoneAccess::Allowed => true,
            crate::platform::MicrophoneAccess::Denied => false,
        };
        if !allowed && matches!(source, Source::Microphone(_)) {
            return Err("meetingsMicrophoneDenied");
        }
        // A prompt for Touch ID can take a while, so no lock is held here.
        self.vault.unlock(settings.require_touch_id)?;
        let guard = self.vault.recording();
        let now = chrono::Local::now();
        let title = match app {
            Some(app) => format!("{} {}", app.name, now.format("%Y-%m-%d %H:%M")),
            None => now.format("%Y-%m-%d %H:%M").to_string(),
        };
        let meta = Meta {
            title,
            started_at: u64::try_from(now.timestamp()).unwrap_or(0),
            seconds: 0,
            app: app.map(|app| app.key.to_owned()),
            folder: None,
            tags: Vec::new(),
            people: Vec::new(),
            waiting: false,
            summary_only: false,
            title_auto: true,
            ..Meta::default()
        };
        let id = self.vault.create_meeting(meta)?;
        let mut shared = self.shared.lock().unwrap();
        shared.error = None;
        let losses = Arc::new(Losses::default());
        shared.recording = Some(Active {
            id, source: source.clone(), losses, missing_microphone: !allowed, _microphone: microphone, started: Instant::now(),
            paused: None, paused_before: Duration::ZERO, app, warning: None, input: None,
            call_seen: false, call_closed: None, _guard: guard,
        });
        drop(shared);
        self.host().changed();
        Ok(())
    }

    /// Sends a control to the thread, starting the thread when it is not there.
    fn send(self: &Arc<Self>, mut control: Control) {
        let mut slot = self.control.lock().unwrap();
        if let Some(sender) = slot.as_ref() {
            match sender.send(control) {
                Ok(()) => return,
                Err(failed) => control = failed.0,
            }
        }
        let (sender, receiver) = channel();
        let _ = sender.send(control);
        *slot = Some(sender);
        self.shared.lock().unwrap().processes = None;
        let this = self.clone();
        thread::spawn(move || Engine::run(this, receiver));
    }
}

/// What the thread holds for the recording that runs.
struct Live {
    losses: Arc<Losses>,
    notified: bool,
    /// The meeting channel failed then, with this code: the helper builds it again by itself, and the warning waits
    /// `RECOVER_GRACE` for it.
    failed: Option<(Instant, Code)>,
    /// The person was told the meeting channel failed with this code: its first chunk back takes the warning away.
    warned: Option<Code>,
    /// A failed channel may return after the helper rebuilds it.
    missing: [Option<u64>; 2],
    /// The channels that were still missing when the recording paused: their loss goes on from the resume.
    missing_at_pause: [bool; 2],
    pipeline: Pipeline,
    sink: Sink,
    /// A chunk after a pause says where the clock is, once.
    resuming: bool,
    quiet_since: Option<Instant>,
    /// The person was told that the echo canceller does not work.
    echo_warned: bool,
    hearing: Hearing,
    meter: Meter,
}

/// Whether the meeting channel has made any sound since the capture began.
struct Hearing {
    since: Instant,
    heard: bool,
    told: bool,
}

impl Hearing {
    fn new(now: Instant) -> Self {
        Self { since: now, heard: false, told: false }
    }

    /// Looks at a chunk of the meeting. True when the first sound comes after the person was told it was silent.
    fn hear(&mut self, samples: &[f32]) -> bool {
        if self.heard || !samples.iter().any(|sample| sample.abs() > 1e-6) {
            return false;
        }
        self.heard = true;
        std::mem::take(&mut self.told)
    }

    /// True once: the program plays, and the meeting channel has stayed at exact zero for `SILENT_AFTER`.
    fn silent(&mut self, now: Instant, plays: bool) -> bool {
        if self.heard || self.told || !plays || now.saturating_duration_since(self.since) < SILENT_AFTER {
            return false;
        }
        self.told = true;
        true
    }
}

struct Engine {
    recorder: Arc<Recorder>,
    session: Box<dyn AudioSession>,
    detector: Detector,
    processes: Vec<crate::platform::AudioProcess>,
    route: Route,
    live: Option<Live>,
}

impl Engine {
    fn run(recorder: Arc<Recorder>, controls: Receiver<Control>) {
        let session = match recorder.audio.open() {
            Ok(session) => session,
            Err(code) => return Self::failed(&recorder, code, &controls),
        };
        let mut engine = Engine { recorder, session, detector: Detector::default(), processes: Vec::new(), route: Route::default(), live: None };
        loop {
            while let Ok(control) = controls.try_recv() {
                engine.control(control);
            }
            let message = engine.session.receive(TICK);
            let ended = matches!(message, Some(Message::Ended));
            if let Some(message) = message {
                engine.message(message);
            }
            engine.timers();
            if ended {
                engine.fail("meetingAudioFailed");
                break;
            }
            if engine.idle() {
                // Leave only when no control waits: the sender is taken while it is held, so none comes after.
                let mut slot = engine.recorder.control.lock().unwrap();
                if let Ok(control) = controls.try_recv() {
                    drop(slot);
                    engine.control(control);
                } else if engine.idle() {
                    // Asked again under the slot: a start that counted itself in meanwhile (`with_sources`) keeps the
                    // thread, and the list it read stays true.
                    *slot = None;
                    break;
                }
            }
        }
        // Dropping the session ends the helper and every device it opened.
    }

    /// The session did not open: the recording that waits for it ends, and the tool says why.
    fn failed(recorder: &Arc<Recorder>, code: Code, controls: &Receiver<Control>) {
        let abandoned = {
            let mut shared = recorder.shared.lock().unwrap();
            shared.error = Some(code);
            shared.detecting = false;
            shared.recording.take()
        };
        // A meeting that never heard anything is not kept.
        if let Some(active) = abandoned {
            let _ = recorder.vault.delete(&active.id);
        }
        *recorder.control.lock().unwrap() = None;
        while controls.try_recv().is_ok() {}
        recorder.host().warn(code);
        recorder.host().changed();
    }

    fn idle(&self) -> bool {
        let shared = self.recorder.shared.lock().unwrap();
        !shared.detecting && shared.recording.is_none() && shared.probing == 0 && shared.keep_until.is_none_or(|until| Instant::now() >= until)
    }

    fn fail(&mut self, code: Code) {
        {
            let mut shared = self.recorder.shared.lock().unwrap();
            shared.error = Some(code);
            shared.detecting = false;
        }
        self.end();
        *self.recorder.control.lock().unwrap() = None;
        self.recorder.host().warn(code);
        self.recorder.host().changed();
    }

    fn control(&mut self, control: Control) {
        match control {
            Control::Detecting(on) => {
                if on {
                    // A call that already runs is in the last list, and the helper sends a list again only when it
                    // changes: look at it now, or that call waits for another program to come or go.
                    self.detect();
                } else {
                    self.detector = Detector::default();
                    self.recorder.host().withdraw();
                }
            }
            Control::Probe => {}
            Control::Capture => self.capture(),
            Control::Stop => self.end(),
            Control::Pause(paused) => self.pause(paused),
            Control::Answer(record) => {
                if let Some(app) = self.detector.answer(record) {
                    self.recorder.host().withdraw();
                    self.record(app);
                } else {
                    self.recorder.host().withdraw();
                }
            }
        }
    }

    /// Begins the capture of a recording that `prepare` made.
    fn capture(&mut self) {
        // The session owns its source even if stop and start requests cross in flight.
        let (id, losses, source, missing) = match self.recorder.shared.lock().unwrap().recording.as_ref() {
            Some(active) if self.live.is_none() => (active.id.clone(), active.losses.clone(), active.source.clone(), active.missing_microphone),
            _ => return,
        };
        let (canceller, echo_broken): (Box<dyn EchoCanceller>, bool) = match self.recorder.audio.echo_canceller() {
            Ok(canceller) => (canceller, false),
            // A device where the engine cannot start still records. A little echo is better than no recording.
            Err(_) => (Box::new(Passthrough), true),
        };
        let mut pipeline = Pipeline::new(canceller);
        pipeline.set_route(self.route);
        let consumer = self.recorder.consumer.lock().unwrap().clone();
        let sink = match consumer(&id, losses.clone()) {
            Ok(sink) => sink,
            Err(code) => return self.fail(code),
        };
        if self.session.send(Command::Capture(source)).is_err() {
            return self.fail("meetingAudioFailed");
        }
        self.live = Some(Live { losses, failed: None, warned: None, missing_at_pause: [false; 2], notified: false, missing: [missing.then_some(0), None], pipeline, sink, resuming: false, quiet_since: None, echo_warned: echo_broken, hearing: Hearing::new(Instant::now()), meter: Meter::new(Instant::now()) });
        if echo_broken {
            self.warn(WARN_ECHO);
        }
        if self.route.microphone_is_cut() {
            self.warn(WARN_MICROPHONE_CUT);
        }
    }

    /// Starts a recording for the program that the detector found.
    fn record(&mut self, app: &'static KnownApp) {
        match self.recorder.prepare(&Source::Apps(app.ids()), Some(app)) {
            Ok(()) => self.capture(),
            Err(code) => self.recorder.host().warn(code),
        }
    }

    fn pause(&mut self, paused: bool) {
        let Some(live) = self.live.as_mut() else { return };
        {
            let mut shared = self.recorder.shared.lock().unwrap();
            let Some(active) = shared.recording.as_mut() else { return };
            match (paused, active.paused) {
                (true, None) => active.paused = Some(Instant::now()),
                (false, Some(since)) => {
                    active.paused_before += since.elapsed();
                    active.paused = None;
                }
                _ => return,
            }
        }
        if paused {
            let at_ms = live.pipeline.heard_ms();
            // The meeting clock goes on through the pause: a channel that is missing now loses until here, and again from
            // the resume until it is heard, never the paused time.
            for (which, missing) in live.missing.iter_mut().enumerate() {
                live.missing_at_pause[which] = false;
                if let Some(start) = missing.take() {
                    live.missing_at_pause[which] = true;
                    if at_ms > start {
                        live.losses.record(Reason::Capture, start, at_ms);
                    }
                }
            }
            let mut signals = live.pipeline.restart();
            signals.push(Signal::Paused { at_ms });
            Self::emit(&live.sink, &live.losses, signals);
            if self.session.send(Command::Stop).is_err() {
                return self.fail("meetingAudioFailed");
            }
        } else {
            live.resuming = true;
            // The capture starts afresh: a failure from before the pause gets its whole grace again.
            if let Some((since, _)) = live.failed.as_mut() {
                *since = Instant::now();
            }
            // The capture starts again. The clock of the first chunk says where the meeting is.
            let source = self.recorder.shared.lock().unwrap().recording.as_ref().map(|active| active.source.clone());
            if let Some(source) = source {
                if self.session.send(Command::Capture(source)).is_err() {
                    return self.fail("meetingAudioFailed");
                }
            }
        }
        self.recorder.host().changed();
    }

    fn message(&mut self, message: Message) {
        match message {
            Message::Audio { channel, at_ns, samples } => {
                let Some(live) = self.live.as_mut() else { return };
                if self.recorder.shared.lock().unwrap().recording.as_ref().is_some_and(|active| active.paused.is_some()) {
                    return;
                }
                let mut signals = Vec::new();
                if std::mem::take(&mut live.resuming) {
                    let at_ms = live.pipeline.clock_ms(at_ns);
                    signals.push(Signal::Resumed { at_ms });
                    for (which, was) in std::mem::take(&mut live.missing_at_pause).into_iter().enumerate() {
                        if was {
                            live.missing[which].get_or_insert(at_ms);
                        }
                    }
                }
                if let Some(start) = live.missing[usize::from(channel == Channel::Meeting)].take() {
                    let end = live.pipeline.clock_ms(at_ns);
                    if end > start {
                        live.losses.record(Reason::Capture, start, end);
                    }
                }
                let back = if channel == Channel::Meeting { [live.failed.take().map(|(_, code)| code), live.warned.take()] } else { [None, None] };
                signals.extend(live.pipeline.push(channel, at_ns, &samples));
                Self::emit(&live.sink, &live.losses, signals);
                let echo_failed = live.pipeline.echo_failed() && !std::mem::replace(&mut live.echo_warned, true);
                let sound_came = channel == Channel::Meeting && live.hearing.hear(&samples);
                let level = live.meter.hear(channel, &samples, Instant::now());
                if let Some(level) = level {
                    self.recorder.host().level(level);
                }
                if echo_failed {
                    self.warn(WARN_ECHO);
                }
                if sound_came {
                    self.clear_warning(WARN_AUDIO_SILENT);
                }
                for code in back.into_iter().flatten() {
                    self.clear_warning(code);
                }
            }
            Message::Event(event) => self.event(event),
            Message::Ended => {}
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Processes(list) => {
                self.recorder.shared.lock().unwrap().processes = Some(list.clone());
                self.processes = list;
                self.detect();
            }
            Event::Route(route) => {
                self.route = route;
                if let Some(live) = self.live.as_mut() {
                    live.pipeline.set_route(route);
                    // The route at the start may be the default input, before the recording opened its own (an iPhone):
                    // the note goes as soon as the input in use is not the cut one.
                    if route.microphone_is_cut() {
                        self.warn(WARN_MICROPHONE_CUT);
                    } else {
                        self.clear_warning(WARN_MICROPHONE_CUT);
                    }
                }
            }
            Event::Failed(channel, code) => {
                // The end of a call closes its channels: that is no gap in the meeting. A call that only went quiet may not have
                // ended (someone muted, a long silence), so its channel is heard again like any other.
                let ending = {
                    let shared = self.recorder.shared.lock().unwrap();
                    shared.recording.as_ref().is_none_or(|active| active.call_closed.is_some() || active.paused.is_some())
                };
                if let Some(live) = &mut self.live {
                    if ending {
                        return;
                    }
                    // What the channel does not give until it is heard again is a loss: `missing` keeps where it began, and the
                    // first chunk that comes back records the span.
                    let at = live.pipeline.heard_ms();
                    live.missing[usize::from(channel == Channel::Meeting)].get_or_insert(at);
                    if channel == Channel::Meeting {
                        // The helper builds the tap again by itself and leaves the microphone open: only a channel that
                        // stays away past the grace is told (`warn_unrecovered`).
                        live.failed.get_or_insert((Instant::now(), code));
                        return;
                    }
                    // A call that went quiet may be over: the end that follows says it, and no banner comes first.
                    if live.quiet_since.is_none() {
                        self.warn(code);
                    }
                } else if channel == Channel::Microphone {
                    self.recorder.shared.lock().unwrap().error = Some(code);
                }
            }
            Event::Input { name, followed } => {
                if let Some(active) = self.recorder.shared.lock().unwrap().recording.as_mut() {
                    active.input = Some((name, followed));
                }
            }
            Event::Ready | Event::Started | Event::Rebuilt(_) | Event::Inputs(_) => {}
        }
    }

    /// The detector sees the list again, and the recording that a program started sees whether it still listens.
    fn detect(&mut self) {
        let (found, called) = {
            let mut shared = self.recorder.shared.lock().unwrap();
            shared.calls.learn(&self.processes);
            let found = detect::meeting_in(&self.processes, &shared.calls);
            let called = shared.recording.as_ref().and_then(|active| active.app).is_some_and(|app| shared.calls.knows(app));
            (found, called)
        };
        // The settings come from the app, which holds its own lock: never ask for them under ours.
        let auto = self.recorder.settings().on_start == OnStart::Record;
        let (detecting, recording, started_by) = {
            let shared = self.recorder.shared.lock().unwrap();
            (shared.detecting, shared.recording.is_some(), shared.recording.as_ref().and_then(|active| active.app))
        };
        if let Some(live) = self.live.as_mut() {
            if let Some(app) = started_by {
                // A person who is muted may close the microphone of the program, so only a program with no audio at
                // all (input or output), or one that is gone, ends the recording. A program that says when it is in a
                // call (Teams, Zoom, Webex) ends it when the call ends, since its microphone may stay open after it.
                let on = if called { detect::in_call(&self.processes, app) } else { detect::has_audio(&self.processes, app) };
                match (on, live.quiet_since) {
                    (true, _) => live.quiet_since = None,
                    (false, None) => live.quiet_since = Some(Instant::now()),
                    (false, Some(_)) => {}
                }
            }
        }
        if !detecting {
            return;
        }
        match self.detector.observe(Instant::now(), found, auto, recording) {
            Some(Step::Ask(app)) => self.recorder.host().ask(app),
            Some(Step::Withdraw) => self.recorder.host().withdraw(),
            Some(Step::Record(app)) => self.record(app),
            None => {}
        }
    }

    fn timers(&mut self) {
        if self.detector.expire(Instant::now()) {
            self.recorder.host().withdraw();
        }
        let call_over = {
            let shared = self.recorder.shared.lock().unwrap();
            shared.recording.as_ref().is_some_and(|active| active.paused.is_none() && active.call_closed.is_some_and(|since| since.elapsed() >= END_GRACE))
        };
        if call_over || self.live.as_ref().and_then(|live| live.quiet_since).is_some_and(|since| since.elapsed() >= END_GRACE) {
            self.end();
        }
        self.warn_unrecovered();
        if let Some(live) = &mut self.live {
            if !live.notified && live.losses.partial() {
                live.notified = true;
                self.recorder.host().warn("meetingIncomplete");
                self.recorder.host().changed();
            }
        }
        self.check_silence();
    }

    /// The meeting channel has not come back within its grace: the person is told, unless the recording paused, the
    /// call closed, or it went quiet (the end that follows says it).
    fn warn_unrecovered(&mut self) {
        let Some(live) = self.live.as_mut() else { return };
        if live.failed.is_none_or(|(since, _)| since.elapsed() < RECOVER_GRACE) {
            return;
        }
        let running = self.recorder.shared.lock().unwrap().recording.as_ref().is_some_and(|active| active.paused.is_none() && active.call_closed.is_none());
        if !running {
            return;
        }
        let Some((_, code)) = live.failed.take() else { return };
        if live.quiet_since.is_none() {
            live.warned = Some(code);
            self.warn(code);
        }
    }

    /// The program of the meeting plays but nothing reaches the meeting channel: macOS gives the process tap no sound
    /// when System Audio Recording is not allowed, and says nothing. There is no call that checks it, so this says
    /// "may" and names the setting.
    fn check_silence(&mut self) {
        let (paused, app) = {
            let shared = self.recorder.shared.lock().unwrap();
            let Some(active) = shared.recording.as_ref() else { return };
            if matches!(active.source, Source::Microphone(_)) {
                return;
            }
            (active.paused.is_some(), active.app)
        };
        let plays = match app {
            Some(app) => self.processes.iter().any(|process| process.output && app.runs(process)),
            None => self.processes.iter().any(|process| process.output),
        };
        let Some(live) = self.live.as_mut() else { return };
        if !paused && live.hearing.silent(Instant::now(), plays) {
            self.warn(WARN_AUDIO_SILENT);
        }
    }

    /// Takes a warning away once what caused it is over.
    fn clear_warning(&mut self, code: Code) {
        let cleared = match self.recorder.shared.lock().unwrap().recording.as_mut() {
            Some(active) if active.warning == Some(code) => {
                active.warning = None;
                true
            }
            _ => false,
        };
        if cleared {
            self.recorder.host().changed();
        }
    }

    fn warn(&mut self, code: Code) {
        if let Some(active) = self.recorder.shared.lock().unwrap().recording.as_mut() {
            if active.warning == Some(code) {
                return;
            }
            active.warning = Some(code);
        }
        self.recorder.host().warn(code);
    }

    /// Ends the recording that runs: the last frames go out, the meeting keeps its length, and the capture stops.
    fn end(&mut self) {
        let Some(mut live) = self.live.take() else {
            // A recording that never started its capture heard nothing, so its meeting is not kept.
            let abandoned = self.recorder.shared.lock().unwrap().recording.take();
            if let Some(active) = abandoned {
                let _ = self.recorder.vault.delete(&active.id);
                self.recorder.host().changed();
            }
            return;
        };
        let mut signals = live.pipeline.finish();
        for start in live.missing.into_iter().flatten() {
            // A channel that failed as the recording ended leaves no span: nothing was missed after it.
            if live.pipeline.heard_ms() > start {
                live.losses.record(Reason::Capture, start, live.pipeline.heard_ms());
            }
        }
        signals.push(Signal::Ended { at_ms: live.pipeline.heard_ms() });
        Self::emit(&live.sink, &live.losses, signals);
        let _ = self.session.send(Command::Stop);
        // Publish idle only once the metadata is sealed and the microphone can be acquired again.
        if let Some(active) = self.recorder.recording() {
            if let Err(code) = self.recorder.vault.edit_meta(&active.id, |meta| {
                meta.seconds = active.seconds;
                // Covers even a reader or writer that failed to start. The writer adds any later gaps.
                meta.losses = live.losses.snapshot();
            }) {
                self.recorder.host().warn(code);
            }
            self.recorder.shared.lock().unwrap().recording = None;
        }
        self.recorder.host().changed();
    }

    /// Never wait for the reader. A gap belongs to the recording even if the signal itself is dropped.
    fn emit(sink: &Sink, losses: &Losses, signals: Vec<Signal>) {
        for signal in signals {
            if let Signal::Gap { start_ms, ms, .. } = &signal {
                losses.record(Reason::Capture, *start_ms, start_ms.saturating_add(*ms));
            }
            if let Err(TrySendError::Full(signal) | TrySendError::Disconnected(signal)) = sink.try_send(signal) {
                if let Signal::Audio(frame) = signal {
                    let duration = frame.samples.len() as u64 * 1000 / u64::from(crate::platform::SAMPLE_RATE);
                    losses.record(Reason::Queue, frame.start_ms, frame.start_ms.saturating_add(duration));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
