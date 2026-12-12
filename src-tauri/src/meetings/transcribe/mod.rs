//! Transcription and speakers (stage S3): from the stream of a recording to the segments of its transcript.
//!
//! ```text
//! recorder --Signal--> reader thread --Chunk--> writer thread --Segment--> vault (sealed) + event to the webview
//!                      (chunker per channel)    (model helper, voices)
//! ```
//!
//! - `chunker`: cuts each channel at its pauses into chunks under 30 s. Silence never reaches the model.
//! - Provisional text (the sliding window of whisper.cpp's `stream` example): while a phrase is still being said, the
//!   reader hands the writer its audio so far every `STEP_MS` of speech (the last `GLANCE_MAX_MS` of it), and the helper
//!   reads it quickly (`Listening::hear_now`) with no voices and no change of the meeting's language. The words go to the
//!   views as `Event::Partial` and are replaced by the next one, then by the final segments of the same phrase. They live
//!   in memory only: no vault, no log, nothing but the event. One model context serves both, and a glance is only
//!   sent when the writer has nothing else to do and has rested as long as the last glance took (at most half of the
//!   time goes to glances), so the final text never waits for more than one.
//! - the model helper (`platform::Transcriber`): Whisper writes the chunk down in the language of the setting, and for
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
//! The audio lives in memory from the recorder to the helper and nowhere else. The queue of chunks is bounded: a writer
//! that falls behind (a slow device) drops the chunks it cannot hold and says `behind`, never takes memory.
//! The speaker ids are `you` for the person at the device, and `v1`, `v2`, ... for the voices of the meeting; the
//! segments are in the order of the writer, and the vault returns them sorted by time.

pub mod chunker;
pub mod speakers;
pub mod voices;

use super::{
    capture::{losses::{Losses, Reason}, Frame, Signal, Sink, Speaker, QUEUE},
    naming::Naming,
    recorder::Consumer,
    settings::Settings,
    vault::{Segment, Vault, Voiceprint},
};
#[cfg(test)]
use crate::platform::Language;
use crate::platform::{Code, Heard, Listening, ModelFiles, Speakers, Transcriber};
use super::{diagnostics, glossary};
use chunker::{Chunk, Chunker};
use speakers::{Diarist, Feed, Refresh, SpeakerFiles};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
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
    /// `unavailable` when the models cannot run (the reason went to the person as a warning), `done` or `incomplete` after the last.
    State { meeting: String, state: &'static str },
    Segments { meeting: String, segments: Vec<Segment> },
    /// The words of the phrase that a channel is saying now, provisional: each one replaces the one before it, and an
    /// empty `text` clears it (the final segments came, or the phrase was nothing). `channel` is `you` (the microphone) or
    /// `others`; `speaker` is the voice that spoke last in `others`. `since_ms` is where the phrase starts on the
    /// meeting clock. Never stored, never logged: a view shows it as text.
    #[serde(rename_all = "camelCase")]
    Partial { meeting: String, channel: &'static str, speaker: Option<String>, text: String, since_ms: u64 },
}

/// What the writer is asked to do: write a chunk down, read a phrase quickly, or forget the provisional text of a channel.
enum Job {
    /// A chunk to write down, and when the reader handed it over (for the diagnostics of a copy that is not a release).
    Final(Speaker, Chunk, Instant),
    Glance(Glance),
    Closed(Speaker),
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
/// The most audio of a phrase that a quick reading takes (its end: the words said last).
const GLANCE_MAX_MS: usize = 20_000;

/// What the reader and the writer share to pace the quick readings.
struct Pace {
    losses: Arc<Losses>,
    /// Jobs sent and not yet done.
    waiting: AtomicUsize,
    /// Milliseconds after `since` before another glance may start.
    rest_until: AtomicU64,
    since: Instant,
}

impl Pace {
    fn ready(&self) -> bool {
        self.waiting.load(Ordering::Acquire) == 0 && self.since.elapsed().as_millis() as u64 >= self.rest_until.load(Ordering::Acquire)
    }
}

type Events = Arc<dyn Fn(Event) + Send + Sync>;
type Warn = Arc<dyn Fn(Code) + Send + Sync>;
type Reading = Arc<dyn Fn() -> Settings + Send + Sync>;
/// Opens the model files for the helper, checked.
pub type Files = Arc<dyn Fn(&Settings) -> Result<ModelFiles, Code> + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Recovery {
    Waiting,
    Retrying,
}

pub struct Transcription {
    transcriber: Arc<dyn Transcriber>,
    vault: Arc<Vault>,
    files: Files,
    unavailable: Mutex<HashMap<String, Recovery>>,
    settings: Mutex<Reading>,
    events: Mutex<Events>,
    warn: Mutex<Warn>,
    /// Where the names of the voices live (S7): a merged voice speaks as the one it joined, and a voice that sounds like a
    /// known one takes its name.
    naming: Mutex<Option<Arc<Naming>>>,
    /// Who speaks when in the meeting channel, and the files of its models. None keeps the voices of the transcriber.
    speakers: Mutex<Option<(Arc<dyn Speakers>, SpeakerFiles)>>,
}

impl Transcription {
    pub fn new(transcriber: Arc<dyn Transcriber>, vault: Arc<Vault>, files: Files) -> Arc<Self> {
        Arc::new(Self {
            transcriber,
            vault,
            files,
            unavailable: Mutex::default(),
            settings: Mutex::new(Arc::new(Settings::default)),
            events: Mutex::new(Arc::new(|_| {})),
            warn: Mutex::new(Arc::new(|_| {})),
            naming: Mutex::new(None),
            speakers: Mutex::new(None),
        })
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

    pub fn check_files(&self, settings: &Settings) -> Result<(), Code> {
        (self.files)(settings).map(drop)
    }

    fn begin(self: &Arc<Self>, meeting: &str, losses: Arc<Losses>) -> Result<Sink, Code> {
        // Do not start capturing if even the marker of an unfinished meeting cannot be sealed.
        self.vault.edit_meta(meeting, |meta| meta.transcribing = true)?;
        let (signals, incoming) = sync_channel(QUEUE);
        let (work, waiting) = sync_channel(WAITING);
        let pace = Arc::new(Pace { losses, waiting: AtomicUsize::new(0), rest_until: AtomicU64::new(0), since: Instant::now() });
        let settings = (self.settings.lock().unwrap().clone())();
        let meeting = meeting.to_owned();
        let events = self.events.lock().unwrap().clone();
        let diarist = self.speakers.lock().unwrap().clone().map(|(speakers, files)| Diarist::start(speakers, files));
        let feed = diarist.as_ref().map(Diarist::feed);
        {
            let (meeting, events, pace) = (meeting.clone(), events.clone(), pace.clone());
            thread::Builder::new()
                .name("meeting-reader".into())
                .spawn(move || read(&incoming, &work, &meeting, &events, &pace, feed.as_ref()))
                .map_err(|_| "meetingsTranscribeFailed")?;
        }
        {
            let this = self.clone();
            // The writer holds the vault open until the last chunk is written, also after the recording stopped.
            let guard = self.vault.recording();
            thread::Builder::new()
                .name("meeting-writer".into())
                .spawn(move || {
                    let _guard = guard;
                    this.write(&meeting, &settings, waiting, &events, &pace, diarist);
                    // Publish the terminal state only after the sealed metadata is visible to the summary worker.
                    if let Err(code) = this.vault.edit_meta(&meeting, |meta| {
                        meta.losses = pace.losses.snapshot();
                        meta.transcribing = false;
                    }) {
                        pace.losses.record(Reason::Storage, 0, 0);
                        (this.warn.lock().unwrap().clone())(code);
                    }
                    let state = if pace.losses.partial() { "incomplete" } else { "done" };
                    events(Event::State { meeting, state });
                })
                .map_err(|_| "meetingsTranscribeFailed")?;
        }
        Ok(signals)
    }

    /// Writes the chunks down until the reader ends. Starts the helper first, which takes seconds.
    fn write(&self, meeting: &str, settings: &Settings, waiting: Receiver<Job>, events: &Events, pace: &Pace, diarist: Option<Diarist>) {
        events(Event::State { meeting: meeting.to_owned(), state: "loading" });
        let warn = self.warn.lock().unwrap().clone();
        let language = settings.language();
        let mut session = match self.open(settings) {
            Ok(session) => session,
            Err(code) => match self.recover(meeting, settings, &waiting, events, pace, code) {
                Some(session) => session,
                None => return,
            },
        };
        events(Event::State { meeting: meeting.to_owned(), state: "ready" });
        // The voice of the person and the words of their meetings, read once from the vault. None of them is a reason to
        // stop: a meeting with no print labels the microphone "you", and with no words gives the model no prompt.
        let enrolled = self.vault.owner_voice().ok().flatten().map(|embedding| voices::Enrolled { id: YOU.to_owned(), embedding }).into_iter().collect();
        let mut ledger = Ledger { enrolled, losses: pace.losses.clone(), ..Ledger::default() };
        let prompt = glossary::prompt(&self.vault.glossary().unwrap_or_default());
        let mut failures = 0;
        // What each channel shows as provisional text now, so a repeat is not sent twice.
        let mut shown: [String; 2] = Default::default();
        while let Ok(job) = waiting.recv() {
            let (speaker, chunk, queued) = match job {
                Job::Final(speaker, chunk, queued) => (speaker, chunk, queued),
                Job::Glance(glance) => {
                    let started = Instant::now();
                    let waited = started.duration_since(glance.queued);
                    // A failed quick reading is only a missing preview: the final pass tells the person if the helper is gone.
                    let read = session.hear_now(&glance.samples, language, &prompt);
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
                Job::Closed(speaker) => {
                    clear(meeting, speaker, &mut shown, events);
                    pace.waiting.fetch_sub(1, Ordering::AcqRel);
                    continue;
                }
            };
            // A new diarization of the meeting channel relabels what was said so far.
            if let Some(refresh) = diarist.as_ref().and_then(Diarist::latest) {
                self.apply(meeting, &mut ledger, &refresh, events);
            }
            // A short phrase waits a little for the next one of its speaker; one that waited long enough goes now.
            let due = ledger.release(chunk.start_ms);
            self.keep(meeting, &mut ledger, due, events, &warn);
            // With a voice enrolled the microphone is measured too, so a phrase of someone else in the room is not "you".
            let started = Instant::now();
            let heard = session.hear(&chunk.samples, language, speaker == Speaker::Others || !ledger.enrolled.is_empty(), &prompt);
            pace.waiting.fetch_sub(1, Ordering::AcqRel);
            diagnostics::note(format_args!(
                "final channel={} audio_ms={} waited_ms={} model_ms={} behind_ms={} queue={}",
                CHANNELS[channel(speaker)],
                audio_ms(&chunk.samples),
                started.duration_since(queued).as_millis(),
                started.elapsed().as_millis(),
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
                        ledger.book.confirmed = naming.confirmed(meeting);
                    }
                    let segments = ledger.segments_named(speaker, &chunk, heard, &named);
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
                    let opened = if failures < 3 { self.open(settings) } else { Err(code) };
                    session = match opened {
                        Ok(again) => again,
                        Err(code) => {
                            let Some(again) = self.recover(meeting, settings, &waiting, events, pace, code) else { break };
                            failures = 0;
                            events(Event::State { meeting: meeting.to_owned(), state: "ready" });
                            again
                        }
                    };
                }
            }
        }
        let rest = ledger.flush();
        self.keep(meeting, &mut ledger, rest, events, &warn);
        // The last diarization covers all of the meeting: it is the final transcript. Without one the voices of the
        // transcriber decide, unless a diarization already named them.
        match diarist.and_then(Diarist::finish) {
            Some(turns) => {
                let generation = ledger.generation + 1;
                self.apply(meeting, &mut ledger, &Refresh { generation, turns }, events);
            }
            None if !ledger.diarized => self.finish(meeting, &mut ledger, events),
            None => {}
        }
    }

    /// The speakers of the phrases of a chunk of the meeting channel, by the last diarization: one entry per phrase, None
    /// where it has no answer. The diarization that answered is applied first when the writer has not seen it yet.
    fn who(&self, meeting: &str, ledger: &mut Ledger, diarist: &Diarist, chunk: &Chunk, heard: &Heard, events: &Events) -> Vec<Option<String>> {
        let length = audio_ms(&chunk.samples);
        let spans: Vec<(u64, u64)> = heard
            .phrases
            .iter()
            .map(|phrase| {
                let start = phrase.start_ms.min(length);
                (chunk.start_ms + start, chunk.start_ms + phrase.end_ms.clamp(start, length))
            })
            .collect();
        let Some((generation, speakers)) = diarist.who(&spans) else { return Vec::new() };
        if generation != ledger.generation {
            if let Some(refresh) = diarist.latest() {
                self.apply(meeting, ledger, &refresh, events);
            }
        }
        if generation != ledger.generation {
            return Vec::new();
        }
        let naming = self.naming.lock().unwrap().clone();
        speakers
            .into_iter()
            .map(|speaker| {
                let id = ledger.voice_of(speaker?)?;
                Some(naming.as_ref().map_or(id.clone(), |naming| naming.alias(meeting, &id)))
            })
            .collect()
    }

    /// A diarization of the meeting channel: its speakers take the voices of the meeting one to one, by what each voice
    /// said, and every phrase of the channel takes the voice of the speaker that covers it most. A phrase that the person
    /// moved to another voice, or that is theirs ("you"), stays. The voiceprints follow the new labels.
    fn apply(&self, meeting: &str, ledger: &mut Ledger, refresh: &Refresh, events: &Events) {
        let mut speakers: Vec<u32> = refresh.turns.iter().map(|turn| turn.speaker).collect();
        speakers.sort_unstable();
        speakers.dedup();
        let mut weights: Vec<(u32, String, u64)> = Vec::new();
        let mut covered: Vec<(u64, u32)> = Vec::new();
        for (id, written) in &ledger.written {
            let Some(span) = written.others.filter(|_| written.label.as_deref() != Some(YOU)) else { continue };
            let Some(speaker) = speakers::speaker_of(&refresh.turns, span.0, span.1) else { continue };
            covered.push((*id, speaker));
            if let Some(label) = &written.label {
                let ms = span.1.saturating_sub(span.0).max(1);
                match weights.iter_mut().find(|(s, l, _)| *s == speaker && l == label) {
                    Some(entry) => entry.2 += ms,
                    None => weights.push((speaker, label.clone(), ms)),
                }
            }
        }
        let naming = self.naming.lock().unwrap().clone();
        if let Some(naming) = &naming {
            ledger.book.confirmed = naming.confirmed(meeting);
        }
        // A single confirmed identity outweighs an anonymous majority. A cluster spanning different
        // confirmed people cannot safely lend either name to new phrases.
        let mut anchors: HashMap<u32, HashSet<String>> = HashMap::new();
        for (speaker, voice, _) in &mut weights {
            if ledger.book.confirmed.contains(voice) {
                // A deliberate merge may have left both old ids in the writer's ledger.
                if let Some(naming) = &naming {
                    *voice = naming.alias(meeting, voice);
                }
                anchors.entry(*speaker).or_default().insert(voice.clone());
            }
        }
        weights.retain(|(speaker, voice, _)| anchors.get(speaker).is_none_or(|ids| ids.len() == 1 && ids.contains(voice)));
        ledger.voices = speakers::assign(&speakers, &weights).into_iter().collect();
        ledger.diarized = true;
        ledger.generation = refresh.generation;
        let mut targets: HashMap<u64, String> = HashMap::new();
        // In the order of the meeting, so a new voice gets the next number where it first speaks.
        covered.sort_unstable();
        for (id, speaker) in covered {
            if let Some(voice) = ledger.voice_of(speaker) {
                targets.insert(id, voice);
            }
        }
        let written = &ledger.written;
        let changed = self.vault.relabel_speakers(meeting, |segment| {
            let entry = written.get(&segment.id)?;
            // Only what this pass wrote: a segment whose speaker the person changed is theirs.
            if segment.speaker != entry.label {
                return None;
            }
            targets.get(&segment.id).cloned()
        }).unwrap_or_default();
        for segment in &changed {
            if let Some(written) = ledger.written.get_mut(&segment.id) {
                written.label = segment.speaker.clone();
            }
        }
        if !changed.is_empty() {
            events(Event::Segments { meeting: meeting.to_owned(), segments: changed });
        }
        diagnostics::note(format_args!("speakers applied={} speakers={} phrases={}", refresh.generation, speakers.len(), targets.len()));
        for (id, (print, speech_ms)) in ledger.prints() {
            let _ = self.vault.put_voiceprint(Some(meeting), &Voiceprint { id: id.clone(), name: None, embedding: print.clone() });
            if let Some(naming) = &naming {
                naming.voice_heard(meeting, &id, &print, speech_ms);
            }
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
    fn recover(&self, meeting: &str, settings: &Settings, waiting: &Receiver<Job>, events: &Events, pace: &Pace, mut code: Code) -> Option<Box<dyn Listening>> {
        loop {
            self.unavailable.lock().unwrap().insert(meeting.to_owned(), Recovery::Waiting);
            (self.warn.lock().unwrap().clone())(code);
            events(Event::State { meeting: meeting.to_owned(), state: "unavailable" });
            while self.unavailable.lock().unwrap().get(meeting) == Some(&Recovery::Waiting) {
                match waiting.recv_timeout(Duration::from_millis(100)) {
                    Ok(job) => {
                        pace.waiting.fetch_sub(1, Ordering::AcqRel);
                        if let Job::Final(_, chunk, _) = job {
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
            match self.open(settings) {
                Ok(session) => {
                    self.unavailable.lock().unwrap().remove(meeting);
                    return Some(session);
                }
                Err(failure) => code = failure,
            }
        }
    }

    fn open(&self, settings: &Settings) -> Result<Box<dyn Listening>, Code> {
        self.transcriber.open((self.files)(settings)?)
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
        for index in std::mem::take(&mut ledger.new_voices) {
            let voice = ledger.book.voice(index);
            let _ = self.vault.put_voiceprint(Some(meeting), &Voiceprint { id: voice.id.clone(), name: None, embedding: voice.centroid.clone() });
        }
        if !kept.is_empty() {
            events(Event::Segments { meeting: meeting.to_owned(), segments: kept });
        }
        // Reassign only the writer's own phrases. A manual correction always wins.
        let merges = ledger.book.take_merges();
        if !merges.is_empty() {
            let changed = self.vault.relabel_speakers(meeting, |segment| {
                if segment.speaker != ledger.written.get(&segment.id)?.label {
                    return None;
                }
                let speaker = segment.speaker.as_deref()?;
                merges.iter().find(|(from, _)| from == speaker).map(|(_, into)| into.clone())
            }).unwrap_or_default();
            for segment in &changed {
                if let Some(written) = ledger.written.get_mut(&segment.id) {
                    written.label = segment.speaker.clone();
                }
            }
            if !changed.is_empty() {
                events(Event::Segments { meeting: meeting.to_owned(), segments: changed });
            }
        }
        // A voice that has spoken long enough is measured against the known voices.
        if let Some(naming) = &naming {
            for index in std::mem::take(&mut ledger.touched) {
                let voice = ledger.book.voice(ledger.book.resolve(index));
                naming.voice_heard(meeting, &voice.id, &voice.centroid, voice.speech_ms());
            }
        }
        ledger.touched.clear();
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
        let changed = self.vault.relabel_speakers(meeting, |segment| {
            let entry = written.get(&segment.id)?;
            // Only what this pass wrote: a segment whose speaker the person changed is theirs.
            if segment.speaker != entry.label {
                return None;
            }
            let live = entry.live.as_deref()?;
            entry.observation.and_then(|at| done.of_observation.get(at).cloned().flatten()).or_else(|| done.by_live_voice.get(live).cloned())
        }).unwrap_or_default();
        if !changed.is_empty() {
            events(Event::Segments { meeting: meeting.to_owned(), segments: changed });
        }
        for (id, embedding, _) in &done.voices {
            let _ = self.vault.put_voiceprint(Some(meeting), &Voiceprint { id: id.clone(), name: None, embedding: embedding.clone() });
        }
    }
}

const CHANNELS: [&str; 2] = ["you", "others"];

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
    book: voices::Book,
    /// Voices made by the last chunk, for the writer to store.
    new_voices: Vec<usize>,
    /// Voices that the last chunk measured, for the writer to compare with the known voices.
    touched: Vec<usize>,
    /// The vault refused a segment and the person was told.
    warned: bool,
    /// What the meeting said lately, to tell a microphone that only hears the speakers from a person who talks.
    heard: Vec<Said>,
    /// What each segment is, for the final pass.
    written: HashMap<u64, Written>,
    /// A short phrase at the end of a chunk, for each channel, that waits for the next phrase of its speaker.
    held: [Option<Draft>; 2],
    /// The voices that the person enrolled ("you"). A sound that matches one is that voice, on any channel.
    enrolled: Vec<voices::Enrolled>,
    /// A diarization of the meeting channel has named its voices: from then on it names them, not the voices of the
    /// transcriber.
    diarized: bool,
    /// The diarization that `voices` comes from.
    generation: u64,
    /// The voice of the meeting of each speaker of that diarization; None for a speaker that has none yet.
    voices: HashMap<u32, Option<String>>,
    /// The voice that spoke last in the meeting channel, once it is diarized.
    last_others: Option<String>,
}

/// How a segment came to be: the live voice and the measured sound behind it, and the speaker as it was written.
struct Written {
    live: Option<String>,
    observation: Option<usize>,
    label: Option<String>,
    /// For a phrase of the meeting channel: when it was said, on the meeting clock.
    others: Option<(u64, u64)>,
    /// How the voice of the phrase sounds (unit), for the voiceprints.
    print: Option<Vec<f32>>,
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
    print: Option<Vec<f32>>,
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

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect()
}

impl Ledger {
    /// The voice that spoke last in the meeting channel: who a provisional phrase of it most likely belongs to.
    fn last_voice(&self) -> Option<String> {
        if self.diarized {
            return self.last_others.clone();
        }
        self.book.last().map(|index| self.book.id(self.book.resolve(index)).to_owned())
    }

    /// The voice of the meeting of a speaker of the last diarization. A speaker that had none gets a new one.
    fn voice_of(&mut self, speaker: u32) -> Option<String> {
        let slot = self.voices.get_mut(&speaker)?;
        if slot.is_none() {
            *slot = Some(self.book.fresh_id());
        }
        slot.clone()
    }

    /// The voiceprint of each voice of the meeting channel: the mean sound of its phrases, weighted by their length, and
    /// how long it spoke.
    fn prints(&self) -> HashMap<String, (Vec<f32>, u64)> {
        let mut sums: HashMap<String, (Vec<f32>, u64)> = HashMap::new();
        for written in self.written.values() {
            let (Some((start, end)), Some(label), Some(print)) = (written.others, &written.label, &written.print) else { continue };
            if label == YOU {
                continue;
            }
            let ms = end.saturating_sub(start).max(1);
            let entry = sums.entry(label.clone()).or_insert_with(|| (vec![0.0; print.len()], 0));
            if entry.0.len() != print.len() {
                continue;
            }
            for (sum, x) in entry.0.iter_mut().zip(print) {
                *sum += x * ms as f32;
            }
            entry.1 += ms;
        }
        sums.into_iter().filter_map(|(label, (sum, ms))| Some((label, (unit(&sum)?, ms)))).collect()
    }

    /// The voice of the meeting channel whose print is nearest a sound.
    fn nearest(&self, sound: &[f32]) -> Option<String> {
        let sound = unit(sound)?;
        self.prints()
            .into_iter()
            .filter(|(_, (print, _))| print.len() == sound.len())
            .map(|(label, (print, _))| (label, print.iter().zip(&sound).map(|(a, b)| a * b).sum::<f32>()))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(label, _)| label)
    }

    /// The segments of one chunk. A phrase is the same text as the one before it in the chunk only when the model looped.
    /// A phrase that is too short to read on a line of its own joins the next phrase of its speaker, inside the chunk, or
    /// waits at the end of it for the next chunk (`release` and `flush` let it go).
    #[cfg(test)]
    fn segments(&mut self, speaker: Speaker, chunk: &Chunk, heard: Heard) -> Vec<Segment> {
        self.segments_named(speaker, chunk, heard, &[])
    }

    /// The segments of one chunk (`segments`), where `named` holds the voice that the diarization gives each phrase of
    /// the meeting channel, if any.
    fn segments_named(&mut self, speaker: Speaker, chunk: &Chunk, heard: Heard, named: &[Option<String>]) -> Vec<Segment> {
        let length = chunk.samples.len() as u64 * 1000 / crate::platform::SAMPLE_RATE as u64;
        let mut local: HashMap<u32, Option<voices::Pick>> = HashMap::new();
        // The voices of the chunk that sound like the person's enrolled voice.
        let mut mine: HashSet<u32> = HashSet::new();
        // How each voice of the chunk sounds, for the voiceprints.
        let mut sounds: HashMap<u32, Vec<f32>> = HashMap::new();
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
                sounds.extend(unit(&voice.embedding).map(|print| (voice.id, print)));
                if diarized {
                    // The diarization names the voices of the meeting channel; the sound only keeps its print.
                    continue;
                }
                let pick = self.book.pick(&voice.embedding, voice.speech_ms);
                if pick.is_some_and(|pick| pick.new) {
                    self.new_voices.extend(pick.map(|pick| pick.index));
                }
                if let Some(pick) = pick {
                    if !self.touched.contains(&pick.index) {
                        self.touched.push(pick.index);
                    }
                }
                local.insert(voice.id, pick);
            }
        }
        let mut drafts: Vec<Draft> = Vec::new();
        for (at, phrase) in heard.phrases.into_iter().enumerate() {
            let text = phrase.text.trim().to_owned();
            if text.is_empty() || drafts.last().is_some_and(|last| last.text == text) {
                continue;
            }
            let pick = phrase.voice.and_then(|id| local.get(&id).copied().flatten());
            let sound = phrase.voice.and_then(|id| sounds.get(&id).cloned());
            let (live, observation) = match speaker {
                _ if phrase.voice.is_some_and(|id| mine.contains(&id)) => (Some(YOU.to_owned()), None),
                // The diarization names the phrase; between two of them, the voice whose print it sounds like most, or
                // who spoke last.
                Speaker::Others if diarized => {
                    let voice = named.get(at).cloned().flatten().or_else(|| sound.as_deref().and_then(|sound| self.nearest(sound))).or_else(|| self.last_others.clone());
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
            drafts.push(Draft { start_ms, end_ms, speaker: live.clone(), live, observation, text, others, print: sound.filter(|_| others) });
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
                    text: format!("{} {}", short.text, draft.text),
                    observation: draft.observation.or(short.observation),
                    print: draft.print.or(short.print),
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
                let others = draft.others.then_some((draft.start_ms, draft.end_ms));
                self.written.insert(self.next_id, Written { live: draft.live, observation: draft.observation, label: draft.speaker.clone(), others, print: draft.print });
                Segment { id: self.next_id, start_ms: draft.start_ms, end_ms: draft.end_ms, speaker: draft.speaker, text: draft.text }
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

/// Feeds the chunkers from the signals of the recording until it ends. It never blocks on the writer.
fn read(signals: &Receiver<Signal>, work: &SyncSender<Job>, meeting: &str, events: &Events, pace: &Pace, feed: Option<&Feed>) {
    let mut said_behind = false;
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
            if let TrySendError::Full(Job::Final(_, chunk, _)) | TrySendError::Disconnected(Job::Final(_, chunk, _)) = error {
                lost(&pace.losses, Reason::Queue, &chunk);
                if !std::mem::replace(&mut said_behind, true) {
                    events(Event::State { meeting: meeting.to_owned(), state: "behind" });
                }
            }
        }
    };
    while let Ok(signal) = signals.recv() {
        match signal {
            Signal::Audio(Frame { speaker, start_ms, samples }) => {
                if let (Speaker::Others, Some(feed)) = (speaker, feed) {
                    feed.hear(start_ms, &samples);
                }
                let at = channel(speaker);
                for chunk in chunkers[at].push(start_ms, &samples) {
                    hand(Job::Final(speaker, chunk, Instant::now()));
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
                    chunker.flush().into_iter().for_each(|chunk| hand(Job::Final(speaker, chunk, Instant::now())));
                }
            }
            Signal::Ended { .. } => break,
            Signal::Gap { .. } | Signal::Resumed { .. } => {}
        }
    }
    for (chunker, speaker) in chunkers.iter_mut().zip(speakers) {
        chunker.flush().into_iter().for_each(|chunk| hand(Job::Final(speaker, chunk, Instant::now())));
    }
}

#[cfg(test)]
mod tests;
#[cfg(all(test, target_os = "macos"))]
pub(crate) mod real_tests;
#[cfg(all(test, target_os = "macos"))]
#[path = "cohere_tests.rs"]
mod cohere_real_tests;
