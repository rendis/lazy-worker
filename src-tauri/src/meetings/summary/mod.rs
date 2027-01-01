//! The summaries of a meeting (stage S5), written by the engine of the settings from transcript text only.
//!
//! ```text
//! transcription events --observe--> a worker thread per meeting
//!   formatting        new lines + a short tail of the document -> engine -> capitals, punctuation, lists. Once when the
//!                     meeting ends, in a few large batches; during the meeting only when the person turned it on
//!   running summary   on the schedule of the settings, or when the person asks ("Actualizar resumen")
//!   final summary     when the transcription ends: the whole transcript, in windows when it is long
//! ```
//!
//! - Formatting runs with the engine of the Formato profile, whichever it is (Gemma E4B on this device takes 6 to 7 s
//!   a pass, p6; a service takes a few seconds). It sends text only, never a picture (p6: a picture made the model invent).
//!   It costs a call for each pass, so it runs once, after the final summary, over every line that waits, in batches of
//!   `BATCH_CHARS` (`Settings::live_format` off, the default). With it on, a pass runs when a paragraph closes or `Schedule::every`
//!   has gone (`Schedule::due`), and its prompt starts with the fixed instructions and the words of the person, so a service
//!   that caches the start of a prompt can reuse it.
//!   The formatted text is a mask over the real text: the real segments stay in the vault and are what the summary cites,
//!   and the formatted text goes apart (`Vault::append_formatted`, `Event::Formatted`). A formatted line is kept only when
//!   it keeps the words of the real one (`prompt::plausible`).
//! - The summaries use the Resumen profile. "Regenerar resumen" writes the final summary again with a profile of the
//!   person's choice; it never touches the summary that the person edited.
//! - A summary item cites segment ids. Each cited id is checked against the transcript, and an item left with none is
//!   marked (`prompt::parse`). The summary is a text that the views show as text.
//! - Each summary, running or final, gives the meeting a title, unless the person typed or kept one first (`Vault::suggest_title`).
//! - The end-of-meeting pass replaces the lines (`transcribe::Event::State "improving"`, then `Replaced`): from "improving" on
//!   no live formatting or running summary starts, and one in flight is dropped when it comes back (`Live::generation`), so
//!   nothing written over the live words or ids lands after the pass. The live text is whole at "improving": the final
//!   summary, its title and the classification are written from it at once, as when there is no pass, and the person may
//!   ask for the summary again while the pass waits or reads. When the pass lands, the summary follows the new lines
//!   (`Vault::put_summary` re-points its sources), and it is written again only when the pass changed at least
//!   `REDO_SHARE` of the words and the person has not edited it. The formatting follows "done", over the words that stand.
//! - Deleting a meeting or keeping only its summary lets its transcript go at once (`Summaries::let_go`, called by the vault
//!   before it rewrites): the worker drops its lines and stops, an engine call is refused before it goes (`Guarded`), and
//!   the vault refuses a summary or formatted lines made from what was read before (`Vault::stand`).
//! - A process that stopped before the final summary or the formatting were over leaves `Meta::final_pending` /
//!   `Meta::format_pending`; the next one does them from the text that stands once the vault is open (`Summaries::resume`).
//! - The vault stays open while a meeting is worked on (`Vault::recording`), never while a worker only waits for the end pass.
//!   Nothing of a meeting reaches a log or a notification: events carry text only to the window, and a failure is a code.

pub mod decided;
pub mod people;
pub mod prompt;

use super::{
    engine::{claude::LIMIT, Engines, Prompt, Tokens, Writer, EXIT_OFFLINE, SIGNED_OUT, TOO_LONG, TRUNCATED, UNSET},
    export::Language,
    organize::Organizer,
    settings::{Engine as Choice, Profile, Role, Settings, SummaryLanguage},
    transcribe,
    vault::{Formatted, RecordingGuard, Segment, Stand, Vault},
};
use crate::platform::Code;
pub use people::Roster;
pub use prompt::{Summary, DEFAULT_INSTRUCTIONS};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const FAILED: Code = "meetingsSummaryFailed";
pub const NO_TRANSCRIPT: Code = "meetingsNoTranscript";
/// "Regenerar resumen" of a meeting that is still being recorded: its summary follows the recording.
pub const STILL_RECORDING: Code = "meetingsSummaryRecording";

/// How often a worker looks at its meeting when nothing wakes it.
const TICK: Duration = if cfg!(test) { Duration::from_millis(20) } else { Duration::from_secs(2) };
/// When the live correction runs a pass. The device's own engine is slower, so it waits longer between passes.
const LIVE: Schedule = if cfg!(test) {
    Schedule { every: Duration::from_millis(10), least: Duration::from_millis(10), lines: 8, pause: Duration::from_millis(10) }
} else {
    Schedule { every: Duration::from_secs(30), least: Duration::from_secs(10), lines: 8, pause: Duration::from_secs(8) }
};
/// The most characters of new lines that one formatting pass takes: the answer is as long, and a model writes a few thousand
/// tokens at most (`prompt::format` asks for 4000). A meeting of half an hour is a few passes at its end.
const BATCH_CHARS: usize = 12_000;
const RETRY_AFTER_FAILURE: Duration = if cfg!(test) { Duration::from_millis(10) } else { Duration::from_secs(60) };
/// The first running summary comes once the meeting has this many words, whatever the schedule, so a title is proposed
/// a minute or so into the meeting (about 30 s of speech) and not only at the first update of the schedule.
const EARLY_WORDS: usize = 60;
/// The lines of the document that go with new lines as context. Passes are batches, so a few lines are enough.
const TAIL: usize = 6;
/// Room that a prompt keeps for its rules and the earlier summary, out of an engine's budget.
const OVERHEAD: usize = 12_000;
/// A call that is too long for the window of its model is asked again with windows half as large, down to this size.
const LEAST_WINDOW: usize = 4_000;
/// The share of the words that the end pass must change for the final summary, written from the live text, to be written
/// again from the new one. The pass fixes a few words in a hundred (`speech_bench`: 4.5 % → 3.5 % WER), which changes no
/// point of a summary, and its sources follow the lines anyway; a tenth of the words is a transcript that read differently.
const REDO_SHARE: f32 = 0.10;
/// What an engine call or a write answers once the meeting let its transcript go. Never told: the person asked for it.
const GONE: Code = super::NOT_FOUND;

/// When a live formatting pass runs: not before `least` since the last one, and then when `every` has gone, or `lines` wait (a
/// paragraph), or nothing new came for `pause` (a paragraph closed).
#[derive(Clone, Copy, Debug)]
struct Schedule {
    every: Duration,
    least: Duration,
    lines: usize,
    pause: Duration,
}

impl Schedule {
    fn due(&self, pending: usize, since_pass: Duration, quiet: Duration) -> bool {
        pending > 0 && since_pass >= self.least && (since_pass >= self.every || pending >= self.lines || quiet >= self.pause)
    }
}

type Reading = Arc<dyn Fn() -> Settings + Send + Sync>;
type Events = Arc<dyn Fn(Event) + Send + Sync>;
type Warn = Arc<dyn Fn(Code) + Send + Sync>;

/// What the live view hears of the summaries of a meeting. Text for the window, and codes.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    /// `pass` is `format`, `running` or `final`; `state` is `queued` (the person asked and the worker has not started),
    /// `working`, `done`, `current` (asked, and nothing new since the last summary) or `failed`, with the code of why.
    State { meeting: String, pass: &'static str, state: &'static str, code: Option<Code> },
    /// Lines that were formatted, `{"kind": "formatted", "meeting", "lines": [{"id", "text"}]}` on `meeting-transcript`. The
    /// view shows the text in place of the line with the same id, and keeps the real text of that line for sources.
    Formatted { meeting: String, lines: Vec<Formatted> },
    Summary { meeting: String, summary: Summary },
    /// The classification of a meeting is done (`pass: "classify"` says it works): what it did by itself, or what it proposes.
    /// A view reads the meeting and the library again, since a folder may have been made.
    Classified { meeting: String, auto: bool, organized: Option<super::organize::Organized>, suggested: Option<super::organize::Suggested> },
    /// Where a pass of the summary is now, for the progress bar: `sending` (the lines are made ready and sent),
    /// `waiting` (the engine writes), `checking` (the sources of the answer are checked), `part` (part `part` of `of`
    /// of a long meeting) and `merging`. Each one is said when the work reaches it, never on a timer.
    Stage { meeting: String, pass: &'static str, stage: &'static str, part: Option<u32>, of: Option<u32> },
}

/// What a view that opens late needs to know of the passes of a meeting that runs (`floating::live`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub format: bool,
    pub running: bool,
    #[serde(rename = "final")]
    pub final_pass: bool,
    /// The person asked for a summary and the worker has not started it.
    pub queued: bool,
    /// Why the last running or final summary failed, until the next one starts.
    pub failed: Option<Code>,
    /// Why the live formatting is not working (`meetingsLocalMissing`: the model of this device is not downloaded).
    pub format_failed: Option<Code>,
    /// The type, tags and folder of the meeting are being decided.
    pub classify: bool,
    /// Why the last classification failed, until the next one starts.
    pub classify_failed: Option<Code>,
}

/// Says where a pass is (`Event::Stage`): the stage, and the part of a long meeting.
type Progress<'a> = &'a dyn Fn(&'static str, Option<(u32, u32)>);

#[derive(Default)]
struct Track {
    state: Mutex<Live>,
    wake: Condvar,
}

struct Live {
    segments: BTreeMap<u64, Segment>,
    /// Ids that went through formatting, whatever came of it.
    formatted: HashSet<u64>,
    /// When the last line came.
    last_line: Instant,
    /// The formatted text of those that it changed, which is the context of the next pass.
    masks: BTreeMap<u64, String>,
    /// Ids that the running summary has read.
    summarized: HashSet<u64>,
    running: Option<Summary>,
    last_summary: Instant,
    /// The early pass ran (`EARLY_WORDS`), or a running summary came before it.
    early: bool,
    request: bool,
    ended: bool,
    /// The end-of-meeting pass reads the meeting again (`transcribe::Event::State "improving"`) until the transcription
    /// ends: no live formatting or running summary starts, since the lines are about to be replaced.
    improving: bool,
    /// Moves when the pass starts and when it replaces the lines. A formatting or running summary that read the lines of an
    /// older generation is dropped when it comes back: it would put the live words or their ids over the pass's.
    generation: u64,
    /// The final summary of the ended meeting is over (written or failed): only formatting is left, so the person may ask for
    /// the summary again.
    finalized: bool,
    /// The final summary keeps its flag and is written later (`resume`), so the end pass does not write it too.
    waits: bool,
    incomplete: bool,
    /// The person deleted the meeting or kept only its summary (`Summaries::let_go`): its lines are gone from here, and
    /// nothing more is sent or written.
    gone: bool,
    /// The end pass replaced the lines, and the share of the words it changed (`changed_share`).
    replaced: bool,
    changed: f32,
    /// The final summary is still to be written (false for a meeting resumed after it was, `Summaries::resume`).
    final_pending: bool,
    /// The final summary of the live text was written: a summary written again after the pass need not classify.
    final_ok: bool,
    /// `resume` took the meeting up and holds `busy` for it until its final summary is over.
    resumed: bool,
    /// Whether this track should run end formatting (always true for live recordings; gated on resumed tracks so an
    /// already-tried format pass is not re-run when only summary is resumed later).
    run_format: bool,
    /// Codes the person already heard for this meeting.
    warned: HashSet<Code>,
    status: Status,
}

impl Live {
    /// The live work is over or about to be: the final summary comes next.
    fn closing(&self) -> bool {
        self.ended || self.improving
    }
}

impl Default for Live {
    fn default() -> Self {
        Self {
            segments: BTreeMap::new(),
            formatted: HashSet::new(),
            last_line: Instant::now(),
            masks: BTreeMap::new(),
            summarized: HashSet::new(),
            running: None,
            last_summary: Instant::now(),
            early: false,
            request: false,
            ended: false,
            improving: false,
            generation: 0,
            finalized: false,
            waits: false,
            incomplete: false,
            gone: false,
            replaced: false,
            changed: 0.0,
            final_pending: true,
            final_ok: false,
            resumed: false,
            run_format: true,
            warned: HashSet::new(),
            status: Status::default(),
        }
    }
}

/// What a run after the meeting does again: the final summary, the classification (type, tags, folder), and the title that
/// either proposes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Redo {
    pub summary: bool,
    pub classify: bool,
    pub title: bool,
}

impl Redo {
    pub const ALL: Redo = Redo { summary: true, classify: true, title: true };
    /// "Regenerar resumen": the summary and its title, never the classification.
    pub const SUMMARY: Redo = Redo { summary: true, classify: false, title: true };
}

pub struct Summaries {
    engines: Arc<Engines>,
    vault: Arc<Vault>,
    settings: Mutex<Reading>,
    events: Mutex<Events>,
    warn: Mutex<Warn>,
    tracks: Mutex<HashMap<String, Arc<Track>>>,
    /// Meetings that a summary of an ended meeting works on now: "Procesar de nuevo", "Regenerar resumen", the redo after
    /// the end pass, and the final summary of `resume`, one at a time per meeting.
    busy: Mutex<HashSet<String>>,
    /// Meetings that `resume` took up in this process. Each is tried once per launch: work that failed (a vault that takes
    /// no write, say) is never paid for again on the minute timer.
    /// Meetings already tried by `resume` in this run: `(summary_tried, format_tried)`, so a meeting formatted while
    /// summary was `Unset` does not spin every 60s, yet still summarizes as soon as a summary engine is chosen.
    resumed: Mutex<HashMap<String, (bool, bool)>>,
    /// One look of `resume` at a time: two at once would both start a summary of an engine that writes one.
    resuming: Mutex<()>,
    /// The trial summaries ("Guardarlo como prueba"), by meeting, in memory only.
    trials: Mutex<HashMap<String, Trial>>,
    organizer: Arc<Organizer>,
}

/// A trial summary of a finished meeting: written with the engine that the person chose for it, beside the summary of the
/// meeting, which it never replaces by itself. It lives in memory until the person keeps it or drops it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    /// `working`, `ready` or `failed`.
    pub state: &'static str,
    pub code: Option<Code>,
    pub summary: Option<Summary>,
    /// The engine, model and effort that write it.
    pub profile: Profile,
    #[serde(skip)]
    since: Stand,
    /// Which run wrote it: a run that was dropped, or followed by another, writes nothing.
    #[serde(skip)]
    run: u64,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

fn period(seconds: u32) -> Option<Duration> {
    (seconds > 0).then(|| Duration::from_secs(u64::from(seconds)))
}

impl Summaries {
    pub fn new(engines: Arc<Engines>, vault: Arc<Vault>) -> Arc<Self> {
        Arc::new(Self {
            engines: engines.clone(),
            vault: vault.clone(),
            settings: Mutex::new(Arc::new(Settings::default)),
            events: Mutex::new(Arc::new(|_| {})),
            warn: Mutex::new(Arc::new(|_| {})),
            tracks: Mutex::default(),
            busy: Mutex::default(),
            resumed: Mutex::default(),
            resuming: Mutex::default(),
            trials: Mutex::default(),
            organizer: Organizer::new(engines, vault),
        })
    }

    /// The organization of the library: types, tags, folders, and "Reorganizar".
    pub fn organizer(&self) -> Arc<Organizer> {
        self.organizer.clone()
    }

    pub fn set_settings(&self, settings: Reading) {
        self.organizer.set_settings(settings.clone());
        *self.settings.lock().unwrap() = settings;
    }

    pub fn set_events(&self, events: Events) {
        *self.events.lock().unwrap() = events;
    }

    /// Where a reason that the person must hear goes (a banner).
    pub fn set_warning(&self, warn: Warn) {
        *self.warn.lock().unwrap() = warn;
    }

    fn settings(&self) -> Settings {
        (self.settings.lock().unwrap().clone())()
    }

    fn emit(&self, event: Event) {
        (self.events.lock().unwrap().clone())(event);
    }

    /// The passes of a meeting that runs, for a view that opens in the middle of them.
    /// The person deleted the meeting or kept only its summary (the vault calls this first, `Vault::set_forget`): the worker
    /// drops the lines it holds, stops, and writes or sends nothing more; a call or a write in flight is dropped as it lands.
    pub fn let_go(&self, meeting: &str) {
        let track = self.tracks.lock().unwrap().get(meeting).cloned();
        if let Some(track) = track {
            let mut state = track.state.lock().unwrap();
            state.gone = true;
            state.segments.clear();
            state.formatted.clear();
            state.masks.clear();
            state.summarized.clear();
            state.running = None;
            state.request = false;
            state.generation += 1;
            track.wake.notify_all();
        }
    }

    /// Whether the work of `meeting` that read its lines at `since` must stop: the person let its transcript go since.
    fn gone(&self, meeting: &str, since: Stand, track: Option<&Track>) -> bool {
        track.is_some_and(|track| track.state.lock().unwrap().gone) || self.vault.stand(meeting).epoch != since.epoch
    }

    /// The meetings whose final summary or formatting a process that stopped left undone (`Meta::final_pending`,
    /// `Meta::format_pending`), done now from the text that stands: the audio is gone, so no end pass. Only while the vault
    /// is open (it never asks for Touch ID by itself) and takes writes (not read-only, the last write did not fail: the work
    /// could not clear its flag), never for a meeting that a worker or a summary asked again holds (`busy`), and once per
    /// meeting per launch (`resumed`). A meeting that ended with no engine chosen waits with its flag, and nothing is tried
    /// until the person chooses one: then its summary is written. The app calls it each minute, and when an engine is chosen.
    /// An engine that writes one summary at a time gets one meeting, and the next when it is written (`work`): the ones in
    /// line hold nothing, so the vault can lock between two.
    pub fn resume(self: &Arc<Self>) {
        let _one_look = self.resuming.lock().unwrap();
        let settings = self.settings();
        // While Claude Code waits for the person to sign in, or for its plan, its summaries wait too, and nothing is tried.
        let can_summarize = settings.summaries_enabled && settings.summary.engine != Choice::Unset && !self.engines.waits_for_claude(&settings.summary.engine);
        let can_format = settings.format_enabled && settings.format.engine != Choice::Unset;
        if self.vault.is_locked() || !self.vault.takes_writes() || (!can_summarize && !can_format) {
            return;
        }
        let Ok(unfinished) = self.vault.unfinished() else { return };
        // While the device that Meetings leaves through does not answer, nothing is tried: one look at the way out a minute,
        // not one try per meeting that fails, says so again and again.
        let passes = |resumed: &HashMap<String, (bool, bool)>, meeting: &str, final_pending: bool| {
            let (summary_tried, format_tried) = resumed.get(meeting).copied().unwrap_or((false, false));
            (can_summarize && final_pending && !summary_tried, can_format && !format_tried)
        };
        let (need_summary, need_format) = {
            let resumed = self.resumed.lock().unwrap();
            unfinished.iter().fold((false, false), |(sum, fmt), (meeting, final_pending)| {
                let (s, f) = passes(&resumed, meeting, *final_pending);
                (sum || s, fmt || f)
            })
        };
        // Only check the remote exit for the role(s) that actually have pending work, so local formatting is not blocked by an offline remote summary exit.
        let leaves = (need_summary && self.engines.leaves(&settings.summary.engine))
            || (need_format && self.engines.leaves(&settings.format.engine));
        if (!need_summary && !need_format) || (leaves && self.engines.exit().is_err()) {
            return;
        }
        let in_line = can_summarize && Engines::one_at_a_time(&settings.summary.engine);
        let mut writes = in_line && self.tracks.lock().unwrap().values().any(|track| {
            let state = track.state.lock().unwrap();
            state.resumed && state.final_pending && !state.finalized
        });
        for (meeting, final_pending) in unfinished {
            let (want_summary, want_format) = passes(&self.resumed.lock().unwrap(), &meeting, final_pending);
            if (!want_summary && !want_format) || (want_summary && writes) {
                continue;
            }
            let track = Arc::new(Track::default());
            track.state.lock().unwrap().ended = true;
            {
                let mut tracks = self.tracks.lock().unwrap();
                if tracks.contains_key(&meeting) || !self.busy.lock().unwrap().insert(meeting.clone()) {
                    continue;
                }
                tracks.insert(meeting.clone(), track.clone());
            }
            // The flags again, now that this track holds the meeting: a worker that finished between the list and here
            // cleared them before it let the meeting go.
            let flags = self.vault.unfinished().ok().and_then(|list| list.into_iter().find(|(id, _)| *id == meeting));
            let read = self.vault.read(&meeting);
            let (Some((_, final_pending)), Ok(read)) = (flags, read) else {
                self.tracks.lock().unwrap().remove(&meeting);
                self.busy.lock().unwrap().remove(&meeting);
                continue;
            };
            let (run_summary, run_format) = {
                let mut resumed = self.resumed.lock().unwrap();
                let entry = resumed.entry(meeting.clone()).or_insert((false, false));
                let run_summary = can_summarize && final_pending && !entry.0;
                let run_format = can_format && !entry.1;
                if run_summary {
                    entry.0 = true;
                }
                if run_format {
                    entry.1 = true;
                }
                (run_summary, run_format)
            };
            if !run_summary && !run_format {
                self.tracks.lock().unwrap().remove(&meeting);
                self.busy.lock().unwrap().remove(&meeting);
                continue;
            }
            {
                let mut state = track.state.lock().unwrap();
                state.segments = read.segments.iter().map(|segment| (segment.id, segment.clone())).collect();
                state.formatted = read.formatted.iter().map(|line| line.id).collect();
                state.masks = read.formatted.iter().map(|line| (line.id, line.text.clone())).collect();
                state.final_pending = run_summary;
                state.run_format = run_format;
                state.resumed = true;
            }
            let (this, guard, name) = (self.clone(), self.vault.recording(), meeting.clone());
            if thread::Builder::new().name("meeting-summary".into()).spawn(move || this.work(&name, &track, guard)).is_err() {
                self.tracks.lock().unwrap().remove(&meeting);
                self.busy.lock().unwrap().remove(&meeting);
            } else {
                writes |= in_line && run_summary;
            }
        }
    }

    pub fn status(&self, meeting: &str) -> Status {
        self.tracks.lock().unwrap().get(meeting).map(|track| track.state.lock().unwrap().status.clone()).unwrap_or_default()
    }

    fn state(&self, meeting: &str, pass: &'static str, state: &'static str, code: Option<Code>) {
        let track = self.tracks.lock().unwrap().get(meeting).cloned();
        if let Some(track) = track {
            let status = &mut track.state.lock().unwrap().status;
            // A request that comes while a pass works says nothing: the pass is already the answer.
            if state == "queued" && (status.running || status.final_pass) {
                return;
            }
            let on = state == "working";
            match pass {
                "format" => {
                    status.format = on;
                    if state != "working" {
                        status.format_failed = code;
                    }
                }
                "classify" => {
                    status.classify = on;
                    status.classify_failed = if state == "failed" { code } else { None };
                }
                _ => {
                    if pass == "final" {
                        status.final_pass = on;
                    } else {
                        status.running = on;
                    }
                    status.queued = state == "queued";
                    if state == "working" || state == "done" || state == "current" {
                        status.failed = None;
                    } else if state == "failed" {
                        status.failed = code;
                    }
                }
            }
        }
        self.emit(Event::State { meeting: meeting.to_owned(), pass, state, code });
    }

    fn stage(&self, meeting: &str, pass: &'static str) -> impl Fn(&'static str, Option<(u32, u32)>) + '_ {
        let meeting = meeting.to_owned();
        move |stage, part| self.emit(Event::Stage { meeting: meeting.clone(), pass, stage, part: part.map(|(part, _)| part), of: part.map(|(_, of)| of) })
    }

    /// Follows the events of the transcription: a meeting starts a worker, its segments feed it, and the end of the
    /// transcription brings the final summary.
    pub fn observe(self: &Arc<Self>, event: &transcribe::Event) {
        match event {
            transcribe::Event::State { meeting, state: "loading" } => {
                // A model change reports "loading" again mid-recording: the live track and its worker stay.
                let track = Arc::new(Track::default());
                let fresh = {
                    let mut tracks = self.tracks.lock().unwrap();
                    if tracks.contains_key(meeting) { false } else { tracks.insert(meeting.clone(), track.clone()); true }
                };
                if fresh {
                    let (this, meeting) = (self.clone(), meeting.clone());
                    let guard = self.vault.recording();
                    thread::Builder::new().name("meeting-summary".into()).spawn(move || this.work(&meeting, &track, guard)).ok();
                }
            }
            transcribe::Event::Segments { meeting, segments } => {
                if let Some(track) = self.tracks.lock().unwrap().get(meeting).cloned() {
                    let mut state = track.state.lock().unwrap();
                    if state.gone {
                        return;
                    }
                    state.segments.extend(segments.iter().map(|segment| (segment.id, segment.clone())));
                    state.last_line = Instant::now();
                    track.wake.notify_all();
                }
            }
            // The end-of-meeting pass gave every line again. A line formatted before keeps its formatting only where its text
            // stayed (the vault keeps the same ones); the others wait for the format pass.
            transcribe::Event::Replaced { meeting, segments } => {
                if let Some(track) = self.tracks.lock().unwrap().get(meeting).cloned() {
                    let mut state = track.state.lock().unwrap();
                    if state.gone {
                        return;
                    }
                    let fresh: BTreeMap<u64, Segment> = segments.iter().map(|segment| (segment.id, segment.clone())).collect();
                    let share = changed_share(state.segments.values(), fresh.values());
                    state.changed = state.changed.max(share);
                    state.replaced = true;
                    let unchanged: HashSet<u64> = fresh.values().filter(|segment| state.segments.get(&segment.id).is_some_and(|old| old.text == segment.text)).map(|segment| segment.id).collect();
                    state.formatted.retain(|id| unchanged.contains(id));
                    state.masks.retain(|id, _| unchanged.contains(id));
                    state.summarized.retain(|id| fresh.contains_key(id));
                    state.segments = fresh;
                    state.generation += 1;
                    state.last_line = Instant::now();
                    track.wake.notify_all();
                }
            }
            transcribe::Event::State { meeting, state: "improving" } => {
                if let Some(track) = self.tracks.lock().unwrap().get(meeting).cloned() {
                    let mut current = track.state.lock().unwrap();
                    current.improving = true;
                    current.generation += 1;
                    track.wake.notify_all();
                }
            }
            // "unavailable" is not terminal. The writer may still be draining the queue and sealing gaps.
            transcribe::Event::State { meeting, state: state @ ("done" | "incomplete") } => {
                if let Some(track) = self.tracks.lock().unwrap().get(meeting).cloned() {
                    let mut current = track.state.lock().unwrap();
                    current.incomplete = *state == "incomplete";
                    current.ended = true;
                    track.wake.notify_all();
                }
            }
            // Provisional text is for the views only: it is never counted, kept or summarized.
            transcribe::Event::State { .. } | transcribe::Event::Partial { .. } => {}
        }
    }

    /// "Actualizar resumen": a meeting that runs updates its running summary now. A meeting that ended gets its final
    /// summary written again (the engine of the settings may be another one by now).
    pub fn update(self: &Arc<Self>, meeting: &str) -> Result<(), Code> {
        let track = self.tracks.lock().unwrap().get(meeting).cloned().filter(|track| !track.state.lock().unwrap().finalized);
        if let Some(track) = track {
            // "queued" is said before the worker can see the request: its answer always comes after, and is what stays.
            if !track.state.lock().unwrap().closing() {
                self.state(meeting, "running", "queued", None);
            }
            let mut live = track.state.lock().unwrap();
            // The transcription ended (or its end pass runs): its worker writes the final summary next, which covers
            // everything. A request now would wait for a loop that is over and leave the view on "queued".
            if live.closing() {
                drop(live);
                self.state(meeting, "running", "current", None);
                return Ok(());
            }
            live.request = true;
            drop(live);
            track.wake.notify_all();
            return Ok(());
        }
        self.finalize_again(meeting, None, Redo::SUMMARY)
    }

    /// "Regenerar resumen": the final summary of a finished meeting, written again over the whole transcript with a profile
    /// that the person chose. It replaces the model's summary and its title, and leaves the summary that the person
    /// edited and the items that the person changed as they are.
    pub fn regenerate(self: &Arc<Self>, meeting: &str, profile: Profile) -> Result<(), Code> {
        if self.recording(meeting) {
            return Err(STILL_RECORDING);
        }
        self.finalize_again(meeting, Some(profile), Redo::SUMMARY)
    }

    /// "Procesar de nuevo": everything the app does after a meeting ends, once more, with the profile that the person chose for
    /// this run (the saved one unless they changed it, never saved): the final summary, the title it proposes, and the
    /// classification (type, tags, folder, title of the series). `redo` leaves out what the person unticked; it must keep the
    /// summary or the classification.
    pub fn process_again_with(self: &Arc<Self>, meeting: &str, profile: Profile, redo: Redo) -> Result<(), Code> {
        if !redo.summary && !redo.classify {
            return Err("badRequest");
        }
        if self.recording(meeting) {
            return Err(STILL_RECORDING);
        }
        self.finalize_again(meeting, Some(profile), redo)
    }

    /// "Guardarlo como prueba": a trial summary of a finished meeting with `profile`, in the background (`trial` says how it
    /// goes). A trial that is written already is left to finish.
    pub fn try_summary(self: &Arc<Self>, meeting: &str, profile: Profile) -> Result<(), Code> {
        static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if self.recording(meeting) {
            return Err(STILL_RECORDING);
        }
        let (read, since) = self.vault.read_standing(meeting)?;
        if read.summary_only || read.segments.is_empty() {
            return Err(NO_TRANSCRIPT);
        }
        let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        {
            let mut trials = self.trials.lock().unwrap();
            if trials.get(meeting).is_some_and(|trial| trial.state == "working") {
                return Ok(());
            }
            trials.insert(meeting.to_owned(), Trial { state: "working", code: None, summary: None, profile: profile.clone(), since, run });
        }
        let (this, meeting) = (self.clone(), meeting.to_owned());
        thread::Builder::new()
            .name("meeting-summary-trial".into())
            .spawn(move || {
                let gone = || this.gone(&meeting, since, None);
                let (segments, names, marked, style) = this.prepared(&meeting, read.segments);
                let written = this.metered(&meeting, Role::Summary, Some(&profile), &gone, |engine| final_summary(engine, &style, &segments, &names, &marked, &|_, _| {}));
                if let Some(trial) = this.trials.lock().unwrap().get_mut(&meeting).filter(|trial| trial.run == run) {
                    match written {
                        Ok(summary) => {
                            trial.state = "ready";
                            trial.summary = Some(summary);
                        }
                        Err(code) => {
                            trial.state = "failed";
                            trial.code = Some(code);
                        }
                    }
                }
            })
            .map_err(crate::journal::because_io("workerUnavailable"))?;
        Ok(())
    }

    /// The trial summary of a meeting, if any.
    pub fn trial(&self, meeting: &str) -> Option<Trial> {
        self.trials.lock().unwrap().get(meeting).cloned()
    }

    /// "Usar este": the trial summary that is ready becomes the summary of the meeting, and the trial goes.
    pub fn keep_trial(&self, meeting: &str) -> Result<(), Code> {
        let trial = self.trials.lock().unwrap().get(meeting).filter(|trial| trial.state == "ready").cloned().ok_or(GONE)?;
        let summary = trial.summary.ok_or(GONE)?;
        let written = self.vault.put_summary(meeting, trial.since, &summary.to_value())?;
        self.trials.lock().unwrap().remove(meeting);
        let summary = serde_json::from_value::<Summary>(written).unwrap_or(summary);
        self.emit(Event::Summary { meeting: meeting.to_owned(), summary });
        Ok(())
    }

    /// "Descartar": the trial summary goes; one that is still written is never kept.
    pub fn drop_trial(&self, meeting: &str) {
        self.trials.lock().unwrap().remove(meeting);
    }

    /// `process_again_with` the saved profile, as of the call, everything redone.
    #[cfg(test)]
    pub fn process_again(self: &Arc<Self>, meeting: &str) -> Result<(), Code> {
        self.process_again_with(meeting, self.settings().summary, Redo::ALL)
    }

    /// Whether the worker of a meeting still owns its summary: the meeting records, or its final summary is being written. Once
    /// that summary is over the worker only formats what waits, and the summary is the person's to ask for again.
    fn recording(&self, meeting: &str) -> bool {
        self.tracks.lock().unwrap().get(meeting).is_some_and(|track| !track.state.lock().unwrap().finalized)
    }

    fn finalize_again(self: &Arc<Self>, meeting: &str, profile: Option<Profile>, redo: Redo) -> Result<(), Code> {
        let (read, since) = self.vault.read_standing(meeting)?;
        if read.summary_only || read.segments.is_empty() {
            return Err(NO_TRANSCRIPT);
        }
        if !self.busy.lock().unwrap().insert(meeting.to_owned()) {
            return Ok(());
        }
        let (this, meeting) = (self.clone(), meeting.to_owned());
        thread::Builder::new()
            .name("meeting-summary-final".into())
            .spawn(move || {
                let _guard = this.vault.recording();
                let done = if redo.summary {
                    this.finalize(&meeting, read.segments, since, profile.as_ref(), redo, None)
                } else {
                    this.classify_kept(&meeting, read.summary, read.segments, profile.as_ref(), redo.title)
                };
                match done {
                    // The final summary that a stopped process left undone is written now: `resume` does not pay for it again.
                    Ok(()) => {
                        let _ = this.vault.edit_meta(&meeting, |meta| meta.final_pending = false);
                    }
                    Err(UNSET) => this.state(&meeting, "final", "failed", Some(UNSET)),
                    Err(code) => {
                        if !this.gone(&meeting, since, None) {
                            this.failed(&meeting, "final", code, None);
                        }
                    }
                }
                this.busy.lock().unwrap().remove(&meeting);
            })
            .ok();
        Ok(())
    }

    fn failed(&self, meeting: &str, pass: &'static str, code: Code, track: Option<&Track>) {
        crate::journal::event_paced("meeting", &[("part", "summary".into()), ("pass", pass.into()), ("code", code.into())], &[]);
        self.state(meeting, pass, "failed", Some(code));
        // A pass that repeats does not repeat its banner. The final summary always speaks: the meeting is over.
        let first = track.is_none_or(|track| pass == "final" || track.state.lock().unwrap().warned.insert(code));
        if first {
            (self.warn.lock().unwrap().clone())(code);
        }
    }

    /// The thread of one meeting: live work while it records, the final summary as soon as the live text is whole (the end
    /// pass starts, or the transcription ends without one), then the end of the pass, and the formatting of the words that
    /// stand. It holds the vault open while it works (`guard`), never while it only waits for the pass.
    fn work(self: &Arc<Self>, meeting: &str, track: &Arc<Track>, guard: RecordingGuard) {
        let mut guard = Some(guard);
        let mut last_pass = Instant::now();
        let mut retry_after = Instant::now();
        loop {
            let (over, improving) = {
                let state = track.state.lock().unwrap();
                let now = state.ended || state.gone || state.improving || state.request;
                let state = if now { state } else { track.wake.wait_timeout(state, TICK).unwrap().0 };
                (state.ended || state.gone, state.improving)
            };
            // The end pass replaces the lines: live work stops, and the final summary covers everything.
            if over || improving {
                break;
            }
            let settings = self.settings();
            // A summary that the person asked for goes first: formatting waits for the next turn of the loop.
            let asked = track.state.lock().unwrap().request;
            if !asked && settings.format_enabled && settings.live_format && Instant::now() >= retry_after {
                let schedule = LIVE;
                let (pending, quiet) = self.pending(track);
                if schedule.due(pending, last_pass.elapsed(), quiet) {
                    let result = self.format(meeting, track);
                    last_pass = Instant::now();
                    if self.format_result(meeting, track, result) {
                        retry_after = Instant::now() + RETRY_AFTER_FAILURE;
                    }
                }
            }
            let (request, due, early) = {
                let mut state = track.state.lock().unwrap();
                let fresh = state.segments.keys().any(|id| !state.summarized.contains(id));
                let due = settings.summaries_enabled && fresh && period(settings.live_summary_seconds).is_some_and(|every| state.last_summary.elapsed() >= every);
                // A schedule that is off sends nothing before the person asks, the early pass included.
                let early = settings.summaries_enabled && fresh && !state.early && settings.live_summary_seconds > 0
                    && state.segments.values().map(|segment| segment.text.split_whitespace().count()).sum::<usize>() >= EARLY_WORDS;
                (std::mem::take(&mut state.request), due, early)
            };
            if request || due || early {
                track.state.lock().unwrap().early = true;
                self.state(meeting, "running", "working", None);
                self.stage(meeting, "running")("sending", None);
                match self.running(meeting, track, &settings) {
                    Ok(true) => self.state(meeting, "running", "done", None),
                    Ok(false) => self.state(meeting, "running", "current", None),
                    Err(_) if track.state.lock().unwrap().gone => {}
                    Err(code) => self.failed(meeting, "running", code, Some(track)),
                }
                track.state.lock().unwrap().last_summary = Instant::now();
            }
        }
        // A request that came as the live work stopped: the final summary answers it, or nothing does (summaries off).
        let unanswered = {
            let mut state = track.state.lock().unwrap();
            std::mem::take(&mut state.request) && !state.gone
        };
        if unanswered {
            self.state(meeting, "running", "current", None);
        }
        self.conclude(meeting, track);
        if track.state.lock().unwrap().resumed {
            self.busy.lock().unwrap().remove(meeting);
        }
        // The end pass reads (or waits for its turn): the vault may lock meanwhile.
        {
            let mut state = track.state.lock().unwrap();
            if !state.ended && !state.gone {
                guard = None;
            }
            while !state.ended && !state.gone {
                state = track.wake.wait_timeout(state, TICK).unwrap().0;
            }
        }
        if guard.is_none() {
            let again = self.vault.recording();
            // A vault that locked keeps the formatting for later (`Meta::format_pending`, `resume`): nothing is sent from a
            // locked vault.
            guard = (!self.vault.is_locked()).then_some(again);
        }
        if guard.is_some() && !track.state.lock().unwrap().gone {
            self.redo(meeting, track);
            // Formatting waits for the final summary and covers what waits (all of it when the live correction was off), in
            // batches. On resumed tracks, only run and clear `format_pending` when formatting was requested for this run.
            let (resumed, run_format) = {
                let state = track.state.lock().unwrap();
                (state.resumed, state.run_format)
            };
            let format_on = self.settings().format_enabled;
            let mut offline = false;
            if format_on && run_format {
                while self.pending(track).0 > 0 && !track.state.lock().unwrap().gone {
                    let result = self.format(meeting, track);
                    // The way out is away: the meeting keeps its flag, and `resume` formats it when it answers again.
                    if result == Err(EXIT_OFFLINE) {
                        offline = true;
                        self.state(meeting, "format", "failed", Some(EXIT_OFFLINE));
                        if let Some(entry) = self.resumed.lock().unwrap().get_mut(meeting) {
                            entry.1 = false;
                        }
                        break;
                    }
                    if self.format_result(meeting, track, result) {
                        break;
                    }
                }
            }
            if !offline && !track.state.lock().unwrap().gone && (!resumed || (format_on && run_format)) {
                let _ = self.vault.edit_meta(meeting, |meta| meta.format_pending = false);
            }
        }
        self.tracks.lock().unwrap().remove(meeting);
        drop(guard);
        // The next one in line, unless the vault waited for this one to lock.
        let written = {
            let state = track.state.lock().unwrap();
            state.resumed && state.final_ok
        };
        if written && Engines::one_at_a_time(&self.settings().summary.engine) && !self.vault.lock_waits() {
            self.resume();
        }
    }

    /// The final summary, its title and the classification, from the live text that the vault holds now (whole: the end pass
    /// has not replaced it yet, or there is none). Only the person may ask for a summary of a meeting that lost enough to say
    /// so (`losses::worth_note`), and earlier notes stay as they are.
    fn conclude(&self, meeting: &str, track: &Track) {
        let (pending, resumed) = {
            let state = track.state.lock().unwrap();
            (state.final_pending && !state.gone, state.resumed)
        };
        let settings = self.settings();
        if pending && !settings.summaries_enabled {
            // Live recordings ending with summaries off clear `final_pending`; resumed tracks preserve it for later.
            if !resumed {
                let _ = self.vault.edit_meta(meeting, |meta| meta.final_pending = false);
            } else if let Some(entry) = self.resumed.lock().unwrap().get_mut(meeting) {
                entry.0 = false;
            }
            track.state.lock().unwrap().finalized = true;
            return;
        }
        if pending && resumed && settings.summary.engine == Choice::Unset {
            // Resumed while summary is unset: keep `final_pending` true and clear `summary_tried` so picking an engine resumes it.
            if let Some(entry) = self.resumed.lock().unwrap().get_mut(meeting) {
                entry.0 = false;
            }
            track.state.lock().unwrap().finalized = true;
            return;
        }
        let read = if pending { self.vault.read_standing(meeting).ok() } else { None };
        if let Some((read, since)) = read {
            let incomplete = {
                let mut state = track.state.lock().unwrap();
                // The recording sealed its losses before its end pass (`Transcription::improve`).
                state.incomplete |= read.loss_note;
                state.incomplete
            };
            if incomplete {
                self.state(meeting, "final", "failed", Some("meetingIncomplete"));
            } else if !read.summary_only && !read.segments.is_empty() {
                match self.finalize(meeting, read.segments, since, None, Redo::ALL, Some(track)) {
                    Ok(_) => track.state.lock().unwrap().final_ok = true,
                    Err(_) if self.gone(meeting, since, Some(track)) => {}
                    // No engine yet, or the device that Meetings leaves through is away: the meeting keeps its flag, and its summary
                    // is written once an engine is chosen or the device answers again (`resume`, each minute).
                    Err(code @ (UNSET | EXIT_OFFLINE)) => {
                        self.state(meeting, "final", "failed", Some(code));
                        if let Some(entry) = self.resumed.lock().unwrap().get_mut(meeting) {
                            entry.0 = false;
                        }
                        let mut state = track.state.lock().unwrap();
                        (state.finalized, state.waits) = (true, true);
                        return;
                    }
                    // The session of Claude Code ended, or its plan has no room left: the summary waits for the person to sign in, or for
                    // the plan, and the banner says it once.
                    Err(code @ (SIGNED_OUT | LIMIT)) if matches!(settings.summary.engine, Choice::Plan { plan: crate::meetings::settings::Plan::Claude, .. }) => {
                        if resumed {
                            self.state(meeting, "final", "failed", Some(code));
                        } else {
                            self.failed(meeting, "final", code, Some(track));
                        }
                        if let Some(entry) = self.resumed.lock().unwrap().get_mut(meeting) {
                            entry.0 = false;
                        }
                        let mut state = track.state.lock().unwrap();
                        (state.finalized, state.waits) = (true, true);
                        return;
                    }
                    Err(code) => self.failed(meeting, "final", code, Some(track)),
                }
            }
            if !self.gone(meeting, since, Some(track)) {
                let _ = self.vault.edit_meta(meeting, |meta| meta.final_pending = false);
            }
        }
        track.state.lock().unwrap().finalized = true;
    }

    /// After the end pass: the final summary again, from the new lines, when the pass changed at least `REDO_SHARE` of the
    /// words and the person has not edited the summary. Otherwise the summary stands, its sources re-pointed by the vault.
    /// A summary that the person asked for meanwhile finishes first.
    fn redo(&self, meeting: &str, track: &Track) {
        if !self.settings().summaries_enabled {
            return;
        }
        let (wanted, classify) = {
            let state = track.state.lock().unwrap();
            (state.replaced && state.changed >= REDO_SHARE && !state.waits && !state.incomplete && !state.gone, !state.final_ok)
        };
        if !wanted {
            return;
        }
        while !self.busy.lock().unwrap().insert(meeting.to_owned()) {
            if track.state.lock().unwrap().gone {
                return;
            }
            thread::sleep(TICK);
        }
        if let Ok((read, since)) = self.vault.read_standing(meeting) {
            if !read.edited && !read.summary_only && !read.segments.is_empty() {
                match self.finalize(meeting, read.segments, since, None, Redo { classify, ..Redo::ALL }, Some(track)) {
                    Ok(_) => {}
                    Err(_) if self.gone(meeting, since, Some(track)) => {}
                    Err(code) => self.failed(meeting, "final", code, Some(track)),
                }
            }
        }
        self.busy.lock().unwrap().remove(meeting);
    }

    /// How many lines wait to be formatted, and how long since the last one came.
    fn pending(&self, track: &Track) -> (usize, Duration) {
        let state = track.state.lock().unwrap();
        (state.segments.keys().filter(|id| !state.formatted.contains(id)).count(), state.last_line.elapsed())
    }

    /// Says what came of a formatting pass; `true` when it failed. Formatting is a nicety: with no engine chosen nothing is
    /// formatted and no banner shows (the views say it once with a quiet note, `Status::format_failed`).
    fn format_result(&self, meeting: &str, track: &Track, result: Result<(), Code>) -> bool {
        match result {
            Ok(()) => false,
            Err(UNSET) => {
                self.state(meeting, "format", "failed", Some(UNSET));
                true
            }
            Err(code) => {
                self.failed(meeting, "format", code, Some(track));
                true
            }
        }
    }

    /// `Engines::run_metered`, with what the calls used kept in the meeting (`Vault::add_usage`). No call goes out once `gone`
    /// says the meeting let its transcript go (`Guarded`).
    fn metered<T>(&self, meeting: &str, role: Role, profile: Option<&Profile>, gone: &(dyn Fn() -> bool + Sync), work: impl Fn(&dyn Writer) -> Result<T, Code>) -> Result<T, Code> {
        let (result, spent) = self.engines.run_metered(role, profile, |engine| work(&Guarded { inner: engine, gone }));
        let _ = self.vault.add_usage(meeting, spent);
        result
    }

    /// How the voices of the meeting are called, for the lines that the engine reads and for the tokens of the summary: the
    /// confirmed name, else the proposed one, else "Person n". `speakers` are the lines of the meeting that are known.
    fn roster<'a>(&self, meeting: &str, speakers: impl IntoIterator<Item = &'a Segment>) -> Roster {
        Roster::of(&self.vault.voices(meeting).unwrap_or_default(), self.settings().owner_name.as_deref(), speakers)
    }

    /// One pass of live formatting over the lines that wait, with the tail of the document as context.
    fn format(&self, meeting: &str, track: &Track) -> Result<(), Code> {
        // Before the lines are read: a delete or keep-only from here on refuses the call and the write.
        let since = self.vault.stand(meeting);
        let (tail, pending, generation) = {
            let state = track.state.lock().unwrap();
            if state.gone {
                return Ok(());
            }
            let ordered: Vec<&Segment> = {
                let mut all: Vec<&Segment> = state.segments.values().collect();
                all.sort_by_key(|segment| (segment.start_ms, segment.id));
                all
            };
            let Some(first) = ordered.iter().position(|segment| !state.formatted.contains(&segment.id)) else { return Ok(()) };
            // The context is the text as it shows now: formatted where the formatting changed it.
            let tail: Vec<Segment> = ordered[first.saturating_sub(TAIL)..first]
                .iter()
                .map(|segment| Segment { text: state.masks.get(&segment.id).cloned().unwrap_or_else(|| segment.text.clone()), ..(*segment).clone() })
                .collect();
            let pending: Vec<Segment> = ordered[first..].iter().filter(|segment| !state.formatted.contains(&segment.id)).map(|segment| (*segment).clone()).collect();
            (tail, pending, state.generation)
        };
        // A retry after "the model is missing" stays quiet until it works: the view already says it.
        if self.status(meeting).format_failed != Some(UNSET) {
            self.state(meeting, "format", "working", None);
        }
        let names = self.roster(meeting, pending.iter().chain(&tail));
        // The words of the person's meetings are context for the engine. A vault that cannot answer gives none.
        let words = self.vault.glossary().unwrap_or_default();
        let tail_lines: Vec<String> = tail.iter().map(|segment| prompt::line(segment, &names)).collect();
        let gone = || self.gone(meeting, since, Some(track));
        let (asked, answer) = self.metered(meeting, Role::Format, None, &gone, |engine: &dyn Writer| {
            // Half of the budget is for the new lines, as the answer is about as long, and a batch is bounded by what a model writes.
            let mut taken = Vec::new();
            let mut size = 0;
            for segment in &pending {
                size += segment.text.len() + 24;
                if size > (engine.budget() / 2).min(BATCH_CHARS) && !taken.is_empty() {
                    break;
                }
                taken.push(segment);
            }
            let lines: Vec<String> = taken.iter().map(|segment| prompt::line(segment, &names)).collect();
            let asked: HashSet<u64> = taken.iter().map(|segment| segment.id).collect();
            engine.complete(&prompt::format(&tail_lines, &lines, &words)).map(|answer| (asked, answer))
        })?;
        let found = prompt::parse_formatted(&answer, &asked);
        let mut changed = Vec::new();
        {
            let mut state = track.state.lock().unwrap();
            // The end pass started or replaced the lines meanwhile: this answer formats words that are gone. Its lines wait
            // for the next pass, over the new words.
            if state.generation != generation {
                drop(state);
                self.state(meeting, "format", "done", None);
                return Ok(());
            }
            for id in &asked {
                state.formatted.insert(*id);
                let Some(segment) = state.segments.get(id) else { continue };
                let Some(text) = found.get(id).filter(|text| prompt::plausible(&segment.text, text)) else { continue };
                state.masks.insert(*id, text.clone());
                changed.push(Formatted { id: *id, text: text.clone() });
            }
            changed.sort_by_key(|line| line.id);
            // The real text stays as it was heard: only the mask is stored, apart. Still under the track's lock, so the
            // pass cannot start and land between the check and the write.
            if self.vault.append_formatted(meeting, since, &changed).is_err() {
                changed.clear();
            }
        }
        if !changed.is_empty() {
            self.emit(Event::Formatted { meeting: meeting.to_owned(), lines: changed });
        }
        self.state(meeting, "format", "done", None);
        Ok(())
    }

    /// The running summary: the earlier one and the lines that came since.
    /// `Ok(false)` when nothing came since the last summary and nothing was written.
    fn running(&self, meeting: &str, track: &Track, settings: &Settings) -> Result<bool, Code> {
        let since = self.vault.stand(meeting);
        let (marks, marked_lines, daily) = self.vault.read(meeting).map(|read| (read.marks, read.marked, is_daily(read.item.kind.as_deref()))).unwrap_or_default();
        let voices = self.vault.voices(meeting).unwrap_or_default();
        let (before, new, known, marked, roster, generation) = {
            let state = track.state.lock().unwrap();
            let roster = Roster::of(&voices, settings.owner_name.as_deref(), state.segments.values());
            let mut new: Vec<&Segment> = state.segments.values().filter(|segment| !state.summarized.contains(&segment.id)).collect();
            new.sort_by_key(|segment| (segment.start_ms, segment.id));
            let marked = prompt::marked(&state.segments.values().collect::<Vec<_>>(), &marks, &marked_lines);
            (state.running.clone(), new.iter().map(|segment| (segment.id, prompt::line(segment, &roster))).collect::<Vec<_>>(), state.segments.keys().copied().collect::<HashSet<u64>>(), marked, roster, state.generation)
        };
        // Nothing heard and nothing written before: there is nothing to summarize, even when the person asks.
        if new.is_empty() {
            return Ok(false);
        }
        let lines: Vec<String> = new.iter().map(|(_, line)| line.clone()).collect();
        let progress = self.stage(meeting, "running");
        let style = prompt::Style { language: settings.summary_language, instructions: settings.summary_instructions.clone(), daily };
        let gone = || self.gone(meeting, since, Some(track));
        let mut summary = self.metered(meeting, Role::Summary, None, &gone, |engine| {
            shrinking(engine.budget().saturating_sub(OVERHEAD).max(1000), |budget| {
                let mut summary = before.clone();
                let windows = if lines.is_empty() { vec![Vec::new()] } else { prompt::windows(&lines, budget) };
                let count = u32::try_from(windows.len()).unwrap_or(u32::MAX);
                for (index, window) in windows.iter().enumerate() {
                    if count > 1 {
                        progress("part", Some((u32::try_from(index + 1).unwrap_or(u32::MAX), count)));
                    }
                    summary = Some(ask(engine, &prompt::running(&style, summary.as_ref(), window, &marked, &roster), &known, true, &progress)?);
                }
                summary.ok_or(FAILED)
            })
        })?;
        {
            let mut state = track.state.lock().unwrap();
            // The end pass started or replaced the lines meanwhile: this summary cites ids that may be gone, and the final
            // summary comes after the pass anyway.
            if state.generation != generation || state.gone {
                return Ok(false);
            }
            let language = language_of(style.language, &summary);
            summary.settle(|id| state.segments.get(&id), &roster, language);
            // Under the track's lock, so the pass cannot start and land between the check and the write.
            self.vault.put_summary(meeting, since, &summary.to_value())?;
            state.summarized.extend(new.iter().map(|(id, _)| *id));
            state.running = Some(summary.clone());
        }
        if let Some(title) = summary.title.as_deref() {
            let _ = self.vault.suggest_title(meeting, title);
        }
        self.emit(Event::Summary { meeting: meeting.to_owned(), summary });
        Ok(true)
    }

    /// The final summary of the whole transcript, and the title that comes from it. `since` is where the transcript stood
    /// when `segments` were read: nothing is sent or written once the meeting let it go, and the summary follows the lines of
    /// an end pass that landed meanwhile (`Vault::put_summary`).
    /// What a final summary reads: the lines in order, the names of the voices, the lines that the person marked, and the style.
    fn prepared(&self, meeting: &str, mut segments: Vec<Segment>) -> (Vec<Segment>, Roster, Vec<u64>, prompt::Style) {
        segments.sort_by_key(|segment| (segment.start_ms, segment.id));
        let names = self.roster(meeting, &segments);
        let (marks, marked_lines, daily) = self.vault.read(meeting).map(|read| (read.marks, read.marked, is_daily(read.item.kind.as_deref()))).unwrap_or_default();
        let marked = prompt::marked(&segments.iter().collect::<Vec<_>>(), &marks, &marked_lines);
        let settings = self.settings();
        let style = prompt::Style { language: settings.summary_language, instructions: settings.summary_instructions.clone(), daily };
        (segments, names, marked, style)
    }

    fn finalize(&self, meeting: &str, segments: Vec<Segment>, since: Stand, profile: Option<&Profile>, redo: Redo, track: Option<&Track>) -> Result<(), Code> {
        let (segments, names, marked, style) = self.prepared(meeting, segments);
        self.state(meeting, "final", "working", None);
        let progress = self.stage(meeting, "final");
        progress("sending", None);
        let gone = || self.gone(meeting, since, track);
        let summary = self.metered(meeting, Role::Summary, profile, &gone, |engine| {
            final_summary(engine, &style, &segments, &names, &marked, &progress)
        })?;
        let written = self.vault.put_summary(meeting, since, &summary.to_value())?;
        let summary = serde_json::from_value::<Summary>(written).unwrap_or(summary);
        if let Some(title) = summary.title.as_deref().filter(|_| redo.title) {
            let _ = self.vault.suggest_title(meeting, title);
        }
        self.emit(Event::Summary { meeting: meeting.to_owned(), summary: summary.clone() });
        self.state(meeting, "final", "done", None);
        if redo.classify && !gone() {
            self.classify(meeting, &summary, &segments, &names, profile, redo.title);
        }
        Ok(())
    }

    /// "Procesar de nuevo" with the summary unticked: only the classification, from the summary that the meeting keeps.
    fn classify_kept(&self, meeting: &str, kept: Option<serde_json::Value>, mut segments: Vec<Segment>, profile: Option<&Profile>, title: bool) -> Result<(), Code> {
        let summary = kept.and_then(|value| serde_json::from_value::<Summary>(value).ok()).ok_or(NO_TRANSCRIPT)?;
        segments.sort_by_key(|segment| (segment.start_ms, segment.id));
        let names = self.roster(meeting, &segments);
        self.classify(meeting, &summary, &segments, &names, profile, title);
        Ok(())
    }

    /// The call after the final summary: type, tags, folder and the title of the series (`Organizer::classify`), with the
    /// profile of the summary that ran. It never fails the summary: a failure is told as `classify` failed, and "Procesar de
    /// nuevo" tries again.
    fn classify(&self, meeting: &str, summary: &Summary, segments: &[Segment], names: &Roster, profile: Option<&Profile>, title: bool) {
        self.state(meeting, "classify", "working", None);
        let stage = self.stage(meeting, "classify");
        let reading = crate::meetings::organize::organizer::Reading { summary: summary.clone(), segments: segments.to_vec(), roster: names.clone() };
        match self.organizer.classify(meeting, reading, profile, title, &|stage_name| stage(stage_name, None)) {
            Ok(outcome) => {
                self.emit(Event::Classified { meeting: meeting.to_owned(), auto: outcome.auto, organized: outcome.organized, suggested: outcome.suggested });
                self.state(meeting, "classify", "done", None);
            }
            Err(code) => self.state(meeting, "classify", "failed", Some(code)),
        }
    }
}

/// An engine that answers only while the meeting keeps the transcript that its lines came from: once the person deletes the
/// meeting or keeps only its summary, no call goes out, the next window or the formatting of the next batch included.
struct Guarded<'a> {
    inner: &'a dyn Writer,
    gone: &'a (dyn Fn() -> bool + Sync),
}

impl Writer for Guarded<'_> {
    fn counted(&self, prompt: &Prompt) -> Result<(String, Tokens), Code> {
        if (self.gone)() {
            return Err(GONE);
        }
        self.inner.counted(prompt)
    }

    fn budget(&self) -> usize {
        self.inner.budget()
    }
}

/// The share of the words of two transcripts that differ, as bags of words (order does not count): 0 when the end pass
/// changed nothing, 1 when no word stayed.
fn changed_share<'a>(before: impl Iterator<Item = &'a Segment>, after: impl Iterator<Item = &'a Segment>) -> f32 {
    fn bag<'a>(lines: impl Iterator<Item = &'a Segment>) -> (HashMap<String, usize>, usize) {
        let mut words = HashMap::new();
        let mut total = 0;
        for word in lines.flat_map(|line| line.text.split_whitespace()) {
            *words.entry(word.to_lowercase()).or_insert(0) += 1;
            total += 1;
        }
        (words, total)
    }
    let ((old, old_total), (new, new_total)) = (bag(before), bag(after));
    let most = old_total.max(new_total);
    if most == 0 {
        return 0.0;
    }
    let same: usize = new.iter().map(|(word, count)| (*count).min(old.get(word).copied().unwrap_or(0))).sum();
    1.0 - same as f32 / most as f32
}

/// Summarize stable lines in chronological order. Each part can cite only its own
/// lines, even if another part of the same meeting happens to have the cited id.
pub(super) fn final_summary(
    engine: &dyn Writer, style: &prompt::Style, segments: &[Segment], names: &Roster, marked: &[u64], progress: Progress,
) -> Result<Summary, Code> {
    let known: HashSet<_> = segments.iter().map(|segment| segment.id).collect();
    let lines: Vec<_> = segments.iter().map(|segment| prompt::line(segment, names)).collect();
    let mut summary = shrinking(engine.budget().saturating_sub(OVERHEAD).max(1000), |budget| {
        let windows = prompt::windows(&lines, budget);
        if windows.len() <= 1 {
            return ask(engine, &prompt::summary(style, windows.first().map_or(&[][..], Vec::as_slice), marked), &known, false, progress);
        }
        let count = u32::try_from(windows.len()).unwrap_or(u32::MAX);
        let mut remaining = segments.iter();
        let mut parts = Vec::with_capacity(windows.len());
        for (index, window) in windows.iter().enumerate() {
            progress("part", Some((u32::try_from(index + 1).unwrap_or(u32::MAX), count)));
            let ids: HashSet<_> = remaining.by_ref().take(window.len()).map(|line| line.id).collect();
            let important: Vec<_> = marked.iter().copied().filter(|id| ids.contains(id)).collect();
            parts.push(ask(engine, &prompt::summary(style, window, &important), &ids, false, progress)?);
        }
        progress("merging", None);
        ask(engine, &prompt::merge(style, &parts, names), &known, false, progress)
    })?;
    let by_id: HashMap<_, _> = segments.iter().map(|line| (line.id, line)).collect();
    let language = language_of(style.language, &summary);
    summary.settle(|id| by_id.get(&id).copied(), names, language);
    Ok(summary)
}

/// Whether a meeting of this type is summarized as a daily (`organize::kinds`, key `daily`).
fn is_daily(kind: Option<&str>) -> bool {
    kind == Some(super::organize::kinds::DAILY)
}

/// The language of the names of people that the program writes in a summary (a task, the sections of version 1): the one of
/// the setting, or the one that the summary came in when it follows what the people speak.
fn language_of(language: SummaryLanguage, summary: &Summary) -> Language {
    let spanish = match language {
        SummaryLanguage::Es => true,
        SummaryLanguage::En => false,
        SummaryLanguage::AsSpoken => {
            let texts = summary.overview.iter().chain(summary.tasks.iter().map(|task| &task.text)).chain(summary.topics.iter().flat_map(|topic| topic.points.iter().map(|point| &point.text)));
            people::reads_spanish(&texts.map(String::as_str).collect::<Vec<_>>().join(" "))
        }
    };
    if spanish { Language::Es } else { Language::En }
}

/// Runs `work` with a window budget. A model with a smaller window than the engine's budget answers "too long", and an
/// answer that a dense stretch made longer than its bound is cut: the work runs again with half the budget, so each window
/// holds less to write about, until it fits or the windows are too small to be of use.
fn shrinking<T>(budget: usize, mut work: impl FnMut(usize) -> Result<T, Code>) -> Result<T, Code> {
    let mut budget = budget;
    loop {
        match work(budget) {
            Err(TOO_LONG | TRUNCATED) if budget / 2 >= LEAST_WINDOW => budget /= 2,
            result => return result,
        }
    }
}

/// Asks the engine for a summary and reads it. An answer that is not a summary is asked for once more.
fn ask(engine: &dyn Writer, prompt: &super::engine::Prompt, known: &HashSet<u64>, live: bool, progress: Progress) -> Result<Summary, Code> {
    for _ in 0..2 {
        progress("waiting", None);
        let answer = engine.complete(prompt)?;
        progress("checking", None);
        if let Some(summary) = prompt::parse(&answer, known, live, now()) {
            return Ok(summary);
        }
    }
    Err(FAILED)
}

#[cfg(test)]
mod tests;
