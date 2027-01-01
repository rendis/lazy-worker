//! Transcription and speakers (stage S3): from the stream of a recording to the segments of its transcript.
//!
//! ```text
//! recorder --Signal--> reader thread --Chunk--> writer thread --Segment--> vault (sealed) + event to the webview
//!                      (chunker per channel)    (model helper, voices)
//! ```
//!
//! The transcript has three layers:
//!
//! 1. Provisional text (the sliding window of whisper.cpp's `stream` example): while a chunk is still open, the reader
//!    hands the writer its audio so far every `STEP_MS` of speech (all of it: a chunk is under `GLANCE_MAX_MS`), and the
//!    helper reads it quickly (`Listening::hear_now`) with no voices and no change of the channel's language. The
//!    words go to the views as `Event::Partial` and are replaced by the next one, then by the final segments of the same
//!    chunk. They live in memory only: no vault, no log, nothing but the event. One model context serves both, and a
//!    glance is only sent when the writer has nothing else to do and has rested as long as the last glance took (at most
//!    half of the time goes to glances), so the final text never waits for more than one.
//! 2. Final text per chunk: `chunker` merges the speech of each channel into chunks of 10–28 s, which the helper writes
//!    down with its words in time. The segments replace the provisional text of their chunk in place.
//! 3. The end-of-meeting pass (`improve`, `repass`): the whole meeting read again from its audio, which only
//!    exists sealed with a key in memory while the meeting is processed (`audio`), then deleted.
//!
//! - `chunker`: cuts each channel into chunks under 30 s. Silence never reaches the model.
//! - the model helper (`platform::Transcriber`): Cohere Transcribe writes the chunk down in the language that its channel speaks, and for
//!   the meeting channel it also separates the voices of the chunk and measures each (`voices`).
//! - `speakers`: who speaks when in the meeting channel, over all of the meeting (offline diarization in a helper of its
//!   own, run again from time to time and when the recording ends). Each run relabels the phrases so far, and a new
//!   phrase takes the speaker that sounds most like it. Its voices are `v1`, `v2`, ... for the whole meeting.
//! - `voices`: the voices of one chunk, measured by the model helper. Before the first diarization, and on a device
//!   without the speaker models, they name the voices with pyannote's published clustering, and one final pass over every
//!   embedding fixes the live labels when the recording ends. They are the voiceprints of the meeting either way. The
//!   microphone is `you` unless a voice there is clearly someone else.
//! - Each phrase becomes a `Segment` with an id that never changes (1, 2, 3, ... in the order that the writer finishes
//!   them) and times on the meeting clock. It is appended to the vault at once, then announced to the webview as an
//!   `Event` (text for the live view, shown as text only). No log, title or notification ever holds it.
//!
//! The audio lives in memory from the recorder to the helper, and in the sealed file of `audio` until the meeting is
//! processed. The queue of chunks is bounded: a writer that falls behind (a slow device) drops the chunks it cannot hold
//! and says `behind`, never takes memory.
//! The speaker ids are `you` for the person at the device, and `v1`, `v2`, ... for the voices of the meeting; the
//! segments are in the order of the writer, and the vault returns them sorted by time.

pub mod audio;
pub mod chunker;
pub mod keep;
mod repass;
mod tracks;
mod witness;
pub mod speakers;
pub mod voices;

use super::{
    capture::{losses::{worth_note, Losses, Reason}, Frame, Signal, Sink, Speaker, QUEUE},
    models::ModelStore,
    naming::Naming,
    recorder::Consumer,
    settings::Settings,
    vault::{RecordingGuard, Segment, Vault, Voiceprint, LOCKED},
};
#[cfg(test)]
use crate::platform::Language;
use meetings_wire::{speaking, Phrase};
use meetings_wire::{sew, unspaced};
use crate::platform::{Code, Heard, Listening, ModelFiles, Speakers, Transcriber, TRANSCRIPTION_MODEL, Turn};
use super::diagnostics;
use chunker::{Chunk, Chunker};
use speakers::{Diarist, Feed, Refresh, SpeakerFiles};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// The id of the person at this device in a segment.
pub const YOU: &str = "you";
/// Chunks that wait for the writer: about 16 minutes of speech. More are dropped.
const WAITING: usize = 32;

/// What the live view hears of the transcription of a meeting.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    /// `loading` while the models start, `ready` when the first chunk can be written, `behind` when chunks are dropped,
    /// `unavailable` when the models cannot run (the reason went to the person as a warning), `improving` while the
    /// end-of-meeting pass reads the meeting again, `done` or `incomplete` after the last.
    State { meeting: String, state: &'static str },
    Segments { meeting: String, segments: Vec<Segment> },
    /// The words of the phrase that a channel is saying now, provisional: each one replaces the one before it, and an
    /// empty `text` clears it (the final segments came, or the phrase was nothing). `channel` is `you` (the microphone) or
    /// `others`; `speaker` is the voice that spoke last in `others`. `since_ms` is where the phrase starts on the
    /// meeting clock. Never stored, never logged: a view shows it as text.
    #[serde(rename_all = "camelCase")]
    Partial { meeting: String, channel: &'static str, speaker: Option<String>, text: String, since_ms: u64 },
    /// The end-of-meeting pass replaced the whole transcript: `segments` is every line now, and a line of the view that is
    /// not among them is gone (its citations point to one of these, `Vault::replace_transcript`).
    Replaced { meeting: String, segments: Vec<Segment> },
}

/// What the writer is asked to do: write a chunk down, read a phrase quickly, or forget the provisional text of a channel.
enum Job {
    /// A chunk to write down, whether only the person can be in it (`Frame::personal`), and when the reader handed it over (for
    /// the diagnostics of a copy that is not a release).
    Final(Speaker, Chunk, bool, Instant),
    Glance(Glance),
    Closed(Speaker),
    /// Another call is recorded meanwhile: the model goes until audio comes again.
    Rest,
}

/// The audio of a phrase that is still being said.
struct Glance {
    speaker: Speaker,
    start_ms: u64,
    samples: Vec<f32>,
    /// When the reader handed it over.
    queued: Instant,
}

/// A phrase is read quickly when it holds this much speech, and again each `STEP_MS` of speech after that.
const FIRST_MS: usize = 1000;
const STEP_MS: usize = 1500;
/// The most audio of an open chunk that a quick reading takes (its end: the words said last). A chunk is cut at 28 s, so a
/// reading covers all of it and the final text replaces exactly what it showed.
const GLANCE_MAX_MS: usize = 28_000;

/// Recordings and end-of-meeting passes share the same device. The rule (ours): a recording always goes first. An end pass runs
/// only while no recording is live: when one starts, the pass lets its helper go (and its model with it) before its next
/// window, waits until no recording is live, then opens a helper again and goes on from that window. End passes run one at
/// a time, first in first out (`queue`, in the order their recordings ended). So two speech models are never loaded for
/// long (at most the window in hand when a recording starts).
#[derive(Default)]
struct Turns {
    /// Recordings whose audio still comes (from `begin` to the end of the writer's live loop).
    live: Mutex<usize>,
    idle: std::sync::Condvar,
    /// The end passes, in the order they asked: the first one runs, the others wait (`PassTurn`).
    queue: Mutex<std::collections::VecDeque<u64>>,
    moved: std::sync::Condvar,
    tickets: AtomicU64,
}

/// The place of one end pass in `Turns::queue`, until it drops.
struct PassTurn {
    turns: Arc<Turns>,
    ticket: u64,
}

impl Drop for PassTurn {
    fn drop(&mut self) {
        self.turns.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|ticket| *ticket != self.ticket);
        self.turns.moved.notify_all();
    }
}

/// One live recording, until it drops.
struct LiveTurn(Arc<Turns>);

impl Drop for LiveTurn {
    fn drop(&mut self) {
        let mut live = self.0.live.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *live = live.saturating_sub(1);
        self.0.idle.notify_all();
    }
}

impl Turns {
    fn begin(self: &Arc<Self>) -> LiveTurn {
        *self.live.lock().unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        LiveTurn(self.clone())
    }

    fn busy(&self) -> bool {
        *self.live.lock().unwrap_or_else(std::sync::PoisonError::into_inner) > 0
    }

    /// Takes a place at the end of the queue of end passes.
    fn line_up(self: &Arc<Self>) -> PassTurn {
        let ticket = self.tickets.fetch_add(1, Ordering::SeqCst);
        self.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push_back(ticket);
        PassTurn { turns: self.clone(), ticket }
    }

    /// Whether the pass of `turn` is the one that runs.
    fn first(&self, turn: &PassTurn) -> bool {
        self.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner).front() == Some(&turn.ticket)
    }

    /// Waits until the pass of `turn` is first in the queue, or `stop` says it is over. False when it stopped.
    fn wait_first(&self, turn: &PassTurn, stop: impl Fn() -> bool) -> bool {
        let mut queue = self.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while queue.front() != Some(&turn.ticket) {
            if stop() {
                return false;
            }
            queue = self.moved.wait_timeout(queue, TURN_POLL).unwrap_or_else(std::sync::PoisonError::into_inner).0;
        }
        !stop()
    }

    /// Waits until no recording is live, or `stop` says the pass is over. False when it stopped.
    fn wait_idle(&self, stop: impl Fn() -> bool) -> bool {
        let mut live = self.live.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while *live > 0 {
            if stop() {
                return false;
            }
            live = self.idle.wait_timeout(live, TURN_POLL).unwrap_or_else(std::sync::PoisonError::into_inner).0;
        }
        !stop()
    }
}

/// What the reader and the writer share to pace the quick readings.
struct Pace {
    losses: Arc<Losses>,
    /// Jobs sent and not yet done.
    waiting: AtomicUsize,
    /// Milliseconds after `since` before another glance may start.
    rest_until: AtomicU64,
    since: Instant,
    /// When the microphone heard only the person, which the end pass asks too.
    personal: Mutex<Personal>,
}

impl Pace {
    fn ready(&self) -> bool {
        self.waiting.load(Ordering::Acquire) == 0 && self.since.elapsed().as_millis() as u64 >= self.rest_until.load(Ordering::Acquire)
    }

    /// Hears how long a chunk took. Two people may speak at once, so a device that needs more than half of the time of the
    /// speech has none to spare: the quick readings rest for twice the chunk, and the final text keeps up.
    fn heard(&self, chunk_ms: u64, model_ms: u64) {
        if model_ms * 2 > chunk_ms {
            self.rest_until.fetch_max(self.since.elapsed().as_millis() as u64 + chunk_ms * 2, Ordering::AcqRel);
        }
    }
}

type Events = Arc<dyn Fn(Event) + Send + Sync>;
type Warn = Arc<dyn Fn(Code) + Send + Sync>;
type Reading = Arc<dyn Fn() -> Settings + Send + Sync>;
#[cfg(test)]
type TrackObserver = Box<dyn Fn(Option<u32>, u64, &[f32]) + Send + Sync>;
/// Opens the model files for the helper, checked.
pub type Files = Arc<dyn Fn() -> Result<ModelFiles, Code> + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Recovery {
    Waiting,
    Retrying,
}

pub struct Transcription {
    #[cfg(test)]
    observe_track: Option<TrackObserver>,
    transcriber: Arc<dyn Transcriber>,
    vault: Arc<Vault>,
    files: Files,
    /// Whether the models that separate voices are here, and their files. None: the end pass reads only the mix.
    overlap: Option<(Arc<dyn Fn() -> bool + Send + Sync>, Files)>,
    unavailable: Mutex<HashMap<String, Recovery>>,
    settings: Mutex<Reading>,
    events: Mutex<Events>,
    warn: Mutex<Warn>,
    /// Where the names of the voices live (S7): a merged voice speaks as the one it joined, and a voice that sounds like a
    /// known one takes its name.
    naming: Mutex<Option<Arc<Naming>>>,
    /// Who speaks when in the meeting channel, and the files of its models. None keeps the voices of the transcriber.
    speakers: Mutex<Option<(Arc<dyn Speakers>, SpeakerFiles)>>,
    #[cfg(test)]
    used_tracks: Arc<std::sync::atomic::AtomicBool>,
    /// Where the audio of a recording waits, sealed, for the end-of-meeting pass. None: no pass (a test, or a store that
    /// could not be made).
    audio: Mutex<Option<Arc<audio::AudioStore>>>,
    turns: Arc<Turns>,
}

/// Recheck the audio lease while waiting for a turn.
const TURN_POLL: Duration = Duration::from_millis(250);

impl Transcription {
    pub fn with_models(transcriber: Arc<dyn Transcriber>, vault: Arc<Vault>, store: Arc<ModelStore>) -> Arc<Self> {
        let (files, ready) = (store.clone(), store.clone());
        Self::build(transcriber, vault, Arc::new(move || files.open()), Some((Arc::new(move || ready.overlap_ready()), Arc::new(move || store.open_overlap()))))
    }

    #[cfg(test)]
    pub fn new(transcriber: Arc<dyn Transcriber>, vault: Arc<Vault>, files: Files) -> Arc<Self> {
        Self::build(transcriber, vault, files, None)
    }

    fn build(transcriber: Arc<dyn Transcriber>, vault: Arc<Vault>, files: Files, overlap: Option<(Arc<dyn Fn() -> bool + Send + Sync>, Files)>) -> Arc<Self> {
        Arc::new(Self {
            #[cfg(test)]
            observe_track: None,
            transcriber,
            vault,
            files,
            overlap,
            unavailable: Mutex::default(),
            settings: Mutex::new(Arc::new(Settings::default)),
            events: Mutex::new(Arc::new(|_| {})),
            warn: Mutex::new(Arc::new(|_| {})),
            naming: Mutex::new(None),
            speakers: Mutex::new(None),
            #[cfg(test)]
            used_tracks: Arc::default(),
            audio: Mutex::new(None),
            turns: Arc::default(),
        })
    }

    /// Keeps the audio of each recording for the end-of-meeting pass in `store`, until the pass is over.
    pub fn set_audio(&self, store: Arc<audio::AudioStore>) {
        *self.audio.lock().unwrap() = Some(store);
    }

    /// Whether a recording or an end-of-meeting pass still holds audio that a restart would lose.
    pub fn holds_audio(&self) -> bool {
        let store = self.audio.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        store.is_some_and(|store| store.holds_any())
    }

    /// Deletes the audio that a meeting has, if any (the meeting is deleted, or keeps only its summary).
    pub fn forget_audio(&self, meeting: &str) {
        // Also from a writer that panicked (`Cleanup`): a poisoned lock still holds the store.
        let store = self.audio.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(store) = store {
            store.discard(meeting);
        }
    }

    pub fn set_speakers(&self, speakers: Arc<dyn Speakers>, files: SpeakerFiles) {
        *self.speakers.lock().unwrap() = Some((speakers, files));
    }

    pub fn set_naming(&self, naming: Arc<Naming>) {
        *self.naming.lock().unwrap() = Some(naming);
    }

    pub fn set_settings(&self, settings: Reading) {
        *self.settings.lock().unwrap() = settings;
    }

    pub fn set_events(&self, events: Events) {
        *self.events.lock().unwrap() = events;
    }

    /// Where a reason that the person must hear goes (a banner).
    pub fn set_warning(&self, warn: Warn) {
        *self.warn.lock().unwrap() = warn;
    }

    /// The consumer for `Recorder::set_consumer`: each recording gets a reader and a writer thread of its own.
    pub fn consumer(self: &Arc<Self>) -> Consumer {
        let this = self.clone();
        Arc::new(move |meeting: &str, losses| this.begin(meeting, losses))
    }

    pub fn check_files(&self) -> Result<(), Code> {
        (self.files)().map(drop)
    }

    fn begin(self: &Arc<Self>, meeting: &str, losses: Arc<Losses>) -> Result<Sink, Code> {
        // Do not start capturing if even the marker of an unfinished meeting cannot be sealed.
        // The final summary and the formatting are to come until the summaries say they are over (`Summaries::resume`).
        self.vault.edit_meta(meeting, |meta| {
            meta.transcribing = true;
            meta.final_pending = true;
            meta.format_pending = true;
        })?;
        let (signals, incoming) = sync_channel(QUEUE);
        let (work, waiting) = sync_channel(WAITING);
        let pace = Arc::new(Pace { losses, waiting: AtomicUsize::new(0), rest_until: AtomicU64::new(0), since: Instant::now(), personal: Mutex::default() });
        let settings = (self.settings.lock().unwrap().clone())();
        let meeting = meeting.to_owned();
        let meeting_id = meeting.clone();
        let events = self.events.lock().unwrap().clone();
        let diarist = self.speakers.lock().unwrap().clone().map(|(speakers, files)| Diarist::start(speakers, files));
        let feed = diarist.as_ref().map(Diarist::feed);
        // The audio for the end-of-meeting pass. A recording that cannot keep it still runs: only the pass is lost.
        let store = self.audio.lock().unwrap().clone();
        let kept = store.as_ref().and_then(|store| store.begin(&meeting).ok());
        let started = {
            let (meeting, events, pace) = (meeting.clone(), events.clone(), pace.clone());
            thread::Builder::new()
                .name("meeting-reader".into())
                .spawn(move || read(&incoming, &work, &meeting, &events, &pace, feed.as_ref(), kept.as_ref()))
        };
        if started.is_err() {
            self.forget_audio(&meeting);
            return Err("meetingsTranscribeFailed");
        }
        {
            let this = self.clone();
            // The writer holds the vault open until the last chunk is written, also after the recording stopped, and lets it
            // go while its end pass waits and reads (`improve`): the pass never keeps the vault from locking.
            let guard = self.vault.recording();
            let turn = self.turns.begin();
            thread::Builder::new()
                .name("meeting-writer".into())
                .spawn(move || {
                    let mut guard = Some(guard);
                    // Whatever comes of the pass (or if none runs, or the writer panics), the audio of the recording is
                    // deleted when this goes.
                    let cleanup = Cleanup { transcription: &this, meeting: &meeting };
                    this.write(&meeting, &settings, waiting, &events, &pace, diarist, turn, &mut guard);
                    drop(cleanup);
                    let _guard = guard.unwrap_or_else(|| this.vault.recording());
                    // Publish the terminal state only after the sealed metadata is visible to the summary worker. A vault
                    // that locked during the end pass keeps the record it has: the next unlock reads the meeting as live
                    // text (`Meta::improving`), with nothing lost.
                    // Incomplete by the rule of the note (`worth_note`), or by any loss when the length cannot be read.
                    let mut incomplete = pace.losses.partial();
                    match this.vault.edit_meta(&meeting, |meta| {
                        meta.losses = pace.losses.snapshot();
                        meta.transcribing = false;
                        incomplete = worth_note(&meta.losses, meta.seconds);
                    }) {
                        Ok(()) | Err(LOCKED) => {}
                        Err(code) => {
                            incomplete = true;
                            pace.losses.record(Reason::Storage, 0, 0);
                            (this.warn.lock().unwrap().clone())(code);
                        }
                    }
                    let state = if incomplete { "incomplete" } else { "done" };
                    events(Event::State { meeting, state });
                })
                .map_err(|_| {
                    self.forget_audio(&meeting_id);
                    "meetingsTranscribeFailed"
                })?;
        }
        Ok(signals)
    }

    /// Writes the chunks down until the reader ends. Starts the helper first, which takes seconds.
    #[allow(clippy::too_many_arguments)]
    fn write(&self, meeting: &str, settings: &Settings, waiting: Receiver<Job>, events: &Events, pace: &Pace, diarist: Option<Diarist>, turn: LiveTurn, guard: &mut Option<RecordingGuard>) {
        events(Event::State { meeting: meeting.to_owned(), state: "loading" });
        let warn = self.warn.lock().unwrap().clone();
        let language = settings.language();
        let mut session = match self.open() {
            Ok(session) => session,
            Err(code) => match self.recover(meeting, &waiting, events, pace, code) {
                Some(session) => session,
                // The helper never opened: no pass either, and the page says the text is the live one.
                None => {
                    self.not_improved(meeting);
                    return;
                }
            },
        };
        events(Event::State { meeting: meeting.to_owned(), state: "ready" });
        // The voice of the person, read once from the vault. None is no reason to stop: a meeting with no print labels the
        // microphone "you".
        let enrolled = self.vault.owner_voice().ok().flatten().map(|embedding| voices::Enrolled { id: YOU.to_owned(), embedding }).into_iter().collect();
        let by_track = diarist.is_some() && self.overlap.as_ref().is_some_and(|(ready, _)| ready());
        let mut ledger = Ledger { enrolled, awaiting: diarist.is_some(), by_track, losses: pace.losses.clone(), ..Ledger::default() };
        let mut failures = 0;
        // What each channel shows as provisional text now, so a repeat is not sent twice.
        let mut shown: [String; 2] = Default::default();
        // Held while the audio of this recording comes. A recording on hold lets it go with its model, so the call that is
        // answered, and the end passes, have the device.
        let mut turn = Some(turn);
        // The job that ended a rest.
        let mut next: Option<Job> = None;
        // The session that stands when the audio ends, for the end-of-meeting pass (which opens its own after a rest); none
        // when the helper is gone.
        let session = loop {
            let Ok(job) = next.take().map_or_else(|| waiting.recv(), Ok) else { break Some(Some(session)) };
            let (speaker, chunk, personal, queued) = match job {
                Job::Final(speaker, chunk, personal, queued) => (speaker, chunk, personal, queued),
                Job::Glance(glance) => {
                    let started = Instant::now();
                    let waited = started.duration_since(glance.queued);
                    // A failed quick reading is only a missing preview: the final pass tells the person if the helper is gone.
                    let read = session.hear_now(&glance.samples, language, channel(glance.speaker) as u32);
                    diagnostics::note(format_args!(
                        "glance channel={} audio_ms={} waited_ms={} model_ms={}",
                        CHANNELS[channel(glance.speaker)],
                        audio_ms(&glance.samples),
                        waited.as_millis(),
                        started.elapsed().as_millis()
                    ));
                    if let Ok(text) = read {
                        let text = text.trim().to_owned();
                        let at = channel(glance.speaker);
                        if shown[at] != text {
                            let speaker = (glance.speaker == Speaker::You).then(|| YOU.to_owned()).or_else(|| ledger.last_voice());
                            events(Event::Partial { meeting: meeting.to_owned(), channel: CHANNELS[at], speaker, text: text.clone(), since_ms: glance.start_ms });
                            shown[at] = text;
                        }
                    }
                    // Rest as long as the reading took, so glances use at most half of the model's time.
                    pace.rest_until.store(pace.since.elapsed().as_millis() as u64 + started.elapsed().as_millis() as u64, Ordering::Release);
                    pace.waiting.fetch_sub(1, Ordering::AcqRel);
                    continue;
                }
                Job::Rest => {
                    pace.waiting.fetch_sub(1, Ordering::AcqRel);
                    // What was said is whole before the wait: nothing else comes to end the last phrase.
                    let rest = ledger.flush();
                    self.keep(meeting, &mut ledger, rest, events, &warn);
                    drop(session);
                    turn = None;
                    let Ok(job) = waiting.recv() else { break Some(None) };
                    turn = Some(self.turns.begin());
                    next = Some(job);
                    events(Event::State { meeting: meeting.to_owned(), state: "loading" });
                    session = match self.open() {
                        Ok(again) => again,
                        Err(code) => {
                            // `recover` hears the queue out as lost, so the job in hand goes the same way.
                            if let Some(Job::Final(_, chunk, ..)) = next.take() {
                                lost(&pace.losses, Reason::Model, &chunk);
                            }
                            pace.waiting.fetch_sub(1, Ordering::AcqRel);
                            let Some(again) = self.recover(meeting, &waiting, events, pace, code) else { break None };
                            again
                        }
                    };
                    events(Event::State { meeting: meeting.to_owned(), state: "ready" });
                    continue;
                }
                Job::Closed(speaker) => {
                    clear(meeting, speaker, &mut shown, events);
                    pace.waiting.fetch_sub(1, Ordering::AcqRel);
                    continue;
                }
            };
            // A new diarization of the meeting channel relabels what was said so far.
            if let Some(refresh) = diarist.as_ref().and_then(Diarist::latest) {
                self.apply(meeting, &mut ledger, &refresh, events, false);
            }
            // A name that the person confirmed counts from the lines there are now, before the next ones are written.
            if let Some(naming) = self.naming.lock().unwrap().as_ref() {
                ledger.confirm(naming.confirmed(meeting));
            }
            // A short phrase waits a little for the next one of its speaker; one that waited long enough goes now.
            let due = ledger.release(chunk.start_ms);
            self.keep(meeting, &mut ledger, due, events, &warn);
            // With a voice enrolled the microphone is measured too, so a phrase of someone else in the room is not "you". A
            // microphone that hears only the person needs no measure: a headset changes a voice enough to sound like someone else.
            let started = Instant::now();
            let heard = session.hear(&chunk.samples, language, channel(speaker) as u32, speaker == Speaker::Others || (!personal && !ledger.enrolled.is_empty()));
            pace.waiting.fetch_sub(1, Ordering::AcqRel);
            let (chunk_ms, model_ms) = (audio_ms(&chunk.samples), started.elapsed().as_millis() as u64);
            pace.heard(chunk_ms, model_ms);
            diagnostics::note(format_args!(
                "final channel={} personal={personal} audio_ms={} waited_ms={} model_ms={} behind_ms={} queue={}",
                CHANNELS[channel(speaker)],
                chunk_ms,
                started.duration_since(queued).as_millis(),
                model_ms,
                // How far the text is behind the meeting: from the end of the chunk's audio to now.
                pace.since.elapsed().as_millis().saturating_sub((chunk.start_ms + audio_ms(&chunk.samples)) as u128).min(u64::MAX as u128),
                pace.waiting.load(Ordering::Acquire)
            ));
            match heard {
                Ok(heard) => {
                    failures = 0;
                    let named = match (&diarist, speaker) {
                        (Some(diarist), Speaker::Others) if !heard.phrases.is_empty() => self.who(meeting, &mut ledger, diarist, &chunk, &heard, events),
                        _ => Vec::new(),
                    };
                    if let Some(naming) = self.naming.lock().unwrap().as_ref() {
                        ledger.confirm(naming.confirmed(meeting));
                    }
                    let segments = ledger.segments_named(speaker, &chunk, heard, &named);
                    // A voice that matches nobody: the diarization should look again soon.
                    if std::mem::take(&mut ledger.novel) {
                        if let Some(diarist) = &diarist {
                            diarist.soon();
                        }
                    }
                    self.keep(meeting, &mut ledger, segments, events, &warn);
                    // The final text of this phrase takes the place of its provisional text (after it, so no gap shows).
                    clear(meeting, speaker, &mut shown, events);
                }
                Err(code) => {
                    clear(meeting, speaker, &mut shown, events);
                    lost(&pace.losses, Reason::Model, &chunk);
                    failures += 1;
                    // A transient failure reopens automatically. Further failures wait for a deliberate retry.
                    drop(session);
                    let opened = if failures < 3 { self.open() } else { Err(code) };
                    session = match opened {
                        Ok(again) => again,
                        Err(code) => {
                            let Some(again) = self.recover(meeting, &waiting, events, pace, code) else { break None };
                            failures = 0;
                            events(Event::State { meeting: meeting.to_owned(), state: "ready" });
                            again
                        }
                    };
                }
            }
        };
        // The audio of this recording has all come: a pass that waits for its turn may go (`Turns`).
        drop(turn);
        let rest = ledger.flush();
        self.keep(meeting, &mut ledger, rest, events, &warn);
        // The last diarization covers all of the meeting: it is the final transcript. Without one the voices of the
        // transcriber decide, unless a diarization already named them.
        let finished = diarist.and_then(Diarist::finish);
        ledger.by_track &= finished.as_ref().is_some_and(|turns| turns.windows(2).any(|pair| pair[0].speaker != pair[1].speaker));
        match &finished {
            Some(turns) => {
                let generation = ledger.generation + 1;
                self.apply(meeting, &mut ledger, &Refresh { generation, turns: turns.clone() }, events, true);
            }
            None if !ledger.diarized => self.finish(meeting, &mut ledger, events),
            None => {}
        }
        // Layer three: the whole meeting again, from its audio.
        let read = Pass { language, enrolled: std::mem::take(&mut ledger.enrolled), personal: pace.personal.lock().unwrap().clone() };
        match session {
            Some(session) => self.improve(meeting, session, &read, &mut ledger, finished.as_deref(), events, &pace.losses, guard),
            // No helper to read with: the live text stands.
            None => self.not_improved(meeting),
        }
        self.release(meeting, &mut ledger, finished.as_deref(), events);
    }

    /// The meeting keeps its live text because no pass could run (a store of audio exists, so one was meant to).
    fn not_improved(&self, meeting: &str) {
        if self.audio.lock().unwrap().is_some() {
            let _ = self.vault.edit_meta(meeting, |meta| meta.improve_failed = !meta.summary_only);
        }
    }

    /// The end-of-meeting pass (`repass`): reads the audio of the recording again, channel by channel, in windows of up to
    /// 30 s, and replaces the transcript with what it heard, keeping the ids, names and moves of the live lines. A pass that
    /// cannot run, fails or loses the words keeps the live text and says so (`Meta::improve_failed`); either way the summary
    /// runs next on the transcript that stands. It yields to any recording (`Turns`), stops when the meeting lets
    /// its transcript go (deleted, or only its summary kept: the audio is discarded and the vault's epoch moves), and never
    /// writes after that. The audio is deleted by the caller when this returns.
    ///
    /// The live text is whole when "improving" is said: the summaries write the final summary from it at once, and the
    /// losses of the recording are sealed with the mark so they know whether it is complete. From there the pass lets the
    /// vault go (`guard`): waiting for its turn and reading, it never keeps the vault from locking. A vault that locks
    /// stops it (`Rereader::window`), and its audio goes as for any pass that fails.
    #[allow(clippy::too_many_arguments)]
    fn improve(&self, meeting: &str, session: Option<Box<dyn Listening>>, read: &Pass, ledger: &mut Ledger, turns: Option<&[Turn]>, events: &Events, losses: &Losses, guard: &mut Option<RecordingGuard>) {
        let Some(store) = self.audio.lock().unwrap().clone() else { return };
        let audio = match store.finish(meeting) {
            Ok(audio) => audio,
            Err(lost) => {
                // A full disk stopped keeping the audio: the person hears why the text was not improved.
                if lost == audio::Lost::DiskFull {
                    (self.warn.lock().unwrap().clone())(audio::DISK_FULL);
                }
                self.not_improved(meeting);
                return;
            }
        };
        // Where the transcript stands as the pass starts: a keep-only-summary or a delete from now on wins.
        let since = self.vault.transcript_epoch(meeting);
        let lost = losses.snapshot();
        if self.vault.edit_meta(meeting, |meta| {
            meta.improving = !meta.summary_only;
            meta.losses = lost;
        }).is_err() {
            return;
        }
        events(Event::State { meeting: meeting.to_owned(), state: "improving" });
        guard.take();
        let started = Instant::now();
        let outcome = self.hear_again(meeting, session, read, &audio, ledger, turns, events, since);
        let lines = outcome.as_ref().map_or(0, |segments| segments.as_ref().map_or(0, Vec::len));
        diagnostics::note(format_args!("repass ok={} lines={lines} model_ms={}", matches!(outcome, Ok(Some(_))), started.elapsed().as_millis()));
        let improved = match outcome {
            Ok(Some(segments)) => {
                events(Event::Replaced { meeting: meeting.to_owned(), segments });
                true
            }
            Ok(None) | Err(_) => false,
        };
        let _ = self.vault.edit_meta(meeting, |meta| {
            meta.improving = false;
            // A meeting that kept only its summary has no text to call "live".
            meta.improve_failed = !improved && !meta.summary_only;
        });
    }

    /// The pass itself: what the audio says, realigned to the live lines and sealed in their place. `Ok(None)` when the
    /// pass keeps the live text (it heard too little, or the meeting let its transcript go).
    #[allow(clippy::too_many_arguments)]
    fn hear_again(&self, meeting: &str, session: Option<Box<dyn Listening>>, read: &Pass, audio: &audio::Audio, ledger: &mut Ledger, turns: Option<&[Turn]>, events: &Events, since: u64) -> Result<Option<Vec<Segment>>, Code> {
        // One pass at a time, in the order the recordings ended. A pass that waits for another lets its helper go first, and
        // stops waiting when its meeting lets the transcript go or the vault locks.
        let mut session = session;
        let turn = self.turns.line_up();
        if !self.turns.first(&turn) {
            session = None;
            if !self.turns.wait_first(&turn, || audio.discarded() || self.vault.is_locked()) {
                return Err(audio::NO_AUDIO);
            }
        }
        let mut reader = Rereader { transcription: self, read, audio, session, tracks: None, heard: Vec::new(), mine: Vec::new(), failed: None };
        reader.channel(Speaker::You)?;
        let naming = self.naming.lock().unwrap().clone();
        let mut evidence = witness::Evidence::default();
        if let (true, Some(turns), Some((_, files))) = (ledger.by_track, turns, &self.overlap) {
            reader.session = None;
            reader.tracks = Some(files);
            let mic = reader.heard.len();
            // Never splice a partial run into the transcript. The normal pass can
            // still read the original mix if a model fails or loses too many words.
            // Freeze the one-to-one channel map before reading the tracks.
            // A decoder that omits a reply cannot shift every later id.
            for turn in turns {
                let id = turn.speaker;
                if ledger.torn.contains(&id) || evidence.labels.contains_key(&id) { continue }
                if let Some(voice) = ledger.voice_of(id) {
                    let voice = naming.as_ref().map_or(voice.clone(), |n| n.alias(meeting, &voice));
                    evidence.labels.insert(id, voice);
                }
            }
            let result = tracks::review(&mut reader, turns, &mut evidence);
            let words: usize = reader.heard[mic..].iter().map(|(_, p)| words(&p.text).len()).sum();
            if result.is_err() || repass::lost(words, ledger.remote_words) {
                // The audio went or the vault locked: nothing more to read. A helper that failed is no reason to stop.
                if audio.discarded() || self.vault.is_locked() { return Err(audio::NO_AUDIO) }
                reader.heard.truncate(mic);
                reader.session = None;
                reader.tracks = None;
                diagnostics::note(format_args!("track pass unavailable, retrying the original mix"));
                self.release(meeting, ledger, Some(turns), events);
            }
        }
        let separated = reader.tracks.is_some();
        if !separated {
            reader.channel(Speaker::Others)?;
        }
        let heard = std::mem::take(&mut reader.heard);
        let mut mine = std::mem::take(&mut reader.mine).into_iter();
        drop(reader);
        if let (true, Some(naming)) = (separated, &naming) {
            evidence.window = naming.witnesses(meeting, &evidence.turns);
        }
        // The meeting channel takes its speakers from the final diarization, mapped to the voices of the meeting.
        let mut lines = Vec::with_capacity(heard.len());
        for (speaker, phrase) in heard {
            let channel = channel(speaker);
            let mine = if speaker == Speaker::You { mine.next().flatten() } else { None };
            let line = |phrase: Phrase, diarized| repass::Heard { channel, start_ms: phrase.start_ms, end_ms: phrase.end_ms, text: phrase.text, diarized, mine };
            let Some(turns) = turns.filter(|_| speaker == Speaker::Others) else {
                lines.push(line(phrase, None));
                continue;
            };
            if separated {
                // These phrases were decoded separately. Cutting them again by
                // elapsed time would undo the separation at every crossing.
                let voice = phrase.voice.and_then(|id| evidence.labels.get(&id).cloned());
                lines.push(line(phrase, voice));
                continue;
            }
            // A phrase that two people say is cut where the speaker changes.
            for part in phrase.split(None, |start, end, before| speaking(turns.iter().map(|turn| (turn.start_ms, turn.end_ms, turn.speaker)), start, end, before)) {
                let speaker = part.voice.or_else(|| speakers::nearest_speaker(turns, part.start_ms, part.end_ms)).filter(|speaker| !ledger.torn.contains(speaker));
                let voice = speaker.and_then(|speaker| ledger.voice_of(speaker)).map(|voice| naming.as_ref().map_or(voice.clone(), |naming| naming.alias(meeting, &voice)));
                lines.push(line(part, voice));
            }
        }
        let heard = lines;
        let written = &ledger.written;
        let crossings = if separated { super::naming::vote::overlap(turns.unwrap_or_default()) } else { Vec::new() };
        let mut reviewed = BTreeMap::new();
        // Compare measurements before taking the vault lock. Only the manual
        // corrections need a last check in the replacement transaction.
        let mut prints = if separated { evidence.prints() } else { Vec::new() };
        let saved = self.vault.replace_transcript(meeting, since, |current, voices| {
            // The audio went (the meeting let its transcript go): what was heard is not written.
            if audio.discarded() {
                return None;
            }
            let live: Vec<repass::Live> = current
                .iter()
                .map(|segment| {
                    let entry = written.get(&segment.id);
                    let channel = match entry {
                        Some(entry) => usize::from(entry.others.is_some()),
                        None => usize::from(segment.speaker.as_deref() != Some(YOU)),
                    };
                    let speaker = segment.speaker.as_deref().map(|speaker| voices.resolve(speaker).to_owned());
                    // A line that the person moved (its speaker is not what the writer wrote) keeps its voice. A line the
                    // writer does not know is treated as theirs. A confirmed name belongs to a voice, not to each line.
                    let settled = entry.is_none_or(|entry| entry.label != segment.speaker);
                    repass::Live { id: segment.id, start_ms: segment.start_ms, end_ms: segment.end_ms, channel, speaker, settled, words: words(&segment.text).len() }
                })
                .collect();
            let mut heard = heard;
            if separated {
                // Separation can recover words without identifying the output
                // channels. Never lend an existing name to a guessed crossing.
                for line in &mut heard {
                    if line.channel == 1 && line.diarized.as_ref().is_some_and(|v| voices.names.contains_key(v) || voices.proposals.contains_key(v))
                        && crossings.iter().any(|s| s.start < line.end_ms && line.start_ms < s.end) {
                        line.diarized = None;
                    }
                }
            }
            let transcript = repass::realign(&live, heard, separated)?;
            if separated {
                reviewed = evidence.review(&transcript.segments, &live, voices);
                prints.retain(|(id, _, _)| evidence.untouched(id, &live, voices));
            }
            Some(transcript)
        })?;
        if let Some(segments) = saved.as_ref().filter(|_| separated) {
            #[cfg(test)]
            self.used_tracks.store(true, Ordering::Release);
            prints.retain(|(id, _, _)| segments.iter().any(|s| s.speaker.as_ref() == Some(id)));
            if let Some(naming) = naming {
                naming.reviewed(meeting, reviewed, &prints);
            }
            self.keep_prints(meeting, prints, &BTreeSet::new());
            ledger.by_track = false;
        }
        Ok(saved)
    }

    /// The speakers of the phrases of a chunk of the meeting channel, by the last diarization: one entry per phrase, with no
    /// voice where it has no answer, and `sure` false where the phrase sounds like none of the speakers (`SAME_VOICE`). The diarization that answered is applied first when the writer has not seen it yet.
    fn who(&self, meeting: &str, ledger: &mut Ledger, diarist: &Diarist, chunk: &Chunk, heard: &Heard, events: &Events) -> Vec<Named> {
        let length = audio_ms(&chunk.samples);
        let spans: Vec<(u64, u64)> = heard
            .phrases
            .iter()
            .map(|phrase| {
                let start = phrase.start_ms.min(length);
                (chunk.start_ms + start, chunk.start_ms + phrase.end_ms.clamp(start, length))
            })
            .collect();
        let (generation, speakers) = match diarist.who(&spans) {
            speakers::Answer::Pending => return Vec::new(),
            speakers::Answer::Unavailable => {
                ledger.awaiting = false;
                return Vec::new();
            }
            speakers::Answer::Matches(generation, speakers) => (generation, speakers),
        };
        if generation != ledger.generation {
            if let Some(refresh) = diarist.latest() {
                self.apply(meeting, ledger, &refresh, events, false);
            }
        }
        if generation != ledger.generation {
            return Vec::new();
        }
        let naming = self.naming.lock().unwrap().clone();
        speakers
            .into_iter()
            .map(|found| {
                let Some(found) = found else { return Named::default() };
                let voice = ledger.voice_of(found.speaker).map(|id| naming.as_ref().map_or(id.clone(), |naming| naming.alias(meeting, &id)));
                Named { voice, sure: found.score >= voices::SAME_VOICE }
            })
            .collect()
    }

    /// A diarization of the meeting channel: its speakers take the voices of the meeting one to one, by what each voice
    /// said, and every phrase of the channel takes the voice of the speaker that covers it most. A phrase that the person
    /// moved to another voice, or that is theirs ("you"), stays. The voiceprints follow the new labels. A phrase that no turn
    /// covers takes the nearest speaker when the diarization has heard past it (`complete`: the final one heard it all), so
    /// no provisional voice outlives the diarization that replaced it; it lends no weight to the voices.
    fn apply(&self, meeting: &str, ledger: &mut Ledger, refresh: &Refresh, events: &Events, complete: bool) {
        let mut speakers: Vec<u32> = refresh.turns.iter().map(|turn| turn.speaker).collect();
        speakers.sort_unstable();
        speakers.dedup();
        let heard_to = refresh.turns.iter().map(|turn| turn.end_ms).max().unwrap_or(0);
        let naming = self.naming.lock().unwrap().clone();
        let confirmed = naming.as_ref().map(|naming| naming.confirmed(meeting)).unwrap_or_default();
        let witnessed = naming.as_ref().map(|naming| naming.witnessed(meeting)).unwrap_or_default();
        let supports = |voice: &str, id: &u64| witnessed.get(voice).is_none_or(|lines| lines.contains(id));
        // A deliberate merge may have left both old ids in the writer's ledger.
        let alias = |voice: &str| naming.as_ref().map_or_else(|| voice.to_owned(), |naming| naming.alias(meeting, voice));
        ledger.vouch(&confirmed);
        let mut weights: Vec<(u32, String, u64)> = Vec::new();
        let mut spoke: HashMap<u32, u64> = HashMap::new();
        let mut covered: Vec<(u64, u32)> = Vec::new();
        for (id, written) in &ledger.written {
            let Some(span) = written.others.filter(|_| written.label.as_deref() != Some(YOU)) else { continue };
            let Some(speaker) = speakers::speaker_of(&refresh.turns, span.0, span.1) else {
                if complete || span.1 <= heard_to {
                    if let Some(speaker) = speakers::nearest_speaker(&refresh.turns, span.0, span.1) {
                        covered.push((*id, speaker));
                    }
                }
                continue;
            };
            covered.push((*id, speaker));
            let ms = span.1.saturating_sub(span.0).max(1);
            *spoke.entry(speaker).or_default() += ms;
            // A line that the app gave to a voice after the person named it says nothing of who that person is: were it to
            // count, one mistake would bring the next, until everyone spoke as the one with a name.
            let vote = match &written.vouched {
                Some(voice) if confirmed.contains(voice) && supports(voice, id) => Some(alias(voice)),
                _ => written.label.clone().filter(|label| !confirmed.contains(label)),
            };
            if let Some(voice) = vote {
                match weights.iter_mut().find(|(s, v, _)| *s == speaker && *v == voice) {
                    Some(entry) => entry.2 += ms,
                    None => weights.push((speaker, voice, ms)),
                }
            }
        }
        let known: HashSet<String> = confirmed.iter().map(|voice| alias(voice)).collect();
        // Each confirmed person is the speaker who says most of what they were heard to say, over any voice with no name.
        let mut home: HashMap<&str, (u32, u64)> = HashMap::new();
        for (speaker, voice, ms) in weights.iter().filter(|(_, voice, _)| known.contains(voice)) {
            let best = home.entry(voice).or_insert((*speaker, *ms));
            if (*ms, std::cmp::Reverse(*speaker)) > (best.1, std::cmp::Reverse(best.0)) {
                *best = (*speaker, *ms);
            }
        }
        let mut people: HashMap<u32, usize> = HashMap::new();
        for (speaker, _) in home.values() {
            *people.entry(*speaker).or_default() += 1;
        }
        // A speaker that combines two confirmed people or contradictory local voices cannot lend a name.
        let mixed = mixed_voices(covered.iter().filter_map(|&(id, speaker)| Some((speaker, ledger.written[&id].print.as_ref()?.sound.as_slice()))));
        ledger.torn = people.iter().filter(|(speaker, people)| **people > 1 || mixed.contains(speaker)).map(|(speaker, _)| *speaker).collect();
        let pairs: Vec<(u32, String, u64)> = weights
            .iter()
            .filter(|(speaker, voice, _)| match home.get(voice.as_str()) {
                Some((home, _)) => home == speaker && !ledger.torn.contains(speaker),
                None => !people.contains_key(speaker),
            })
            .cloned()
            .collect();
        ledger.voices = speakers::assign(&speakers, &pairs).into_iter().collect();
        // Keep deliberate manual assignments. A window proposal can identify at most one speaker.
        for (speaker, voice, ms) in weights.iter().filter(|(speaker, voice, _)| known.contains(voice) && !people.contains_key(speaker)) {
            if !witnessed.contains_key(voice) && !mixed.contains(speaker) && ms * 2 > spoke[speaker] {
                ledger.voices.insert(*speaker, Some(voice.clone()));
            }
        }
        ledger.book.confirmed = confirmed;
        ledger.awaiting = false;
        ledger.diarized = true;
        ledger.generation = refresh.generation;
        // The diarization has looked at all of the audio: a provisional voice is now a speaker (it was a speaker's voice
        // above, by shared time, so its id survives) or part of one.
        ledger.strangers.clear();
        let mut targets: HashMap<u64, String> = HashMap::new();
        // In the order of the meeting, so a new voice gets the next number where it first speaks.
        for (id, speaker) in covered {
            let named = ledger.written[&id].label.as_ref().is_some_and(|label| ledger.book.confirmed.contains(label) && supports(label, &id));
            if named && ledger.torn.contains(&speaker) {
                continue;
            }
            if let Some(voice) = ledger.voice_of(speaker) {
                targets.insert(id, voice);
            }
        }
        let (written, confirmed) = (&ledger.written, &ledger.book.confirmed);
        let changed = self.vault.relabel_speakers(meeting, |segment, named| {
            let entry = written.get(&segment.id)?;
            // Only what this pass wrote: a segment whose speaker the person changed is theirs. A name given since this pass
            // began waits for the next one, which knows it.
            if segment.speaker != entry.label || (named && !segment.speaker.as_ref().is_some_and(|speaker| confirmed.contains(speaker))) {
                return None;
            }
            targets.get(&segment.id).cloned()
        }).unwrap_or_default();
        let mixed = self.publish_labels(meeting, ledger, changed, events, Some(&refresh.turns));
        diagnostics::note(format_args!("speakers applied={} speakers={} phrases={}", refresh.generation, speakers.len(), targets.len()));
        self.keep_prints(meeting, ledger.sounding(), &mixed);
    }

    /// Even when no line moved, a first clean separation can release the votes already collected.
    fn publish_labels(&self, meeting: &str, ledger: &mut Ledger, changed: Vec<Segment>, events: &Events, turns: Option<&[Turn]>) -> BTreeSet<String> {
        for segment in &changed {
            if let Some(written) = ledger.written.get_mut(&segment.id) {
                written.label = segment.speaker.clone();
            }
        }
        // A manual correction or a torn speaker can leave different labels under the same
        // raw speaker. Check the actual groups that will supply the saved voiceprints.
        let mixed = ledger.mixed();
        let naming = self.naming.lock().unwrap().clone();
        if let Some(naming) = naming {
            naming.acoustics(meeting, mixed.clone(), &changed, turns.map(|t| (t, &ledger.voices)));
        }
        if !changed.is_empty() {
            events(Event::Segments { meeting: meeting.to_owned(), segments: changed });
        }
        mixed
    }

    /// The voices wait for their separated tracks (`Ledger::by_track`). When those do not come, the voices of the original
    /// audio are what there is: their names and prints go out as in a meeting with no separation.
    fn release(&self, meeting: &str, ledger: &mut Ledger, turns: Option<&[Turn]>, events: &Events) {
        if std::mem::take(&mut ledger.by_track) {
            let mixed = self.publish_labels(meeting, ledger, Vec::new(), events, turns);
            self.keep_prints(meeting, ledger.sounding(), &mixed);
        }
    }

    /// Every voice of the meeting as it sounds now: the vault keeps the prints, and the known voices name them.
    fn keep_prints(&self, meeting: &str, mut voices: Vec<(String, Vec<f32>, u64)>, mixed: &BTreeSet<String>) {
        for (id, embedding, speech_ms) in &mut voices {
            if mixed.contains(id) {
                // Supersede the previous print also for a name accepted after the meeting.
                embedding.clear();
                *speech_ms = 0;
            }
            let _ = self.vault.put_voiceprint(Some(meeting), &Voiceprint { id: id.clone(), embedding: embedding.clone(), speech_ms: *speech_ms, ..Voiceprint::default() });
        }
        let naming = self.naming.lock().unwrap().clone();
        if let Some(naming) = naming {
            naming.voices_heard(meeting, &voices);
        }
    }

    /// A newly opened view may have missed the event. Requesting a retry is not evidence of recovery.
    pub fn interrupted(&self, meeting: &str) -> bool {
        self.unavailable.lock().unwrap().contains_key(meeting)
    }

    pub fn retry(&self, meeting: &str) -> Result<(), Code> {
        let mut unavailable = self.unavailable.lock().unwrap();
        *unavailable.get_mut(meeting).ok_or("meetingNoRecording")? = Recovery::Retrying;
        Ok(())
    }

    /// Drain in real time until explicitly retried. A retry only affects subsequent audio.
    fn recover(&self, meeting: &str, waiting: &Receiver<Job>, events: &Events, pace: &Pace, mut code: Code) -> Option<Box<dyn Listening>> {
        loop {
            self.unavailable.lock().unwrap().insert(meeting.to_owned(), Recovery::Waiting);
            (self.warn.lock().unwrap().clone())(code);
            events(Event::State { meeting: meeting.to_owned(), state: "unavailable" });
            while self.unavailable.lock().unwrap().get(meeting) == Some(&Recovery::Waiting) {
                match waiting.recv_timeout(Duration::from_millis(100)) {
                    Ok(job) => {
                        pace.waiting.fetch_sub(1, Ordering::AcqRel);
                        if let Job::Final(_, chunk, ..) = job {
                            lost(&pace.losses, Reason::Model, &chunk);
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        self.unavailable.lock().unwrap().remove(meeting);
                        if !pace.losses.partial() {
                            pace.losses.record(Reason::Model, 0, 0);
                        }
                        return None;
                    }
                }
            }
            match self.open() {
                Ok(session) => {
                    self.unavailable.lock().unwrap().remove(meeting);
                    return Some(session);
                }
                Err(failure) => code = failure,
            }
        }
    }

    fn open(&self) -> Result<Box<dyn Listening>, Code> {
        self.transcriber.open((self.files)()?)
    }

    /// Appends the segments to the vault, and announces those that were kept. A new voice keeps its voiceprint too.
    fn keep(&self, meeting: &str, ledger: &mut Ledger, mut segments: Vec<Segment>, events: &Events, warn: &Warn) {
        let naming = self.naming.lock().unwrap().clone();
        if let Some(naming) = &naming {
            // A voice that the person made one with another speaks as that other from then on.
            for segment in &mut segments {
                if let Some(voice) = segment.speaker.as_mut().filter(|voice| voice.as_str() != YOU) {
                    *voice = naming.alias(meeting, voice);
                }
            }
        }
        let mut kept = Vec::new();
        for segment in segments {
            if let Some(written) = ledger.written.get_mut(&segment.id) {
                written.label = segment.speaker.clone();
            }
            match self.vault.append_segment(meeting, &segment) {
                Ok(()) => kept.push(segment),
                // A vault that cannot take the text is a reason to tell the person, once.
                Err(code) => {
                    ledger.losses.record(Reason::Storage, segment.start_ms, segment.end_ms);
                    if !std::mem::replace(&mut ledger.warned, true) {
                        warn(code);
                    }
                }
            }
        }
        let mixed = ledger.mixed();
        for index in std::mem::take(&mut ledger.new_voices) {
            let voice = ledger.book.voice(index);
            if mixed.contains(&voice.id) {
                continue;
            }
            let _ = self.vault.put_voiceprint(Some(meeting), &Voiceprint { id: voice.id.clone(), embedding: voice.centroid.clone(), speech_ms: voice.speech_ms(), ..Voiceprint::default() });
        }
        if !kept.is_empty() {
            if let Some(naming) = &naming {
                // The first window votes can arrive before the whole-meeting diarizer.
                naming.acoustics(meeting, mixed, &kept, None);
            }
            events(Event::Segments { meeting: meeting.to_owned(), segments: kept });
        }
        // Reassign only the writer's own phrases. A manual correction always wins.
        let merges = ledger.book.take_merges();
        if !merges.is_empty() {
            let changed = self.vault.relabel_speakers(meeting, |segment, named| {
                if named || segment.speaker != ledger.written.get(&segment.id)?.label {
                    return None;
                }
                let speaker = segment.speaker.as_deref()?;
                merges.iter().find(|(from, _)| from == speaker).map(|(_, into)| into.clone())
            }).unwrap_or_default();
            self.publish_labels(meeting, ledger, changed, events, None);
        }
        // A voice that has spoken long enough is measured against the known voices.
        if let Some(naming) = &naming {
            if ledger.touched {
                naming.voices_heard(meeting, &ledger.sounding());
            }
        }
        ledger.touched = false;
    }

    /// The final pass, when the recording ends: pyannote's clustering over every embedding of the meeting decides who
    /// spoke each phrase, so the final transcript does not depend on the order in which the chunks came. A voice
    /// keeps the id of the live voice that holds most of its speech (a name given during the meeting stays), and a
    /// phrase that the person moved to another voice is left where they put it. The voiceprints are the final ones.
    fn finish(&self, meeting: &str, ledger: &mut Ledger, events: &Events) {
        if let Some(naming) = self.naming.lock().unwrap().as_ref() {
            ledger.book.confirmed = naming.confirmed(meeting);
        }
        let done = ledger.book.finish();
        let written = &ledger.written;
        let changed = self.vault.relabel_speakers(meeting, |segment, named| {
            let entry = written.get(&segment.id)?;
            // Only what this pass wrote: a segment whose speaker the person changed is theirs.
            if named || segment.speaker != entry.label {
                return None;
            }
            let live = entry.live.as_deref()?;
            entry.observation.and_then(|at| done.of_observation.get(at).cloned().flatten()).or_else(|| done.by_live_voice.get(live).cloned())
        }).unwrap_or_default();
        ledger.awaiting = false;
        let mixed = self.publish_labels(meeting, ledger, changed, events, None);
        self.keep_prints(meeting, done.voices, &mixed);
    }
}

/// The windows of the end-of-meeting pass, read one by one with the helper that it holds while no recording is live.
struct Rereader<'a> {
    transcription: &'a Transcription,
    read: &'a Pass,
    audio: &'a audio::Audio,
    session: Option<Box<dyn Listening>>,
    tracks: Option<&'a Files>,
    heard: Vec<(Speaker, Phrase)>,
    /// For each phrase of the microphone, which come first in `heard`: whether it is the person's (`Pass::mine`).
    mine: Vec<Option<bool>>,
    failed: Option<Code>,
}

impl Rereader<'_> {
    fn channel(&mut self, speaker: Speaker) -> Result<(), Code> {
        let mut merger = chunker::Merger::default();
        self.audio.read(|block| {
            if block.speaker == speaker {
                for window in merger.push(block.start_ms, &block.samples) {
                    self.window(speaker, &window);
                }
            }
        })?;
        if let Some(window) = merger.flush() {
            self.window(speaker, &window);
        }
        self.failed.map_or(Ok(()), Err)
    }

    // Every decoder, separator and voice measurement yields to a new recording and
    // stops if the person discarded the audio or locked the vault.
    fn listening(&mut self) -> Result<&mut dyn Listening, Code> {
        let vault = &self.transcription.vault;
        if self.audio.discarded() || vault.is_locked() {
            return Err(audio::NO_AUDIO);
        }
        let turns = &self.transcription.turns;
        if turns.busy() {
            self.session = None;
            if !turns.wait_idle(|| self.audio.discarded() || vault.is_locked()) {
                return Err(audio::NO_AUDIO);
            }
        }
        if self.session.is_none() {
            self.session = Some(match self.tracks {
                Some(files) => self.transcription.transcriber.open(files()?)?,
                None => self.transcription.open()?,
            });
        }
        Ok(self.session.as_mut().unwrap().as_mut())
    }

    fn window(&mut self, speaker: Speaker, window: &Chunk) {
        if self.failed.is_some() {
            return;
        }
        let read = self.read;
        let length = audio_ms(&window.samples);
        // As live: the voices of the microphone matter when a room can be behind it.
        let voices = speaker == Speaker::You && !read.enrolled.is_empty() && !read.personal.over(window.start_ms, window.start_ms + length);
        let session = match self.listening() {
            Ok(session) => session,
            Err(code) => {
                self.failed = Some(code);
                return;
            }
        };
        match session.hear(&window.samples, read.language, channel(speaker) as u32, voices) {
            Ok(answer) => {
                // On the clock of the meeting.
                let place = |start: u64, end: u64| {
                    let start = start.min(length);
                    (window.start_ms + start, window.start_ms + end.clamp(start, length))
                };
                for mut phrase in answer.phrases {
                    (phrase.start_ms, phrase.end_ms) = place(phrase.start_ms, phrase.end_ms);
                    for word in &mut phrase.words {
                        (word.start_ms, word.end_ms) = place(word.start_ms, word.end_ms);
                    }
                    if speaker == Speaker::You {
                        self.mine.push(read.mine(&phrase, &answer.voices));
                    }
                    self.heard.push((speaker, phrase));
                }
            }
            Err(code) => self.failed = Some(code),
        }
    }
}

/// Deletes the audio of a recording when the writer ends, also when it panics.
struct Cleanup<'a> {
    transcription: &'a Transcription,
    meeting: &'a str,
}

impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        self.transcription.forget_audio(self.meeting);
    }
}

const CHANNELS: [&str; 2] = ["you", "others"];

/// How the end-of-meeting pass reads: as the recording did at its end.
struct Pass {
    language: crate::platform::Language,
    /// The voice of the person, which tells them from someone else in the room.
    enrolled: Vec<voices::Enrolled>,
    personal: Personal,
}

impl Pass {
    /// Whether a phrase of the microphone is the person's (`repass::Heard::mine`), by the voices measured in its window.
    fn mine(&self, phrase: &Phrase, measured: &[crate::platform::Voice]) -> Option<bool> {
        if self.personal.over(phrase.start_ms, phrase.end_ms) {
            return Some(true);
        }
        let voice = measured.iter().find(|voice| phrase.voice == Some(voice.id))?;
        if voices::identify(&voice.embedding, &self.enrolled).is_some() {
            return Some(true);
        }
        voices::someone_else(voices::likeness(&voice.embedding, &self.enrolled), voice.speech_ms).then_some(false)
    }
}

/// Clears the provisional text of a channel, if it shows any.
fn clear(meeting: &str, speaker: Speaker, shown: &mut [String; 2], events: &Events) {
    let at = channel(speaker);
    if !std::mem::take(&mut shown[at]).is_empty() {
        events(Event::Partial { meeting: meeting.to_owned(), channel: CHANNELS[at], speaker: None, text: String::new(), since_ms: 0 });
    }
}

/// What the writer knows of the meeting so far.
#[derive(Default)]
struct Ledger {
    losses: Arc<Losses>,
    next_id: u64,
    remote_words: usize,
    book: voices::Book,
    /// Voices made by the last chunk, for the writer to store.
    new_voices: Vec<usize>,
    /// The last chunk measured a voice, so the writer compares the voices of the meeting with the known ones.
    touched: bool,
    /// The vault refused a segment and the person was told.
    warned: bool,
    /// What the meeting said lately, to tell a microphone that only hears the speakers from a person who talks.
    heard: Vec<Said>,
    /// Meeting order decides both the reference sound and the next available voice number.
    written: BTreeMap<u64, Written>,
    /// A short phrase at the end of a chunk, for each channel, that waits for the next phrase of its speaker.
    held: [Option<Draft>; 2],
    /// The voices that the person enrolled ("you"). A sound that matches one is that voice, on any channel.
    enrolled: Vec<voices::Enrolled>,
    /// The first separation is still pending, including while the last chunks drain on stop.
    awaiting: bool,
    /// Automatic names and stored prints wait for the original channel audio.
    by_track: bool,
    /// A diarization of the meeting channel has named its voices: from then on it names them, not the voices of the
    /// transcriber.
    diarized: bool,
    /// The diarization that `voices` comes from.
    generation: u64,
    /// The voice of the meeting of each speaker of that diarization; None for a speaker that has none yet.
    voices: HashMap<u32, Option<String>>,
    /// The speakers of that diarization who are two confirmed people at once.
    torn: HashSet<u32>,
    /// The voices whose confirmed name the ledger has seen (`vouch`).
    named: HashSet<String>,
    /// The voice that spoke last in the meeting channel, once it is diarized.
    last_others: Option<String>,
    /// Voices that sound like no speaker of the diarization, since it last ran. Each has an id of its own, and the next
    /// diarization maps it to a speaker by shared time (`apply`).
    strangers: Vec<Stranger>,
    /// A stranger began since the writer last asked: the diarization is due sooner.
    novel: bool,
}

/// A provisional voice of the meeting channel: its id and the mean sound (unit) of what it has said.
struct Stranger {
    id: String,
    mean: Vec<f32>,
    count: f32,
}

/// What the diarization says of a phrase of the meeting channel: the voice of the speaker nearest to it, and whether the
/// phrase sounds like that speaker (`SAME_VOICE`). No voice when it has no answer.
#[derive(Clone, Default)]
struct Named {
    voice: Option<String>,
    sure: bool,
}

/// One local measurement can underlie many decoded phrases. Its weight is
/// the actual speech duration reported by the voice detector, counted once.
struct Measurement {
    source: (u64, u32),
    sound: Vec<f32>,
    ms: u64,
}

/// How a segment came to be: the live voice and the measured sound behind it, and the speaker as it was written.
struct Written {
    live: Option<String>,
    observation: Option<usize>,
    label: Option<String>,
    /// The voice that it spoke as when the person confirmed the name of that voice (`Ledger::vouch`).
    vouched: Option<String>,
    /// For a phrase of the meeting channel: when it was said, on the meeting clock.
    others: Option<(u64, u64)>,
    /// How the voice of the phrase sounds (unit), for the voiceprints.
    print: Option<Measurement>,
}

/// A phrase before it has an id: it may still join the next one.
struct Draft {
    start_ms: u64,
    end_ms: u64,
    speaker: Option<String>,
    live: Option<String>,
    observation: Option<usize>,
    text: String,
    others: bool,
    print: Option<Measurement>,
    /// Named by a fallback or a weak match, until a diarization confirms it.
    tentative: bool,
}

/// A phrase of fewer words than this ("sí", "ok, bueno") is joined to the next phrase of the same speaker.
const SHORT_WORDS: usize = 3;
/// How far apart two phrases of one speaker may be to be joined.
const JOIN_GAP_MS: u64 = 3000;
/// How long a short phrase at the end of a chunk waits for the next one before it goes alone.
const HOLD_MS: u64 = 4000;

/// A phrase of the meeting channel: when, and its words.
struct Said {
    start_ms: u64,
    end_ms: u64,
    words: HashSet<String>,
}

/// How far apart in time two phrases may be and still be the same words twice.
const ECHO_SLACK_MS: u64 = 2500;
/// The share of the words of a microphone phrase that the meeting said at the same time, to call it an echo.
const ECHO_SHARE: f32 = 0.7;
/// A shorter phrase ("sí", "ok") is too small to tell an echo from an answer.
const ECHO_MIN_WORDS: usize = 3;
/// What the ledger remembers of the meeting channel.
const ECHO_MEMORY_MS: u64 = 60_000;

/// The words of a text, to count and compare them. Japanese puts no space between its words, so there each pair of letters
/// that follow each other counts as one.
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for run in text.split(|c: char| !c.is_alphanumeric()) {
        let letters: Vec<char> = run.chars().collect();
        for part in letters.chunk_by(|a, b| unspaced(*a) == unspaced(*b)) {
            if part.len() > 1 && unspaced(part[0]) {
                out.extend(part.windows(2).map(|pair| pair.iter().collect()));
            } else {
                out.push(part.iter().collect::<String>().to_lowercase());
            }
        }
    }
    out
}

impl Ledger {
    /// The voice that spoke last in the meeting channel: who a provisional phrase of it most likely belongs to.
    fn last_voice(&self) -> Option<String> {
        if self.diarized {
            return self.last_others.clone();
        }
        self.book.last().map(|index| self.book.id(self.book.resolve(index)).to_owned())
    }

    /// The voices that the person has named by now. The writer asks before it writes each line, so that `vouch` sees the lines
    /// that the person had read and none that came after the yes.
    fn confirm(&mut self, confirmed: HashSet<String>) {
        self.vouch(&confirmed);
        self.book.confirmed = confirmed;
    }

    /// The person confirmed who a voice is, having read its lines: from then on those lines say how to find that person in
    /// each new diarization. The lines that the app gives to the voice later do not.
    fn vouch(&mut self, confirmed: &HashSet<String>) {
        for written in self.written.values_mut() {
            if let Some(label) = written.label.as_ref().filter(|label| confirmed.contains(*label) && !self.named.contains(*label)) {
                written.vouched = Some(label.clone());
            }
        }
        self.named.clone_from(confirmed);
    }

    /// The voice of the meeting of a speaker of the last diarization. A speaker that had none gets a new one.
    fn voice_of(&mut self, speaker: u32) -> Option<String> {
        let slot = self.voices.get_mut(&speaker)?;
        if slot.is_none() {
            *slot = Some(self.book.fresh_id());
        }
        slot.clone()
    }

    fn mixed(&self) -> BTreeSet<String> {
        // Neither a pending nor an empty refresh has found a clean voice yet.
        if self.by_track || self.awaiting || (self.diarized && self.voices.is_empty()) {
            return self.written.values().filter(|line| line.others.is_some()).filter_map(|line| line.label.clone()).filter(|voice| voice != YOU).collect();
        }
        let measured = self.written.values().filter_map(|line| Some((line.label.as_deref()?, line.print.as_ref()?.sound.as_slice())));
        mixed_voices(measured).into_iter().map(str::to_owned).collect()
    }

    /// A single measurement associated with two channels belongs to
    /// neither. In particular a decoder split cannot create more speech.
    fn prints(&self) -> HashMap<String, (Vec<f32>, u64)> {
        let mut sources = BTreeMap::new();
        for written in self.written.values() {
            let (Some(label), Some(print)) = (&written.label, &written.print) else { continue };
            let source = sources.entry(print.source).or_insert(Some((label, print)));
            if source.is_some_and(|(first, _)| first != label) { *source = None }
        }
        let mut sums: HashMap<String, (Vec<f32>, u64)> = HashMap::new();
        for (label, print) in sources.into_values().flatten() {
            if label == YOU { continue }
            let (sum, duration) = sums.entry(label.clone()).or_insert_with(|| (vec![0.; print.sound.len()], 0));
            if sum.len() != print.sound.len() { continue }
            for (total, x) in sum.iter_mut().zip(&print.sound) { *total += x * print.ms as f32 }
            *duration += print.ms;
        }
        sums.into_iter().filter_map(|(label, (sum, ms))| Some((label, (unit(&sum)?, ms)))).collect()
    }

    /// Use the independent measurements for the meeting channel after
    /// diarization. Never restore a discarded measurement from a live label.
    fn sounding(&self) -> Vec<(String, Vec<f32>, u64)> {
        let mut prints = if self.diarized { self.prints() } else { HashMap::new() };
        let said: HashSet<&str> = self.written.values().filter_map(|written| written.label.as_deref()).collect();
        if self.diarized {
            for id in self.written.values().filter(|w| w.others.is_some()).filter_map(|w| w.label.as_ref()).filter(|id| *id != YOU) {
                prints.entry(id.clone()).or_default();
            }
        }
        for voice in self.book.standing().filter(|voice| said.contains(voice.id.as_str())) {
            prints.entry(voice.id.clone()).or_insert_with(|| (voice.centroid.clone(), voice.speech_ms()));
        }
        prints.into_iter().map(|(id, (print, speech_ms))| (id, print, speech_ms)).collect()
    }

    /// The voice of the meeting channel whose print is nearest a sound, if it is near enough to be that voice
    /// (`SAME_VOICE`).
    fn nearest(&self, sound: &[f32]) -> Option<String> {
        let sound = unit(sound)?;
        self.prints()
            .into_iter()
            .filter(|(_, (print, _))| print.len() == sound.len())
            .map(|(label, (print, _))| (label, print.iter().zip(&sound).map(|(a, b)| a * b).sum::<f32>()))
            .filter(|(_, likeness)| *likeness >= voices::SAME_VOICE)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(label, _)| label)
    }

    /// The provisional voice that a sound (unit) belongs to, if near enough (`SAME_VOICE`), or a new one when the sound
    /// has `ENROLL_MS` of speech, as `Book::pick` does for a voice no other is near. A short sound of nobody known gets
    /// None: it is not enough to say there is a new person.
    fn stranger(&mut self, sound: &[f32], speech_ms: u64) -> Option<String> {
        let near = self
            .strangers
            .iter_mut()
            .filter(|stranger| stranger.mean.len() == sound.len())
            .map(|stranger| (stranger.mean.iter().zip(sound).map(|(a, b)| a * b).sum::<f32>() / norm(&stranger.mean), stranger))
            .filter(|(likeness, _)| *likeness >= voices::SAME_VOICE)
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, stranger)) = near {
            for (mean, x) in stranger.mean.iter_mut().zip(sound) {
                *mean = (*mean * stranger.count + x) / (stranger.count + 1.0);
            }
            stranger.count += 1.0;
            return Some(stranger.id.clone());
        }
        if speech_ms < voices::ENROLL_MS || self.strangers.len() >= voices::MAX_VOICES {
            return None;
        }
        let id = self.book.fresh_id();
        self.strangers.push(Stranger { id: id.clone(), mean: sound.to_vec(), count: 1.0 });
        self.novel = true;
        Some(id)
    }

    /// The voice of a phrase of the meeting channel after the diarization, and whether that is sure. A phrase that sounds
    /// like the speaker the diarization found is that speaker's voice. One that does not, or that the diarization has no
    /// answer for, goes to the voice whose print is near enough, or else to a provisional voice of its own (a new person
    /// who spoke since the last diarization); only a sound too short for that gets the nearest speaker or who spoke last.
    /// None of these is sure.
    fn name_apart(&mut self, named: Option<&Named>, sound: Option<&(Vec<f32>, u64)>) -> (Option<String>, bool) {
        if let Some(Named { voice: Some(voice), sure: true }) = named {
            return (Some(voice.clone()), true);
        }
        let voice = sound
            .and_then(|(print, speech_ms)| self.nearest(print).or_else(|| self.stranger(print, *speech_ms)))
            .or_else(|| named.and_then(|named| named.voice.clone()))
            .or_else(|| self.last_others.clone());
        (voice, false)
    }

    /// The segments of one chunk. A phrase is the same text as the one before it in the chunk, in the same voice, only when the model looped.
    /// A phrase that is too short to read on a line of its own joins the next phrase of its speaker, inside the chunk, or
    /// waits at the end of it for the next chunk (`release` and `flush` let it go).
    #[cfg(test)]
    fn segments(&mut self, speaker: Speaker, chunk: &Chunk, heard: Heard) -> Vec<Segment> {
        self.segments_named(speaker, chunk, heard, &[])
    }

    /// The segments of one chunk (`segments`), where `named` holds what the diarization says of each phrase of the meeting
    /// channel, if anything.
    fn segments_named(&mut self, speaker: Speaker, chunk: &Chunk, heard: Heard, named: &[Named]) -> Vec<Segment> {
        let length = chunk.samples.len() as u64 * 1000 / crate::platform::SAMPLE_RATE as u64;
        let mut local: HashMap<u32, Option<voices::Pick>> = HashMap::new();
        // The voices of the chunk that sound like the person's enrolled voice.
        let mut mine: HashSet<u32> = HashSet::new();
        // How each voice of the chunk sounds, for the voiceprints.
        let mut sounds: HashMap<u32, (Vec<f32>, u64)> = HashMap::new();
        let diarized = self.diarized && speaker == Speaker::Others;
        // The meeting channel always has its voices measured. The microphone does when a voice is enrolled: it may hold
        // several people of a room, and the enrolled one is "you".
        if speaker == Speaker::Others || !self.enrolled.is_empty() {
            for voice in &heard.voices {
                let likeness = voices::likeness(&voice.embedding, &self.enrolled);
                let you = voices::identify(&voice.embedding, &self.enrolled).is_some()
                    // On the microphone the person is "you" unless the voice is clearly someone else.
                    || (speaker == Speaker::You && !voices::someone_else(likeness, voice.speech_ms));
                diagnostics::note(format_args!(
                    "voice channel={} speech_ms={} likeness={} you={you}",
                    CHANNELS[channel(speaker)],
                    voice.speech_ms,
                    likeness.map_or_else(|| "none".to_owned(), |likeness| format!("{likeness:.3}"))
                ));
                if you {
                    mine.insert(voice.id);
                    continue;
                }
                sounds.extend(unit(&voice.embedding).map(|print| (voice.id, (print, voice.speech_ms))));
                if diarized {
                    // The diarization names the voices of the meeting channel; the sound only keeps its print.
                    continue;
                }
                let pick = self.book.pick(&voice.embedding, voice.speech_ms);
                if pick.is_some_and(|pick| pick.new) {
                    self.new_voices.extend(pick.map(|pick| pick.index));
                }
                self.touched |= pick.is_some();
                local.insert(voice.id, pick);
            }
        }
        let mut drafts: Vec<Draft> = Vec::new();
        let mut last_voice = None;
        for (at, phrase) in heard.phrases.into_iter().enumerate() {
            let text = phrase.text.trim().to_owned();
            // Two people may say the same words one after the other ("Hola." "Hola."): only one voice repeats as a loop does.
            if text.is_empty() || (phrase.voice == last_voice && drafts.last().is_some_and(|last| last.text == text)) {
                continue;
            }
            last_voice = phrase.voice;
            let pick = phrase.voice.and_then(|id| local.get(&id).copied().flatten());
            let sound = phrase.voice.and_then(|id| sounds.get(&id).cloned());
            let mut tentative = false;
            let (live, observation) = match speaker {
                _ if phrase.voice.is_some_and(|id| mine.contains(&id)) => (Some(YOU.to_owned()), None),
                // The diarization names the phrase when it sounds like the speaker; otherwise (or between two diarizations)
                // `name_apart` does, and the name stays tentative until the next diarization.
                Speaker::Others if diarized => {
                    let (voice, sure) = self.name_apart(named.get(at), sound.as_ref());
                    tentative = !sure;
                    self.last_others.clone_from(&voice);
                    (voice, None)
                }
                // The microphone is "you" unless the chunk measured another voice in the room.
                Speaker::You => match pick {
                    Some(pick) => (Some(self.book.id(self.book.resolve(pick.index)).to_owned()), pick.observation),
                    None => (Some(YOU.to_owned()), None),
                },
                // A voice that was too short to measure, or a chunk with no voices, belongs to who spoke last.
                Speaker::Others => (pick.map(|pick| pick.index).or(self.book.last()).map(|index| self.book.id(self.book.resolve(index)).to_owned()), pick.and_then(|pick| pick.observation)),
            };
            let start = phrase.start_ms.min(length);
            let (start_ms, end_ms) = (chunk.start_ms + start, chunk.start_ms + phrase.end_ms.clamp(start, length));
            match speaker {
                // The echo canceller leaves a little of the speakers in the microphone, and the model writes it down
                // as speech. Words that the meeting said at the same time are the meeting, not the person.
                Speaker::You if self.is_echo(&text, start_ms, end_ms) => continue,
                Speaker::Others => self.heard.push(Said { start_ms, end_ms, words: words(&text).into_iter().collect() }),
                Speaker::You => {}
            }
            let others = speaker == Speaker::Others;
            drafts.push(Draft { start_ms, end_ms, speaker: live.clone(), live, observation, text, others, print: sound.zip(phrase.voice).filter(|_| others).map(|((sound, ms), id)| Measurement { source: (chunk.start_ms, id), sound, ms }), tentative });
        }
        if let Some(latest) = self.heard.iter().map(|said| said.end_ms).max() {
            self.heard.retain(|said| said.end_ms + ECHO_MEMORY_MS >= latest);
        }
        let out = self.join(channel(speaker), drafts);
        self.number(out)
    }

    /// Joins the short phrases (see `segments`). The last short phrase of a chunk is held for its channel.
    fn join(&mut self, channel: usize, mut drafts: Vec<Draft>) -> Vec<Draft> {
        let mut out = Vec::new();
        if drafts.is_empty() {
            return out;
        }
        if let Some(held) = self.held[channel].take() {
            drafts.insert(0, held);
        }
        let mut carry: Option<Draft> = None;
        for draft in drafts {
            let draft = match carry.take() {
                Some(short) if short.speaker == draft.speaker && draft.start_ms.saturating_sub(short.end_ms) <= JOIN_GAP_MS => Draft {
                    start_ms: short.start_ms,
                    text: sew(&short.text, &draft.text),
                    observation: draft.observation.or(short.observation),
                    print: draft.print.or(short.print),
                    tentative: draft.tentative || short.tentative,
                    ..draft
                },
                Some(short) => {
                    out.push(short);
                    draft
                }
                None => draft,
            };
            if words(&draft.text).len() < SHORT_WORDS {
                carry = Some(draft);
            } else {
                out.push(draft);
            }
        }
        self.held[channel] = carry;
        out
    }

    /// The held phrases that have waited long enough, at `now_ms` on the meeting clock.
    fn release(&mut self, now_ms: u64) -> Vec<Segment> {
        let mut due = Vec::new();
        for held in &mut self.held {
            if held.as_ref().is_some_and(|draft| draft.end_ms + HOLD_MS <= now_ms) {
                due.extend(held.take());
            }
        }
        self.number(due)
    }

    /// Every held phrase, when the recording ends.
    fn flush(&mut self) -> Vec<Segment> {
        let rest: Vec<Draft> = self.held.iter_mut().filter_map(Option::take).collect();
        self.number(rest)
    }

    /// Gives the phrases their ids, in order, and remembers how each came to be.
    fn number(&mut self, drafts: Vec<Draft>) -> Vec<Segment> {
        drafts
            .into_iter()
            .map(|draft| {
                self.next_id += 1;
                if draft.others {
                    self.remote_words += words(&draft.text).len();
                }
                let others = draft.others.then_some((draft.start_ms, draft.end_ms));
                self.written.insert(self.next_id, Written { live: draft.live, observation: draft.observation, label: draft.speaker.clone(), vouched: None, others, print: draft.print });
                Segment { id: self.next_id, start_ms: draft.start_ms, end_ms: draft.end_ms, speaker: draft.speaker, text: draft.text, tentative: draft.tentative, model: Some(TRANSCRIPTION_MODEL.to_owned()) }
            })
            .collect()
    }

    fn is_echo(&self, text: &str, start_ms: u64, end_ms: u64) -> bool {
        let spoken = words(text);
        if spoken.len() < ECHO_MIN_WORDS {
            return false;
        }
        self.heard.iter().filter(|said| said.start_ms <= end_ms + ECHO_SLACK_MS && start_ms <= said.end_ms + ECHO_SLACK_MS).any(|said| {
            spoken.iter().filter(|word| said.words.contains(*word)).count() as f32 >= ECHO_SHARE * spoken.len() as f32
        })
    }
}

/// The length of a vector.
fn norm(vector: &[f32]) -> f32 {
    vector.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9)
}

/// Sharing a name requires a positive same-voice match on this channel. The first phrase
/// may itself be cross-talk, so use the sound farthest from it for the second pass.
fn mixed_voices<'a, K: Copy + Eq + std::hash::Hash>(sounds: impl Iterator<Item = (K, &'a [f32])>) -> HashSet<K> {
    let mut groups: HashMap<K, Vec<&[f32]>> = HashMap::new();
    for (id, sound) in sounds {
        groups.entry(id).or_default().push(sound);
    }
    let similarity = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    groups.into_iter().filter_map(|(id, sounds)| {
        let first = sounds[0];
        let far = sounds.iter().min_by(|a, b| similarity(first, a).total_cmp(&similarity(first, b)))?;
        sounds.iter().any(|other| other.len() != far.len() || similarity(far, other) < voices::SAME_VOICE).then_some(id)
    }).collect()
}

/// A sound scaled to length 1, or None for silence or a broken measure.
fn unit(embedding: &[f32]) -> Option<Vec<f32>> {
    let length = embedding.iter().map(|x| x * x).sum::<f32>().sqrt();
    (length > 1e-6 && embedding.iter().all(|x| x.is_finite())).then(|| embedding.iter().map(|x| x / length).collect())
}

/// How long some 16 kHz samples last.
fn audio_ms(samples: &[f32]) -> u64 {
    samples.len() as u64 * 1000 / crate::platform::SAMPLE_RATE as u64
}

fn channel(speaker: Speaker) -> usize {
    match speaker {
        Speaker::You => 0,
        Speaker::Others => 1,
    }
}

fn lost(losses: &Losses, reason: Reason, chunk: &Chunk) {
    losses.record(reason, chunk.start_ms, chunk.start_ms.saturating_add(audio_ms(&chunk.samples)));
}

/// When the microphone heard only the person: each change of `Frame::personal`, on the meeting clock.
///
/// The rule is the one of Anarlog (`crates/transcript/src/speaker_context.rs`, `PersonalMicrophone`,
/// https://github.com/fastrepl/anarlog at d96708d806b9b8153b7f4ed3132b325ae8e35111, MIT License, Copyright (c) 2023-present
/// Fastrepl, Inc.: see `../LICENSE-anarlog.txt`): a headset hears only the one who wears it, however the voice was split.
#[derive(Clone, Default)]
struct Personal {
    changes: Vec<(u64, bool)>,
}

impl Personal {
    fn hear(&mut self, at_ms: u64, only: bool) {
        if self.changes.last().map_or(only, |(_, last)| *last != only) {
            self.changes.push((at_ms, only));
        }
    }

    /// Whether only the person can be in this span: it was so from its start to its end.
    fn over(&self, start_ms: u64, end_ms: u64) -> bool {
        let at = self.changes.partition_point(|(from, _)| *from <= start_ms);
        at > 0 && self.changes[at - 1].1 && self.changes.get(at).is_none_or(|(from, _)| *from >= end_ms)
    }

    /// The job that writes a chunk down.
    fn write(&self, speaker: Speaker, chunk: Chunk) -> Job {
        let only = speaker == Speaker::You && self.over(chunk.start_ms, chunk.start_ms + audio_ms(&chunk.samples));
        Job::Final(speaker, chunk, only, Instant::now())
    }
}

/// Feeds the chunkers from the signals of the recording until it ends. It never blocks on the writer.
fn read(signals: &Receiver<Signal>, work: &SyncSender<Job>, meeting: &str, events: &Events, pace: &Pace, feed: Option<&Feed>, audio: Option<&audio::Recording>) {
    let mut said_behind = false;
    // Only a dev copy that was asked to (`keep`).
    let mut kept = keep::Keep::open(meeting);
    let mut chunkers = [Chunker::default(), Chunker::default()];
    let speakers = [Speaker::You, Speaker::Others];
    // For each channel: the speech (ms) that the last quick reading covered, and whether one is on show.
    let mut glanced = [0usize; 2];
    let mut previewing = [false; 2];
    // Quick readings that were due while the writer was busy, per channel, in the phrase that is being said.
    let mut skipped = [0usize; 2];
    let mut hand = |job: Job| {
        pace.waiting.fetch_add(1, Ordering::AcqRel);
        if let Err(error) = work.try_send(job) {
            pace.waiting.fetch_sub(1, Ordering::AcqRel);
            if let TrySendError::Full(Job::Final(_, chunk, ..)) | TrySendError::Disconnected(Job::Final(_, chunk, ..)) = error {
                lost(&pace.losses, Reason::Queue, &chunk);
                if !std::mem::replace(&mut said_behind, true) {
                    events(Event::State { meeting: meeting.to_owned(), state: "behind" });
                }
            }
        }
    };
    while let Ok(signal) = signals.recv() {
        match signal {
            Signal::Audio(Frame { speaker, start_ms, personal: only, samples }) => {
                if speaker == Speaker::You {
                    pace.personal.lock().unwrap().hear(start_ms, only);
                }
                if let (Speaker::Others, Some(feed)) = (speaker, feed) {
                    feed.hear(start_ms, &samples);
                }
                if let Some(kept) = kept.as_mut() {
                    kept.frame(speaker, start_ms, &samples);
                }
                if let Some(audio) = audio {
                    audio.frame(speaker, start_ms, &samples);
                }
                let at = channel(speaker);
                for chunk in chunkers[at].push(start_ms, &samples) {
                    hand(pace.personal.lock().unwrap().write(speaker, chunk));
                }
                match chunkers[at].open_phrase() {
                    Some((since, audio, voiced)) => {
                        if voiced < glanced[at] {
                            glanced[at] = 0;
                        }
                        let due = if glanced[at] == 0 { voiced >= FIRST_MS } else { voiced >= glanced[at] + STEP_MS };
                        if due && !pace.ready() {
                            skipped[at] += 1;
                        }
                        if due && pace.ready() {
                            let rate = crate::platform::SAMPLE_RATE as usize;
                            let tail = audio.len().saturating_sub(GLANCE_MAX_MS * rate / 1000);
                            let start_ms = since + (tail * 1000 / rate) as u64;
                            glanced[at] = voiced;
                            previewing[at] = true;
                            hand(Job::Glance(Glance { speaker, start_ms, samples: audio[tail..].to_vec(), queued: Instant::now() }));
                        }
                    }
                    None => {
                        if glanced[at] > 0 || skipped[at] > 0 {
                            // How often a quick reading was due and the writer was busy, in the phrase that just ended.
                            diagnostics::note(format_args!("phrase channel={} voiced_ms={} glances_skipped={}", CHANNELS[at], glanced[at], skipped[at]));
                        }
                        skipped[at] = 0;
                        glanced[at] = 0;
                        // The phrase ended: its final text (or nothing, for a click) replaces the provisional one.
                        if std::mem::take(&mut previewing[at]) {
                            hand(Job::Closed(speaker));
                        }
                    }
                }
            }
            Signal::Paused { .. } => {
                for (chunker, speaker) in chunkers.iter_mut().zip(speakers) {
                    chunker.flush().into_iter().for_each(|chunk| hand(pace.personal.lock().unwrap().write(speaker, chunk)));
                }
            }
            Signal::Held => hand(Job::Rest),
            Signal::Ended { .. } => break,
            Signal::Gap { .. } | Signal::Resumed { .. } => {}
        }
    }
    for (chunker, speaker) in chunkers.iter_mut().zip(speakers) {
        chunker.flush().into_iter().for_each(|chunk| hand(pace.personal.lock().unwrap().write(speaker, chunk)));
    }
}

#[cfg(test)]
mod tests;
#[cfg(all(test, unix))]
mod attribution;
#[cfg(all(test, unix))]
pub(crate) mod real_tests;
#[cfg(all(test, unix))]
mod speech_bench;
#[cfg(all(test, target_os = "macos"))]
mod voice_bench;
#[cfg(all(test, unix))]
mod speech_real_tests;
