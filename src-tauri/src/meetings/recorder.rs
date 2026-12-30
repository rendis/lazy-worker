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
    calls::{self, Book, Turn, Waiting},
    detect::{self, KnownApp},
    settings::{OnStart, Settings},
    vault::{Meta, Pause, RecordingGuard, Vault},
    Recording,
};
use crate::platform::{echo::{EchoCanceller, Passthrough}, AudioSession, Channel, Code, Command, Event, MeetingAudio, Message, Route, Source};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, sync_channel, Receiver, Sender, TrySendError},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// A recording ends when the window of its call has been closed for this long.
const END_GRACE: Duration = calls::AUDIO_GRACE;
/// The call and its window are both gone: the recording ends this soon.
const END_SOON: Duration = Duration::from_secs(3);
/// How long the question stays before it counts as "Ahora no".
const PROMPT: Duration = Duration::from_secs(20);
/// How long the count before an automatic recording lasts. What is heard meanwhile waits in memory only.
#[cfg(not(test))]
pub const COUNTDOWN: Duration = Duration::from_secs(5);
#[cfg(test)]
pub const COUNTDOWN: Duration = Duration::from_millis(300);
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
/// How long detection waits before it opens a session that ended or did not open again: one wait after each failure in a
/// row, then the last one every time.
#[cfg(not(test))]
const REOPEN: [Duration; 4] = [Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(60)];
#[cfg(test)]
const REOPEN: [Duration; 4] = [Duration::from_millis(20); 4];
/// The failures in a row after which the person hears that nothing is being detected.
const REOPEN_TOLD: usize = 3;
/// A session that lived this long was a good one: the next failure is the first of its row.
const STEADY: Duration = Duration::from_secs(60);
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
    /// Asks the person about a call: whether to record it, or lets them stop the count before it records by itself. The
    /// question shows no content of the meeting.
    fn ask(&self, offer: &Offer);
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
    fn ask(&self, _offer: &Offer) {}
}

/// What a card about a call says and does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// "Grabar" or "Ahora no".
    Ask,
    /// It records when the time is over, unless the person says no.
    Count,
    /// The recording may have gone into another meeting: "Separar" or "Es la misma".
    Separate,
}

/// The question about a call that waits for the person.
#[derive(Clone, Copy, Debug)]
pub struct Offer {
    pub app: &'static KnownApp,
    pub kind: Kind,
    /// A recording waits on hold while this call goes on.
    pub holds: bool,
    since: Instant,
    call: Waiting,
}

impl Offer {
    fn time(&self) -> Duration {
        if self.kind == Kind::Count { COUNTDOWN } else { PROMPT }
    }

    fn over(&self) -> bool {
        self.since.elapsed() >= self.time()
    }
}

/// The same question for a view.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    /// The key of the program, by which the views name it, and its full name.
    pub key: &'static str,
    pub app: &'static str,
    /// All of a browser's audio is heard, not only the call.
    pub browser: bool,
    pub kind: Kind,
    pub holds: bool,
    pub left_ms: u64,
    pub total_ms: u64,
}

/// Gives the sink of a recording. Stage S3 sets the one that its transcriber reads. It gets the id of the meeting.
pub type Consumer = Arc<dyn Fn(&str, Arc<Losses>) -> Result<Sink, Code> + Send + Sync>;
type Preflight = Arc<dyn Fn() -> Result<(), Code> + Send + Sync>;

/// One owner even if a detector, a manual start and voice enrollment race.
#[derive(Default, Clone)]
pub struct Microphone(Arc<AtomicBool>);

pub struct MicrophoneGuard(Microphone);

impl Microphone {
    fn busy(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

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
    /// Nothing is recorded yet: only the names of the call windows are read, to know a call that waited on hold.
    pub names_only: bool,
}

/// What the watcher of a call that is only offered calls its meeting.
pub const OFFERED: &str = "offered";

struct Active {
    source: Source,
    losses: Arc<Losses>,
    missing_microphone: bool,
    /// None while the recording waits on hold: the call that is answered has it.
    microphone: Option<MicrophoneGuard>,
    id: String,
    started: Instant,
    paused: Option<Instant>,
    paused_before: Duration,
    /// The program that started it, so the recording ends with its call.
    app: Option<&'static KnownApp>,
    /// The times when it waited, on the meeting clock.
    pauses: Vec<Pause>,
    /// Its call in the book.
    call: Option<calls::Key>,
    /// The call that paused it, when it was not the person: it goes on by itself when that call is over.
    held_by: Option<calls::Key>,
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

    fn view(&self) -> Recording {
        Recording {
            id: self.id.clone(),
            seconds: self.seconds(),
            microphone_only: matches!(self.source, Source::Microphone(_)),
            partial: self.losses.large(),
            // Meetings::recording adds the current writer state to this capture snapshot.
            transcription_interrupted: false,
            first_loss_ms: self.losses.first_ms(),
            paused: self.paused.is_some(),
            held: self.held_by.is_some(),
            pauses: self.pauses.clone(),
            warning: self.warning,
            input: self.input.as_ref().map(|(name, _)| name.clone()),
            app: self.app.map(|app| app.name),
            browser: self.app.is_some_and(|app| app.browser),
            suggested_title: None,
            title: None,
            title_suggested: false,
        }
    }
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

#[derive(Default)]
struct Shared {
    detecting: bool,
    recording: Option<Active>,
    /// The recordings whose call waits while another one is recorded, in the order they were left.
    held: Vec<Active>,
    offer: Option<Offer>,
    error: Option<Code>,
    /// The sessions in a row that ended by themselves or did not open while detection was on (`Recorder::reopen`).
    failures: usize,
    /// The programs with audio open, as the thread saw them last. `None` until the first list.
    processes: Option<Vec<crate::platform::AudioProcess>>,
    /// "Grabar" is starting: the thread stays up, to read the list of programs and to take the capture.
    probing: usize,
    /// The thread stays up until then after the sources were listed, so the start that follows reuses the helper and its list.
    keep_until: Option<Instant>,
    /// The programs seen in a call since the app started, which outlives the thread.
    calls: detect::Calls,
    /// The names of the call windows that were read last, and the recording they were read for.
    windows: Option<(String, Vec<String>)>,
}

enum Control {
    Detecting(bool),
    Capture,
    Stop,
    /// The app closes: the recordings on hold end too.
    StopAll,
    Pause(bool),
    Answer(bool),
    /// Goes back to a recording on hold; the one that runs waits instead.
    Take(String),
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

/// The programs whose windows are read for a call, and which of them are browsers.
fn window_ids(app: &KnownApp) -> (Vec<String>, Vec<String>) {
    (app.ids(), if app.browser { app.ids() } else { Vec::new() })
}

impl Recorder {
    pub fn new(audio: Arc<dyn MeetingAudio>, vault: Arc<Vault>) -> Arc<Self> {
        Arc::new(Self {
            audio,
            vault,
            // Until the transcriber exists, the frames of a recording go nowhere.
            consumer: Mutex::new(Arc::new(|_, _| Ok(sync_channel(capture::QUEUE).0))),
            microphone: Microphone::default(),
            preflight: Mutex::new(Arc::new(|| Ok(()))),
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
        self.shared.lock().unwrap().recording.as_ref().map(Active::view)
    }

    /// The recordings that wait while another call is recorded, the last one left first.
    pub fn held(&self) -> Vec<Recording> {
        self.shared.lock().unwrap().held.iter().rev().map(Active::view).collect()
    }

    /// The question that waits for the person, for a view.
    pub fn prompt(&self) -> Option<Prompt> {
        self.shared.lock().unwrap().offer.as_ref().map(|offer| Prompt {
            key: offer.app.key,
            app: offer.app.name,
            browser: offer.app.browser,
            kind: offer.kind,
            holds: offer.holds,
            left_ms: millis(offer.time().saturating_sub(offer.since.elapsed())),
            total_ms: millis(offer.time()),
        })
    }

    /// Whether a call window of a program is open now, as the watcher of the meeting window sees it. A program may keep
    /// its microphone after the call (Teams does), so the audio alone cannot tell the end: once a call window was seen,
    /// its absence for `END_GRACE` ends the recording (`Engine::timers`).
    /// `names` are what its call windows say, or none when they cannot be read: they tell a call on hold from one that ended.
    pub fn call_window(&self, meeting: &str, open: bool, names: Vec<String>) {
        let mut shared = self.shared.lock().unwrap();
        shared.windows = Some((meeting.to_owned(), names));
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
        let offered = self.shared.lock().unwrap().offer.filter(|offer| offer.holds && offer.app.shares);
        if let Some(offer) = offered {
            let (apps, browsers) = window_ids(offer.app);
            return Some(Watching { id: OFFERED.into(), apps, browsers, at_ms: 0, names_only: true });
        }
        self.watching_recording()
    }

    /// `watching`, and never the call that is only offered.
    pub fn watching_recording(&self) -> Option<Watching> {
        let shared = self.shared.lock().unwrap();
        let active = shared.recording.as_ref().filter(|active| active.paused.is_none() && matches!(active.source, Source::Apps(_)))?;
        let app = active.app.filter(|app| app.shares)?;
        let (apps, browsers) = window_ids(app);
        Some(Watching { id: active.id.clone(), apps, browsers, at_ms: millis(active.started.elapsed()), names_only: false })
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
            shared.failures = 0;
        }
        if on || self.control.lock().unwrap().is_some() {
            self.send(Control::Detecting(on));
        }
    }

    /// Starts a recording of the meeting that `source` names. Only the person at this device may ask: the caller
    /// checks that (`Access::LocalOnly`). The vault opens first, which may ask for Touch ID.
    pub fn start(self: &Arc<Self>, source: Source, app: Option<&'static KnownApp>) -> Result<Recording, Code> {
        self.prepare(&source, app, None)?;
        // The recording as it began, read before the capture starts: a capture that fails at once ends it on the thread
        // of the engine, which may run first, and the start that worked must not answer that the recorder is busy.
        let recording = self.recording().ok_or(BUSY)?;
        self.send(Control::Capture);
        Ok(recording)
    }

    /// A probe opens no audio inputs. The helper reports programs, never the contents of their windows.
    pub fn sources(self: &Arc<Self>) -> Vec<MeetingSource> {
        self.with_sources(|sources| {
            // While the probe still counts: a thread that saw neither would end between the two.
            self.shared.lock().unwrap().keep_until = Some(Instant::now() + KEEP);
            sources
        })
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
        let started_at = u64::try_from(chrono::Local::now().timestamp()).unwrap_or(0);
        self.vault.create_meeting(Meta {
            title: super::title_at(None, started_at),
            started_at,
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
        if self.recording().is_some() {
            self.send(Control::StopAll);
        }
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

    /// The answer to the question about a call.
    pub fn answer(self: &Arc<Self>, record: bool) {
        self.send(Control::Answer(record));
    }

    /// Goes back to a recording that waits on hold.
    pub fn take(self: &Arc<Self>, meeting: &str) -> Result<(), Code> {
        if !self.shared.lock().unwrap().held.iter().any(|active| active.id == meeting) {
            return Err("meetingNoRecording");
        }
        self.send(Control::Take(meeting.to_owned()));
        Ok(())
    }

    /// Opens the vault, creates the meeting, and makes it the recording. Nothing is captured yet, unless a count heard it
    /// from `since` on.
    fn prepare(&self, source: &Source, app: Option<&'static KnownApp>, since: Option<Instant>) -> Result<(), Code> {
        let microphone = self.microphone.acquire()?;
        let settings = self.settings();
        let check = self.preflight.lock().unwrap().clone();
        check()?;
        let allowed = match self.audio.microphone_access() {
            crate::platform::MicrophoneAccess::NotAsked => self.audio.request_microphone(),
            crate::platform::MicrophoneAccess::Allowed => true,
            crate::platform::MicrophoneAccess::Denied => false,
        };
        if !allowed && matches!(source, Source::Microphone(_)) {
            return Err("meetingsMicrophoneDenied");
        }
        // The guard first: a vault that opens for this recording only would lock on the next tick without it.
        let guard = self.vault.recording();
        self.vault.unlock_to_record(settings.require_touch_id)?;
        let now = chrono::Local::now() - chrono::Duration::from_std(since.map_or(Duration::ZERO, |since| since.elapsed())).unwrap_or_default();
        let started_at = u64::try_from(now.timestamp()).unwrap_or(0);
        let meta = Meta {
            title: super::title_at(app.map(|app| app.key), started_at),
            started_at,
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
            id, source: source.clone(), losses, missing_microphone: !allowed, microphone: Some(microphone), started: since.unwrap_or_else(Instant::now), call: None, held_by: None,
            paused: None, paused_before: Duration::ZERO, pauses: Vec::new(), app, warning: None, input: None,
            call_seen: false, call_closed: None, _guard: guard,
        });
        drop(shared);
        self.host().changed();
        Ok(())
    }

    /// After a session that failed: detection stays on, and opens another one after a wait. True when the person must
    /// hear of the failure: a recording lost its audio (`cut`), nothing tries again, or it keeps failing.
    fn reopen(self: &Arc<Self>, code: Code, cut: bool) -> bool {
        let (wait, tell) = {
            let mut shared = self.shared.lock().unwrap();
            shared.offer = None;
            if !shared.detecting {
                shared.error = Some(code);
                return true;
            }
            shared.failures += 1;
            let tell = cut || shared.failures == REOPEN_TOLD;
            if tell {
                shared.error = Some(code);
            }
            (REOPEN[(shared.failures - 1).min(REOPEN.len() - 1)], tell)
        };
        let this = self.clone();
        thread::spawn(move || {
            thread::sleep(wait);
            // Turned off meanwhile, or a recording already opened a session: nothing to do.
            if this.detecting() && this.control.lock().unwrap().is_none() {
                this.send(Control::Detecting(true));
            }
        });
        tell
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
    /// Where the meeting clock was when the pause began.
    paused_at: Option<u64>,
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

/// What the count before an automatic recording heard: memory only, and gone if the person says no.
struct Counting {
    call: calls::Key,
    since: Instant,
    pipeline: Pipeline,
    echo_broken: bool,
    signals: Vec<Signal>,
}

struct Engine {
    recorder: Arc<Recorder>,
    session: Box<dyn AudioSession>,
    book: Book,
    counting: Option<Counting>,
    /// The writers of the recordings on hold, by meeting (`Shared::held`).
    held: HashMap<String, Live>,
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
        let opened = Instant::now();
        let mut steady = false;
        let mut engine = Engine { recorder, session, book: Book::default(), counting: None, held: HashMap::new(), processes: Vec::new(), route: Route::default(), live: None };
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
            if !steady && opened.elapsed() >= STEADY {
                steady = true;
                engine.steady();
            }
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

    /// The session holds: what failed before is over.
    fn steady(&self) {
        let told = {
            let mut shared = self.recorder.shared.lock().unwrap();
            let told = shared.failures > 0 && shared.error.take().is_some();
            shared.failures = 0;
            told
        };
        if told {
            self.recorder.host().changed();
        }
    }

    /// The session did not open: the recording that waits for it ends, and the tool says why.
    fn failed(recorder: &Arc<Recorder>, code: Code, controls: &Receiver<Control>) {
        crate::journal::event("meeting", &[("part", "open".into()), ("code", code.into())]);
        let abandoned = {
            let mut shared = recorder.shared.lock().unwrap();
            let abandoned = shared.recording.take();
            // Together, so nobody sees a recording that went away with no reason.
            if abandoned.is_some() {
                shared.error = Some(code);
            }
            abandoned
        };
        let cut = abandoned.is_some();
        // A meeting that never heard anything is not kept.
        if let Some(active) = abandoned {
            let _ = recorder.vault.delete(&active.id);
        }
        *recorder.control.lock().unwrap() = None;
        while controls.try_recv().is_ok() {}
        if recorder.reopen(code, cut) {
            recorder.host().warn(code);
        }
        recorder.host().changed();
    }

    fn idle(&self) -> bool {
        let shared = self.recorder.shared.lock().unwrap();
        !shared.detecting && shared.recording.is_none() && shared.held.is_empty() && shared.probing == 0 && shared.keep_until.is_none_or(|until| Instant::now() >= until)
    }

    fn fail(&mut self, code: Code) {
        crate::journal::event("meeting", &[("part", "capture".into()), ("code", code.into())]);
        let cut = {
            let mut shared = self.recorder.shared.lock().unwrap();
            let cut = shared.recording.is_some() || !shared.held.is_empty();
            if cut {
                shared.error = Some(code);
            }
            cut
        };
        self.withdraw();
        self.end();
        while self.unhold(None) {
            self.end();
        }
        *self.recorder.control.lock().unwrap() = None;
        if self.recorder.reopen(code, cut) {
            self.recorder.host().warn(code);
        }
        self.recorder.host().changed();
    }

    fn control(&mut self, control: Control) {
        match control {
            Control::Detecting(on) => {
                self.book.forget_answers();
                if on {
                    // A call that already runs is in the last list, and the helper sends a list again only when it
                    // changes: look at it now, or that call waits for another program to come or go.
                    self.detect();
                } else {
                    self.withdraw();
                }
            }
            Control::Probe => {}
            Control::Capture => {
                self.withdraw();
                self.capture(None);
            }
            Control::Stop => {
                self.end();
                self.follow();
            }
            Control::StopAll => {
                self.withdraw();
                self.end();
                while self.unhold(None) {
                    self.end();
                }
            }
            Control::Pause(paused) => self.pause(paused),
            Control::Answer(yes) => self.answer(yes),
            Control::Take(meeting) => {
                if self.recorder.shared.lock().unwrap().held.iter().any(|active| active.id == meeting) {
                    self.withdraw();
                    let call = self.recorder.shared.lock().unwrap().held.iter().find(|active| active.id == meeting).and_then(|active| active.call);
                    self.leave(call);
                    self.hold();
                    self.unhold(Some(&meeting));
                    self.pause(false);
                }
            }
        }
    }

    /// The person answered the question about a call.
    fn answer(&mut self, yes: bool) {
        let offer = self.recorder.shared.lock().unwrap().offer.take();
        let Some(offer) = offer else { return self.recorder.host().withdraw() };
        self.recorder.host().withdraw();
        let Waiting { key, app, doubt } = offer.call;
        if yes {
            self.book.settle(key);
            return self.record(app, key);
        }
        self.discard();
        match doubt {
            // "Es la misma": the recording goes on with it.
            Some(is) => self.book.join(key, is),
            None => self.book.settle(key),
        }
        self.recorder.host().changed();
        self.follow();
    }

    /// Takes the question away with no answer to it.
    fn withdraw(&mut self) {
        self.discard();
        if self.recorder.shared.lock().unwrap().offer.take().is_some() {
            self.recorder.host().withdraw();
            self.recorder.host().changed();
        }
    }

    /// Forgets what a count heard.
    fn discard(&mut self) {
        if self.counting.take().is_some() {
            let _ = self.session.send(Command::Stop);
        }
    }

    /// Asks about a call, or counts down to its recording.
    fn offer(&mut self, call: Waiting, now: Instant) {
        // The settings come from the app, which holds its own lock: never ask for them under ours.
        let auto = self.recorder.settings().on_start == OnStart::Record;
        let kind = if call.doubt.is_some() { Kind::Separate } else if auto { Kind::Count } else { Kind::Ask };
        if call.doubt.is_none() {
            // The recording that runs gives way: its call is over, or waits on hold.
            self.leave(Some(call.key));
        }
        let holds = self.recorder.recording().is_some_and(|recording| recording.held);
        let offer = Offer { app: call.app, kind, holds, since: now, call };
        self.recorder.shared.lock().unwrap().offer = Some(offer);
        if kind == Kind::Count {
            self.count(call);
        }
        self.recorder.host().ask(&offer);
        self.recorder.host().changed();
    }

    /// Hears the call while the count runs, so its first words are not lost if it is recorded. Nothing asks for the
    /// microphone here, and while something else uses it (the voice of the person) the count hears nothing.
    fn count(&mut self, call: Waiting) {
        // A recording that waits keeps the microphone until this call takes its place.
        let taken = self.recorder.recording().map_or_else(|| self.recorder.microphone.busy(), |recording| !recording.paused);
        if taken || self.recorder.audio.microphone_access() != crate::platform::MicrophoneAccess::Allowed {
            return;
        }
        let (pipeline, echo_broken) = self.pipeline(true);
        if self.session.send(Command::Capture(Source::Apps(call.app.ids()))).is_ok() {
            self.counting = Some(Counting { call: call.key, since: Instant::now(), pipeline, echo_broken, signals: Vec::new() });
        }
    }

    /// The pipeline of a recording, of the `call` of a program or of whatever is heard.
    fn pipeline(&self, call: bool) -> (Pipeline, bool) {
        let (canceller, echo_broken): (Box<dyn EchoCanceller>, bool) = match self.recorder.audio.echo_canceller() {
            Ok(canceller) => (canceller, false),
            // A device where the engine cannot start still records. A little echo is better than no recording.
            Err(_) => (Box::new(Passthrough), true),
        };
        let mut pipeline = Pipeline::new(canceller, call);
        pipeline.set_route(self.route);
        (pipeline, echo_broken)
    }

    /// The call of the recording that runs, and whether it is there now.
    fn current(&self) -> Option<(calls::Key, bool)> {
        let key = self.recorder.shared.lock().unwrap().recording.as_ref().and_then(|active| active.call)?;
        Some((key, self.book.sounds(key)))
    }

    /// The call `by` takes the place of the recording that runs: it ends when its own call did, and waits otherwise.
    fn leave(&mut self, by: Option<calls::Key>) {
        if self.current().is_some_and(|(_, sounds)| !sounds) {
            return self.end();
        }
        // One that the person paused stays paused: it never goes on by itself.
        let runs = {
            let mut shared = self.recorder.shared.lock().unwrap();
            shared.recording.as_mut().filter(|active| active.paused.is_none()).map(|active| active.held_by = by).is_some()
        };
        if runs {
            self.set_paused(true);
        }
    }

    /// Puts the recording that runs away with its writer, so another one can take its place.
    fn hold(&mut self) {
        let Some(live) = self.live.take() else { return self.end() };
        // Its model may go: nothing comes for a while.
        Self::emit(&live.sink, &live.losses, vec![Signal::Held]);
        let mut shared = self.recorder.shared.lock().unwrap();
        if let Some(mut active) = shared.recording.take() {
            active.microphone = None;
            self.held.insert(active.id.clone(), live);
            shared.held.push(active);
        }
    }

    /// Brings a recording on hold back as the current one, still paused: `meeting`, or the last one left. False when none
    /// waits, or another one runs.
    fn unhold(&mut self, meeting: Option<&str>) -> bool {
        let mut shared = self.recorder.shared.lock().unwrap();
        if shared.recording.is_some() {
            return false;
        }
        let at = match meeting {
            Some(meeting) => shared.held.iter().position(|active| active.id == meeting),
            None => shared.held.len().checked_sub(1),
        };
        let Some(at) = at else { return false };
        let mut active = shared.held.remove(at);
        active.microphone = self.recorder.microphone.acquire().ok();
        self.live = self.held.remove(&active.id);
        // The headphones may have come or gone while it waited.
        if let Some(live) = self.live.as_mut() {
            live.pipeline.set_route(self.route);
        }
        shared.recording = Some(active);
        drop(shared);
        self.recorder.host().changed();
        true
    }

    /// The recording that another call paused goes on once that call is gone and its own is there.
    fn follow(&mut self) {
        let back = {
            let shared = self.recorder.shared.lock().unwrap();
            let runs = shared.recording.as_ref().is_some_and(|active| active.held_by.is_none());
            if shared.offer.is_some() || runs {
                return;
            }
            let ready = |active: &&Active| active.held_by.is_some_and(|by| !self.book.sounds(by)) && active.call.is_some_and(|key| self.book.sounds(key));
            shared.recording.iter().chain(shared.held.iter().rev()).find(ready).map(|active| active.id.clone())
        };
        let current = self.recorder.recording().map(|recording| recording.id);
        match back {
            Some(back) => {
                if current.as_ref() != Some(&back) {
                    if current.is_some() {
                        self.hold();
                    }
                    self.unhold(Some(&back));
                }
                self.pause(false);
            }
            // Nothing sounds yet: the last one left is shown, paused.
            None if current.is_none() => {
                self.unhold(None);
            }
            None => {}
        }
    }

    /// What the names of the call windows, the time, and the question that waits change now.
    fn step(&mut self) {
        let now = Instant::now();
        let (read, watched) = {
            let mut shared = self.recorder.shared.lock().unwrap();
            let offered = shared.offer.as_ref().filter(|offer| offer.holds).map(|offer| (OFFERED.to_owned(), offer.call.key));
            let watched = offered.or_else(|| shared.recording.as_ref().filter(|active| active.paused.is_none()).and_then(|active| Some((active.id.clone(), active.call?))));
            (shared.windows.take(), watched)
        };
        let mut turns = Vec::new();
        match (read, watched) {
            (Some((meeting, names)), Some((id, key))) if meeting == id => turns.extend(self.book.windows(now, key, names)),
            (_, None) => self.book.unread(),
            _ => {}
        }
        turns.extend(self.book.expire(now, &self.recorder.shared.lock().unwrap().calls));
        for turn in turns {
            match turn {
                Turn::Same { key, is } => {
                    // The call that was being offered is the one that waited.
                    if self.offered() == Some(key) {
                        self.withdraw();
                    }
                    let mut shared = self.recorder.shared.lock().unwrap();
                    let shared = &mut *shared;
                    for active in shared.recording.iter_mut().chain(&mut shared.held) {
                        if active.call == Some(is) && active.held_by.is_some() {
                            active.held_by = Some(key);
                        }
                    }
                }
                Turn::Over { key } => self.over(key),
            }
        }
        // The call and its window went: there is nothing to wait for.
        let closed = self.recorder.shared.lock().unwrap().recording.as_ref().is_some_and(|active| {
            active.paused.is_none() && active.call_closed.is_some_and(|since| {
                let quiet = active.call.and_then(|key| self.book.quiet_for(key, now)).unwrap_or_default();
                since.elapsed() >= END_GRACE || (since.elapsed() >= END_SOON && quiet >= END_SOON)
            })
        });
        if closed {
            self.end();
        }
        self.settle_offer(now);
        self.follow();
    }

    fn offered(&self) -> Option<calls::Key> {
        self.recorder.shared.lock().unwrap().offer.as_ref().map(|offer| offer.call.key)
    }

    /// Ends the recording of a call that is over.
    fn over(&mut self, key: calls::Key) {
        if self.offered() == Some(key) {
            self.withdraw();
        }
        let (current, held) = {
            let shared = self.recorder.shared.lock().unwrap();
            let is = |active: &Active| active.call == Some(key);
            (shared.recording.as_ref().is_some_and(is), shared.held.iter().filter(|active| is(active)).map(|active| active.id.clone()).collect::<Vec<_>>())
        };
        if current {
            self.end();
        }
        for meeting in held {
            self.end_held(&meeting);
        }
    }

    /// Looks after the question that waits, or asks the next one.
    fn settle_offer(&mut self, now: Instant) {
        let offer = {
            let shared = self.recorder.shared.lock().unwrap();
            // The person just started a recording, and its `Control::Capture` is on the way: that one takes the place of the
            // question, so a count that ends in between never records over it.
            if shared.recording.is_some() && self.live.is_none() {
                return;
            }
            shared.offer
        };
        if let Some(offer) = offer {
            if !self.book.sounds(offer.call.key) {
                self.withdraw();
            } else if offer.over() {
                self.answer(offer.kind == Kind::Count);
            }
            return;
        }
        let Some(call) = self.book.waiting(now) else { return };
        let (detecting, follows) = {
            let shared = self.recorder.shared.lock().unwrap();
            // A recording that follows no call (all the audio, or the microphone alone) is the person's own: nothing cuts it.
            (shared.detecting, shared.recording.as_ref().is_none_or(|active| active.call.is_some()))
        };
        match (detecting, follows) {
            (true, true) => self.offer(call, now),
            (_, false) => self.book.settle(call.key),
            // Nobody asks, but the recording of one call never goes on into another.
            (false, true) => {
                if call.doubt.is_none() && self.recorder.recording().is_some_and(|recording| recording.app == Some(call.app.name)) {
                    self.leave(Some(call.key));
                    self.book.settle(call.key);
                }
            }
        }
    }

    /// Begins the capture of a recording that `prepare` made. `counted` is what the count before it heard.
    fn capture(&mut self, counted: Option<Counting>) {
        // The session owns its source even if stop and start requests cross in flight.
        let (id, losses, source, missing) = match self.recorder.shared.lock().unwrap().recording.as_ref() {
            Some(active) if self.live.is_none() => (active.id.clone(), active.losses.clone(), active.source.clone(), active.missing_microphone),
            _ => return,
        };
        let heard = counted.is_some();
        let (pipeline, echo_broken, signals) = match counted {
            Some(counted) => (counted.pipeline, counted.echo_broken, counted.signals),
            None => {
                let (pipeline, echo_broken) = self.pipeline(matches!(source, Source::Apps(_)));
                (pipeline, echo_broken, Vec::new())
            }
        };
        let consumer = self.recorder.consumer.lock().unwrap().clone();
        let sink = match consumer(&id, losses.clone()) {
            Ok(sink) => sink,
            Err(code) => return self.fail(code),
        };
        // The count hears the same source already.
        if !heard && self.session.send(Command::Capture(source)).is_err() {
            return self.fail("meetingAudioFailed");
        }
        Self::emit(&sink, &losses, signals);
        self.live = Some(Live { losses, failed: None, warned: None, missing_at_pause: [false; 2], notified: false, missing: [missing.then_some(0), None], pipeline, sink, resuming: false, paused_at: None, echo_warned: echo_broken, hearing: Hearing::new(Instant::now()), meter: Meter::new(Instant::now()) });
        if echo_broken {
            self.warn(WARN_ECHO);
        }
        if self.route.microphone_is_cut() {
            self.warn(WARN_MICROPHONE_CUT);
        }
        self.recognize();
    }

    /// Starts a recording of a call of a program. The one that runs waits on hold, or ends if its call did.
    fn record(&mut self, app: &'static KnownApp, call: calls::Key) {
        let since = self.counting.as_ref().filter(|counting| counting.call == call).map(|counting| counting.since);
        self.leave(Some(call));
        if self.recorder.recording().is_some() {
            self.hold();
        }
        match self.recorder.prepare(&Source::Apps(app.ids()), Some(app), since) {
            Ok(()) => {
                if let Some(active) = self.recorder.shared.lock().unwrap().recording.as_mut() {
                    active.call = Some(call);
                }
                let counted = self.counting.take();
                self.capture(counted);
            }
            Err(code) => {
                self.discard();
                self.recorder.host().warn(code);
                self.unhold(None);
            }
        }
    }

    /// Ties the recording that the person started to the call of its program.
    fn recognize(&mut self) {
        let mut shared = self.recorder.shared.lock().unwrap();
        if let Some(active) = shared.recording.as_mut().filter(|active| active.call.is_none()) {
            active.call = active.app.map(|app| self.book.follow(Instant::now(), app));
        }
    }

    fn pause(&mut self, paused: bool) {
        // From here on the pause is the person's, and going on is what they asked for.
        if let Some(active) = self.recorder.shared.lock().unwrap().recording.as_mut() {
            active.held_by = None;
        }
        self.set_paused(paused);
        self.recorder.host().changed();
    }

    fn set_paused(&mut self, paused: bool) {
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
            // A pause taken back before anything was heard goes on as one.
            live.paused_at.get_or_insert(at_ms);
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
                if let Some(counting) = self.counting.as_mut() {
                    return counting.signals.extend(counting.pipeline.push(channel, at_ns, &samples));
                }
                let Some(live) = self.live.as_mut() else { return };
                if self.recorder.shared.lock().unwrap().recording.as_ref().is_some_and(|active| active.paused.is_some()) {
                    return;
                }
                let mut signals = Vec::new();
                if std::mem::take(&mut live.resuming) {
                    let at_ms = live.pipeline.clock_ms(at_ns);
                    signals.push(Signal::Resumed { at_ms });
                    if let Some(start_ms) = live.paused_at.take().filter(|start| at_ms > *start) {
                        if let Some(active) = self.recorder.shared.lock().unwrap().recording.as_mut() {
                            active.pauses.push(Pause { start_ms, end_ms: at_ms });
                        }
                    }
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
                if let Some(counting) = self.counting.as_mut() {
                    counting.pipeline.set_route(route);
                }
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
                let quiet = self.quiet();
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
                    if !quiet {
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

    /// The book reads the list again.
    fn detect(&mut self) {
        let mut shared = self.recorder.shared.lock().unwrap();
        shared.calls.learn(&self.processes);
        self.book.look(Instant::now(), &self.processes, &shared.calls);
        drop(shared);
        if self.live.is_some() {
            self.recognize();
        }
    }

    /// The call that is recorded is not there now: it may be over.
    fn quiet(&self) -> bool {
        self.current().is_some_and(|(_, sounds)| !sounds)
    }

    fn timers(&mut self) {
        self.step();
        self.warn_unrecovered();
        if let Some(live) = &mut self.live {
            if !live.notified && live.losses.large() {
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
        let quiet = self.quiet();
        let Some(live) = self.live.as_mut() else { return };
        if live.failed.is_none_or(|(since, _)| since.elapsed() < RECOVER_GRACE) {
            return;
        }
        let running = self.recorder.shared.lock().unwrap().recording.as_ref().is_some_and(|active| active.paused.is_none() && active.call_closed.is_none());
        if !running {
            return;
        }
        let Some((_, code)) = live.failed.take() else { return };
        if !quiet {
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
        let Some(live) = self.live.take() else {
            // A recording that never started its capture heard nothing, so its meeting is not kept.
            let abandoned = self.recorder.shared.lock().unwrap().recording.take();
            if let Some(active) = abandoned {
                let _ = self.recorder.vault.delete(&active.id);
                self.recorder.host().changed();
            }
            return;
        };
        // A count has the capture already: it is for the next call.
        if self.counting.is_none() {
            let _ = self.session.send(Command::Stop);
        }
        // Publish idle only once the metadata is sealed and the microphone can be acquired again.
        if let Some(active) = self.recorder.recording() {
            self.seal(live, &active);
            self.recorder.shared.lock().unwrap().recording = None;
        }
        self.recorder.host().changed();
    }

    /// Ends a recording on hold: its call is over.
    fn end_held(&mut self, meeting: &str) {
        let Some(live) = self.held.remove(meeting) else { return };
        let Some(active) = self.recorder.held().into_iter().find(|active| active.id == meeting) else { return };
        self.seal(live, &active);
        self.recorder.shared.lock().unwrap().held.retain(|active| active.id != meeting);
        self.recorder.host().changed();
    }

    /// The last frames of a recording go to its writer, and the meeting keeps its length.
    fn seal(&self, mut live: Live, active: &Recording) {
        let signals = live.pipeline.finish();
        for start in live.missing.into_iter().flatten() {
            // A channel that failed as the recording ended leaves no span: nothing was missed after it.
            if live.pipeline.heard_ms() > start {
                live.losses.record(Reason::Capture, start, live.pipeline.heard_ms());
            }
        }
        Self::emit(&live.sink, &live.losses, signals);
        if let Err(code) = self.recorder.vault.edit_meta(&active.id, |meta| {
            meta.seconds = active.seconds;
            meta.pauses = active.pauses.clone();
            // Covers even a reader or writer that failed to start. The writer adds any later gaps.
            meta.losses = live.losses.snapshot();
        }) {
            self.recorder.host().warn(code);
        }
        // Last: the writer ends on it, and the final summary weighs the losses against the length of the meeting.
        Self::emit(&live.sink, &live.losses, vec![Signal::Ended { at_ms: live.pipeline.heard_ms() }]);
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
