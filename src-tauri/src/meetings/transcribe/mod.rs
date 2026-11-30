//! Transcription and speakers (stage S3): from the stream of a recording to the segments of its transcript.
//!
//! ```text
//! recorder --Signal--> reader thread --Chunk--> writer thread --Segment--> vault (sealed) + event to the webview
//!                      (chunker per channel)    (model helper, voices)
//! ```
//!
//! - `chunker`: cuts each channel at its pauses into chunks under 30 s. Silence never reaches the model.
//! - the model helper (`platform::Transcriber`): Whisper writes the chunk down in the language of the setting, and for
//!   the meeting channel it also separates the voices of the chunk and measures each (`voices`).
//! - `voices`: gives a voice a name that holds for the whole meeting (`v1`, `v2`, ...) with pyannote's published clustering,
//!   merges voices that converge, and runs one final pass over every embedding when the recording ends, so the final
//!   transcript fixes the live labels. The microphone is always `you`.
//! - Each phrase becomes a `Segment` with an id that never changes (1, 2, 3, ... in the order that the writer finishes
//!   them) and times on the meeting clock. It is appended to the vault at once, then announced to the webview as an
//!   `Event` (text for the live view, shown as text only). No log, title or notification ever holds it.
//!
//! The audio lives in memory from the recorder to the helper and nowhere else. The queue of chunks is bounded: a writer
//! that falls behind (a slow device) drops the chunks it cannot hold and says `behind`, never takes memory.
//! The speaker ids are `you` for the person at the device, and `v1`, `v2`, ... for the voices of the meeting; the
//! segments are in the order of the writer, and the vault returns them sorted by time.

pub mod chunker;
pub mod voices;

use super::{
    capture::{Frame, Signal, Sink, Speaker, QUEUE},
    naming::Naming,
    recorder::Consumer,
    settings::Settings,
    vault::{Segment, Vault, Voiceprint},
};
use crate::platform::{Code, Heard, Language, Listening, ModelFiles, Transcriber};
use chunker::{Chunk, Chunker};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        mpsc::{sync_channel, Receiver, SyncSender, TrySendError},
        Arc, Mutex,
    },
    thread,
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
    /// `unavailable` when the models cannot run (the reason went to the person as a warning), `done` after the last.
    State { meeting: String, state: &'static str },
    Segments { meeting: String, segments: Vec<Segment> },
}

type Events = Arc<dyn Fn(Event) + Send + Sync>;
type Warn = Arc<dyn Fn(Code) + Send + Sync>;
type Reading = Arc<dyn Fn() -> Settings + Send + Sync>;
/// Opens the model files for the helper, checked.
pub type Files = Arc<dyn Fn() -> Result<ModelFiles, Code> + Send + Sync>;

pub struct Transcription {
    transcriber: Arc<dyn Transcriber>,
    vault: Arc<Vault>,
    files: Files,
    settings: Mutex<Reading>,
    events: Mutex<Events>,
    warn: Mutex<Warn>,
    /// Where the names of the voices live (S7): a merged voice speaks as the one it joined, and a voice that sounds like a
    /// known one takes its name.
    naming: Mutex<Option<Arc<Naming>>>,
}

impl Transcription {
    pub fn new(transcriber: Arc<dyn Transcriber>, vault: Arc<Vault>, files: Files) -> Arc<Self> {
        Arc::new(Self {
            transcriber,
            vault,
            files,
            settings: Mutex::new(Arc::new(Settings::default)),
            events: Mutex::new(Arc::new(|_| {})),
            warn: Mutex::new(Arc::new(|_| {})),
            naming: Mutex::new(None),
        })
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
        Arc::new(move |meeting: &str| this.begin(meeting))
    }

    fn begin(self: &Arc<Self>, meeting: &str) -> Sink {
        let (signals, incoming) = sync_channel(QUEUE);
        let (work, waiting) = sync_channel(WAITING);
        let language = (self.settings.lock().unwrap().clone())().language();
        let meeting = meeting.to_owned();
        let events = self.events.lock().unwrap().clone();
        {
            let (this, meeting, events) = (self.clone(), meeting.clone(), events.clone());
            // The writer holds the vault open until the last chunk is written, also after the recording stopped.
            let guard = self.vault.recording();
            thread::Builder::new()
                .name("meeting-writer".into())
                .spawn(move || {
                    let _guard = guard;
                    this.write(&meeting, language, waiting, &events);
                    events(Event::State { meeting, state: "done" });
                })
                .ok();
        }
        thread::Builder::new().name("meeting-reader".into()).spawn(move || read(&incoming, &work, &meeting, &events)).ok();
        signals
    }

    /// Writes the chunks down until the reader ends. Starts the helper first, which takes seconds.
    fn write(&self, meeting: &str, language: Language, waiting: Receiver<(Speaker, Chunk)>, events: &Events) {
        events(Event::State { meeting: meeting.to_owned(), state: "loading" });
        let warn = self.warn.lock().unwrap().clone();
        let mut session = match self.open() {
            Ok(session) => session,
            Err(code) => {
                warn(code);
                events(Event::State { meeting: meeting.to_owned(), state: "unavailable" });
                // Nothing will be written, and the reader must not block on a queue that nobody empties.
                while waiting.recv().is_ok() {}
                return;
            }
        };
        events(Event::State { meeting: meeting.to_owned(), state: "ready" });
        let mut ledger = Ledger::default();
        let mut failures = 0;
        while let Ok((speaker, chunk)) = waiting.recv() {
            // A short phrase waits a little for the next one of its speaker; one that waited long enough goes now.
            let due = ledger.release(chunk.start_ms);
            self.keep(meeting, &mut ledger, due, events, &warn);
            match session.hear(&chunk.samples, language, speaker == Speaker::Others) {
                Ok(heard) => {
                    failures = 0;
                    let segments = ledger.segments(speaker, &chunk, heard);
                    self.keep(meeting, &mut ledger, segments, events, &warn);
                }
                Err(code) => {
                    failures += 1;
                    if failures >= 3 {
                        warn(code);
                        events(Event::State { meeting: meeting.to_owned(), state: "unavailable" });
                        while waiting.recv().is_ok() {}
                        break;
                    }
                    // The helper may have ended. Start it again once for the next chunk.
                    match self.open() {
                        Ok(again) => session = again,
                        Err(code) => {
                            warn(code);
                            events(Event::State { meeting: meeting.to_owned(), state: "unavailable" });
                            while waiting.recv().is_ok() {}
                            break;
                        }
                    }
                }
            }
        }
        let rest = ledger.flush();
        self.keep(meeting, &mut ledger, rest, events, &warn);
        self.finish(meeting, &mut ledger, events);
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
                Err(_) if !std::mem::replace(&mut ledger.warned, true) => warn("meetingsLocked"),
                Err(_) => {}
            }
        }
        for index in std::mem::take(&mut ledger.new_voices) {
            let voice = ledger.book.voice(index);
            let _ = self.vault.put_voiceprint(Some(meeting), &Voiceprint { id: voice.id.clone(), name: None, embedding: voice.centroid.clone() });
        }
        if !kept.is_empty() {
            events(Event::Segments { meeting: meeting.to_owned(), segments: kept });
        }
        // Two voices that became one: what was said as the younger one is the older one's.
        let merges = ledger.book.take_merges();
        if !merges.is_empty() {
            let changed = self.relabel(meeting, |segment| {
                let speaker = segment.speaker.as_deref()?;
                merges.iter().find(|(from, _)| from == speaker).map(|(_, into)| into.clone())
            });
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

    /// Writes again the segments whose speaker `change` names, and returns them as they are now. A segment that the
    /// vault cannot read or write stays as it was.
    fn relabel(&self, meeting: &str, change: impl Fn(&Segment) -> Option<String>) -> Vec<Segment> {
        let Ok(read) = self.vault.read(meeting) else { return Vec::new() };
        let mut changed = Vec::new();
        for segment in read.segments {
            let Some(speaker) = change(&segment).filter(|speaker| segment.speaker.as_deref() != Some(speaker.as_str())) else { continue };
            let segment = Segment { speaker: Some(speaker), ..segment };
            if self.vault.append_segment(meeting, &segment).is_ok() {
                changed.push(segment);
            }
        }
        changed
    }

    /// The final pass, when the recording ends: pyannote's clustering over every embedding of the meeting decides who
    /// spoke each phrase, so the final transcript does not depend on the order in which the chunks came. A voice
    /// keeps the id of the live voice that holds most of its speech (a name given during the meeting stays), and a
    /// phrase that the person moved to another voice is left where they put it. The voiceprints are the final ones.
    fn finish(&self, meeting: &str, ledger: &mut Ledger, events: &Events) {
        let done = ledger.book.finish();
        let naming = self.naming.lock().unwrap().clone();
        let written = &ledger.written;
        let changed = self.relabel(meeting, |segment| {
            let entry = written.get(&segment.id)?;
            // Only what this pass wrote: a segment whose speaker the person changed is theirs.
            if segment.speaker != entry.label {
                return None;
            }
            let live = entry.live.as_deref()?;
            let target = entry.observation.and_then(|at| done.of_observation.get(at).cloned().flatten()).or_else(|| done.by_live_voice.get(live).cloned())?;
            Some(naming.as_ref().map_or(target.clone(), |naming| naming.alias(meeting, &target)))
        });
        if !changed.is_empty() {
            events(Event::Segments { meeting: meeting.to_owned(), segments: changed });
        }
        for (id, embedding, _) in &done.voices {
            let _ = self.vault.put_voiceprint(Some(meeting), &Voiceprint { id: id.clone(), name: None, embedding: embedding.clone() });
        }
    }
}

/// What the writer knows of the meeting so far.
#[derive(Default)]
struct Ledger {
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
}

/// How a segment came to be: the live voice and the measured sound behind it, and the speaker as it was written.
struct Written {
    live: Option<String>,
    observation: Option<usize>,
    label: Option<String>,
}

/// A phrase before it has an id: it may still join the next one.
struct Draft {
    start_ms: u64,
    end_ms: u64,
    speaker: Option<String>,
    live: Option<String>,
    observation: Option<usize>,
    text: String,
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
    /// The segments of one chunk. A phrase is the same text as the one before it in the chunk only when the model looped.
    /// A phrase that is too short to read on a line of its own joins the next phrase of its speaker, inside the chunk, or
    /// waits at the end of it for the next chunk (`release` and `flush` let it go).
    fn segments(&mut self, speaker: Speaker, chunk: &Chunk, heard: Heard) -> Vec<Segment> {
        let length = chunk.samples.len() as u64 * 1000 / crate::platform::SAMPLE_RATE as u64;
        let mut local: HashMap<u32, Option<voices::Pick>> = HashMap::new();
        if speaker == Speaker::Others {
            for voice in &heard.voices {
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
        for phrase in heard.phrases {
            let text = phrase.text.trim().to_owned();
            if text.is_empty() || drafts.last().is_some_and(|last| last.text == text) {
                continue;
            }
            let (live, observation) = match speaker {
                Speaker::You => (Some(YOU.to_owned()), None),
                // A voice that was too short to measure, or a chunk with no voices, belongs to who spoke last.
                Speaker::Others => {
                    let pick = phrase.voice.and_then(|id| local.get(&id).copied().flatten());
                    (pick.map(|pick| pick.index).or(self.book.last()).map(|index| self.book.id(self.book.resolve(index)).to_owned()), pick.and_then(|pick| pick.observation))
                }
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
            drafts.push(Draft { start_ms, end_ms, speaker: live.clone(), live, observation, text });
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
                self.written.insert(self.next_id, Written { live: draft.live, observation: draft.observation, label: draft.speaker.clone() });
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

fn channel(speaker: Speaker) -> usize {
    match speaker {
        Speaker::You => 0,
        Speaker::Others => 1,
    }
}

/// Feeds the chunkers from the signals of the recording until it ends. It never blocks on the writer.
fn read(signals: &Receiver<Signal>, work: &SyncSender<(Speaker, Chunk)>, meeting: &str, events: &Events) {
    let mut said_behind = false;
    let mut chunkers = [Chunker::default(), Chunker::default()];
    let speakers = [Speaker::You, Speaker::Others];
    let mut send = |speaker: Speaker, chunk: Chunk| match work.try_send((speaker, chunk)) {
        Ok(()) => {}
        Err(TrySendError::Full(_)) => {
            if !std::mem::replace(&mut said_behind, true) {
                events(Event::State { meeting: meeting.to_owned(), state: "behind" });
            }
        }
        Err(TrySendError::Disconnected(_)) => {}
    };
    while let Ok(signal) = signals.recv() {
        match signal {
            Signal::Audio(Frame { speaker, start_ms, samples }) => {
                for chunk in chunkers[channel(speaker)].push(start_ms, &samples) {
                    send(speaker, chunk);
                }
            }
            Signal::Paused { .. } => {
                for (chunker, speaker) in chunkers.iter_mut().zip(speakers) {
                    chunker.flush().into_iter().for_each(|chunk| send(speaker, chunk));
                }
            }
            Signal::Ended { .. } => break,
            Signal::Gap { .. } | Signal::Resumed { .. } => {}
        }
    }
    for (chunker, speaker) in chunkers.iter_mut().zip(speakers) {
        chunker.flush().into_iter().for_each(|chunk| send(speaker, chunk));
    }
}

#[cfg(test)]
mod tests;
#[cfg(all(test, target_os = "macos"))]
mod real_tests;
