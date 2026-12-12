//! The summaries of a meeting (stage S5), written by the engine of the settings from transcript text only.
//!
//! ```text
//! transcription events --observe--> a worker thread per meeting
//!   live formatting   new lines + a bounded tail of the document -> engine -> capitals, punctuation, lists
//!   running summary   on the schedule of the settings, or when the person asks ("Actualizar resumen")
//!   final summary     when the transcription ends: the whole transcript, in windows when it is long
//! ```
//!
//! - Live formatting runs with the engine of the Formato profile, whichever it is (Gemma E4B on this device takes 6 to 7 s
//!   a pass, p6; a service takes a few seconds). It sends text only, never a picture (p6: a picture made the model invent).
//!   The formatted text is a mask over the real text: the real segments stay in the vault and are what the summary cites,
//!   and the formatted text goes apart (`Vault::append_formatted`, `Event::Formatted`). A formatted line is kept only when
//!   it keeps the words of the real one (`prompt::plausible`).
//! - The summaries use the Resumen profile. "Regenerar resumen" writes the final summary again with a profile of the
//!   person's choice; it never touches the summary that the person edited.
//! - A summary item cites segment ids. Each cited id is checked against the transcript, and an item left with none is
//!   marked (`prompt::parse`). The summary is a text that the views show as text.
//! - Each summary, running or final, proposes a title for the meeting, unless the person changed it first (`Vault::suggest_title`: a proposal that the person accepts).
//! - The vault stays open while a meeting is worked on (`Vault::recording`). Nothing of a meeting reaches a log or a
//!   notification: events carry text only to the window, and a failure is a code.

pub mod prompt;

use super::{
    engine::{Engines, Writer, NO_LOCAL_MODEL, TOO_LONG},
    settings::{Engine as Choice, Profile, Role, Settings},
    transcribe,
    vault::{Formatted, Segment, Vault},
};
use crate::platform::Code;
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
/// The device's own engine formats at most this often, and waits this long after a failure.
const FORMAT_EVERY: Duration = if cfg!(test) { Duration::from_millis(10) } else { Duration::from_secs(20) };
/// A service answers in a few seconds, so its lines are formatted a few seconds behind the transcript.
const FORMAT_EVERY_REMOTE: Duration = if cfg!(test) { Duration::from_millis(10) } else { Duration::from_secs(4) };
const RETRY_AFTER_FAILURE: Duration = if cfg!(test) { Duration::from_millis(10) } else { Duration::from_secs(60) };
/// The first running summary comes once the meeting has this many words, whatever the schedule, so a title is proposed
/// a minute or so into the meeting (about 30 s of speech) and not only at the first update of the schedule.
const EARLY_WORDS: usize = 60;
/// The lines of the document that go with new lines as context (p6: the last 12 lines).
const TAIL: usize = 12;
/// Room that a prompt keeps for its rules and the earlier summary, out of an engine's budget.
const OVERHEAD: usize = 12_000;
/// A call that is too long for the window of its model is asked again with windows half as large, down to this size.
const LEAST_WINDOW: usize = 4_000;

type Reading = Arc<dyn Fn() -> Settings + Send + Sync>;
type Events = Arc<dyn Fn(Event) + Send + Sync>;
type Warn = Arc<dyn Fn(Code) + Send + Sync>;

/// What the live view hears of the summaries of a meeting. Text for the window, and codes.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    /// `pass` is `format`, `running` or `final`; `state` is `working`, `done` or `failed`, with the code of why.
    State { meeting: String, pass: &'static str, state: &'static str, code: Option<Code> },
    /// Lines that were formatted, `{"kind": "formatted", "meeting", "lines": [{"id", "text"}]}` on `meeting-transcript`. The
    /// view shows the text in place of the line with the same id, and keeps the real text of that line for sources.
    Formatted { meeting: String, lines: Vec<Formatted> },
    Summary { meeting: String, summary: Summary },
    /// Where a pass of the summary is now, for the progress bar: `sending` (the lines are made ready and sent),
    /// `waiting` (the engine writes), `checking` (the sources of the answer are checked), `part` (part `part` of `of`
    /// of a long meeting) and `merging`. Each one is said when the work reaches it, never on a timer.
    Stage { meeting: String, pass: &'static str, stage: &'static str, part: Option<u32>, of: Option<u32> },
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
    incomplete: bool,
    /// Codes the person already heard for this meeting.
    warned: HashSet<Code>,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            segments: BTreeMap::new(),
            formatted: HashSet::new(),
            masks: BTreeMap::new(),
            summarized: HashSet::new(),
            running: None,
            last_summary: Instant::now(),
            early: false,
            request: false,
            ended: false,
            incomplete: false,
            warned: HashSet::new(),
        }
    }
}

pub struct Summaries {
    engines: Arc<Engines>,
    vault: Arc<Vault>,
    settings: Mutex<Reading>,
    events: Mutex<Events>,
    warn: Mutex<Warn>,
    tracks: Mutex<HashMap<String, Arc<Track>>>,
    /// Meetings that a summary of an ended meeting works on now.
    busy: Mutex<HashSet<String>>,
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
            engines,
            vault,
            settings: Mutex::new(Arc::new(Settings::default)),
            events: Mutex::new(Arc::new(|_| {})),
            warn: Mutex::new(Arc::new(|_| {})),
            tracks: Mutex::default(),
            busy: Mutex::default(),
        })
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

    fn settings(&self) -> Settings {
        (self.settings.lock().unwrap().clone())()
    }

    fn emit(&self, event: Event) {
        (self.events.lock().unwrap().clone())(event);
    }

    fn state(&self, meeting: &str, pass: &'static str, state: &'static str, code: Option<Code>) {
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
                let track = Arc::new(Track::default());
                if self.tracks.lock().unwrap().insert(meeting.clone(), track.clone()).is_none() {
                    let (this, meeting) = (self.clone(), meeting.clone());
                    let guard = self.vault.recording();
                    thread::Builder::new().name("meeting-summary".into()).spawn(move || {
                        let _guard = guard;
                        this.work(&meeting, &track);
                    }).ok();
                }
            }
            transcribe::Event::Segments { meeting, segments } => {
                if let Some(track) = self.tracks.lock().unwrap().get(meeting).cloned() {
                    track.state.lock().unwrap().segments.extend(segments.iter().map(|segment| (segment.id, segment.clone())));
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
        if let Some(track) = self.tracks.lock().unwrap().get(meeting).cloned() {
            track.state.lock().unwrap().request = true;
            track.wake.notify_all();
            return Ok(());
        }
        self.finalize_again(meeting, None)
    }

    /// "Regenerar resumen": the final summary of a finished meeting, written again over the whole transcript with a profile
    /// that the person chose. It replaces the model's summary and its title proposal, and leaves the summary that the person
    /// edited and the items that the person changed as they are.
    pub fn regenerate(self: &Arc<Self>, meeting: &str, profile: Profile) -> Result<(), Code> {
        if self.tracks.lock().unwrap().contains_key(meeting) {
            return Err(STILL_RECORDING);
        }
        self.finalize_again(meeting, Some(profile))
    }

    fn finalize_again(self: &Arc<Self>, meeting: &str, profile: Option<Profile>) -> Result<(), Code> {
        let read = self.vault.read(meeting)?;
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
                let result = this.finalize(&meeting, read.segments, profile.as_ref());
                if let Err(code) = result {
                    this.failed(&meeting, "final", code, None);
                }
                this.busy.lock().unwrap().remove(&meeting);
            })
            .ok();
        Ok(())
    }

    fn failed(&self, meeting: &str, pass: &'static str, code: Code, track: Option<&Track>) {
        self.state(meeting, pass, "failed", Some(code));
        // A pass that repeats does not repeat its banner. The final summary always speaks: the meeting is over.
        let first = track.is_none_or(|track| pass == "final" || track.state.lock().unwrap().warned.insert(code));
        if first {
            (self.warn.lock().unwrap().clone())(code);
        }
    }

    /// The thread of one meeting, until its transcription ends and the final summary is written.
    fn work(self: &Arc<Self>, meeting: &str, track: &Arc<Track>) {
        let mut format_after = Instant::now() + FORMAT_EVERY;
        loop {
            let ended = {
                let state = track.state.lock().unwrap();
                let state = if state.ended || state.request { state } else { track.wake.wait_timeout(state, TICK).unwrap().0 };
                state.ended
            };
            if ended {
                break;
            }
            let settings = self.settings();
            if Instant::now() >= format_after && self.pending(track) {
                let every = if settings.format.engine == Choice::Local { FORMAT_EVERY } else { FORMAT_EVERY_REMOTE };
                format_after = Instant::now()
                    + match self.format(meeting, track) {
                        Ok(()) => every,
                        // Formatting is a nicety: a device that has not downloaded the local model formats nothing and says nothing.
                        // The summaries say it when they need that model.
                        Err(NO_LOCAL_MODEL) => RETRY_AFTER_FAILURE,
                        Err(code) => {
                            self.failed(meeting, "format", code, Some(track));
                            RETRY_AFTER_FAILURE
                        }
                    };
            }
            let (request, due, early) = {
                let mut state = track.state.lock().unwrap();
                let fresh = state.segments.keys().any(|id| !state.summarized.contains(id));
                let due = fresh && period(settings.live_summary_seconds).is_some_and(|every| state.last_summary.elapsed() >= every);
                // A schedule that is off sends nothing before the person asks, the early pass included.
                let early = fresh && !state.early && settings.live_summary_seconds > 0
                    && state.segments.values().map(|segment| segment.text.split_whitespace().count()).sum::<usize>() >= EARLY_WORDS;
                (std::mem::take(&mut state.request), due, early)
            };
            if request || due || early {
                track.state.lock().unwrap().early = true;
                self.state(meeting, "running", "working", None);
                self.stage(meeting, "running")("sending", None);
                match self.running(meeting, track, &settings) {
                    Ok(()) => self.state(meeting, "running", "done", None),
                    Err(code) => self.failed(meeting, "running", code, Some(track)),
                }
                track.state.lock().unwrap().last_summary = Instant::now();
            }
        }
        // Only the person may request a final summary of partial evidence. Keep any earlier notes intact.
        if track.state.lock().unwrap().incomplete {
            self.tracks.lock().unwrap().remove(meeting);
            self.state(meeting, "final", "failed", Some("meetingIncomplete"));
            return;
        }
        // The transcription ended: format what is left, then write the final summary from the vault.
        let _ = self.format(meeting, track);
        let segments = self.vault.read(meeting).map(|read| read.segments).unwrap_or_default();
        if !segments.is_empty() {
            if let Err(code) = self.finalize(meeting, segments, None) {
                self.failed(meeting, "final", code, Some(track));
            }
        }
        self.tracks.lock().unwrap().remove(meeting);
    }

    /// Whether lines wait to be formatted.
    fn pending(&self, track: &Track) -> bool {
        let state = track.state.lock().unwrap();
        state.segments.keys().any(|id| !state.formatted.contains(id))
    }

    /// What the person named the voices of the meeting, for the lines that the engine reads. Without names, voices are "Person n".
    fn names(&self, meeting: &str) -> prompt::Names {
        self.vault.voices(meeting).map(|voices| voices.names).unwrap_or_default()
    }

    /// One pass of live formatting over the lines that wait, with the tail of the document as context.
    fn format(&self, meeting: &str, track: &Track) -> Result<(), Code> {
        let (tail, pending) = {
            let state = track.state.lock().unwrap();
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
            (tail, pending)
        };
        self.state(meeting, "format", "working", None);
        let names = self.names(meeting);
        // The words of the person's meetings are context for the engine. A vault that cannot answer gives none.
        let words = self.vault.glossary().unwrap_or_default();
        let tail_lines: Vec<String> = tail.iter().map(|segment| prompt::line(segment, &names)).collect();
        let (asked, answer) = self.engines.run(Role::Format, |engine: &dyn Writer| {
            // Half of the budget is for the new lines; the answer is about as long.
            let mut taken = Vec::new();
            let mut size = 0;
            for segment in &pending {
                size += segment.text.len() + 24;
                if size > engine.budget() / 2 && !taken.is_empty() {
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
            for id in &asked {
                state.formatted.insert(*id);
                let Some(segment) = state.segments.get(id) else { continue };
                let Some(text) = found.get(id).filter(|text| prompt::plausible(&segment.text, text)) else { continue };
                state.masks.insert(*id, text.clone());
                changed.push(Formatted { id: *id, text: text.clone() });
            }
        }
        changed.sort_by_key(|line| line.id);
        // The real text stays as it was heard: only the mask is stored, apart.
        let _ = self.vault.append_formatted(meeting, &changed);
        if !changed.is_empty() {
            self.emit(Event::Formatted { meeting: meeting.to_owned(), lines: changed });
        }
        self.state(meeting, "format", "done", None);
        Ok(())
    }

    /// The running summary: the earlier one and the lines that came since.
    fn running(&self, meeting: &str, track: &Track, settings: &Settings) -> Result<(), Code> {
        let (marks, marked_lines) = self.vault.read(meeting).map(|read| (read.marks, read.marked)).unwrap_or_default();
        let names = self.names(meeting);
        let (before, new, known, marked) = {
            let state = track.state.lock().unwrap();
            let mut new: Vec<&Segment> = state.segments.values().filter(|segment| !state.summarized.contains(&segment.id)).collect();
            new.sort_by_key(|segment| (segment.start_ms, segment.id));
            let marked = prompt::marked(&state.segments.values().collect::<Vec<_>>(), &marks, &marked_lines);
            (state.running.clone(), new.iter().map(|segment| (segment.id, prompt::line(segment, &names))).collect::<Vec<_>>(), state.segments.keys().copied().collect::<HashSet<u64>>(), marked)
        };
        if new.is_empty() && before.is_some() {
            return Ok(());
        }
        let lines: Vec<String> = new.iter().map(|(_, line)| line.clone()).collect();
        let progress = self.stage(meeting, "running");
        let style = prompt::Style { language: settings.summary_language, instructions: settings.summary_instructions.clone() };
        let mut summary = self.engines.run(Role::Summary, |engine| {
            shrinking(engine.budget().saturating_sub(OVERHEAD).max(1000), |budget| {
                let mut summary = before.clone();
                let windows = if lines.is_empty() { vec![Vec::new()] } else { prompt::windows(&lines, budget) };
                let count = u32::try_from(windows.len()).unwrap_or(u32::MAX);
                for (index, window) in windows.iter().enumerate() {
                    if count > 1 {
                        progress("part", Some((u32::try_from(index + 1).unwrap_or(u32::MAX), count)));
                    }
                    summary = Some(ask(engine, &prompt::running(&style, summary.as_ref(), window, &marked), &known, true, &progress)?);
                }
                summary.ok_or(FAILED)
            })
        })?;
        {
            let state = track.state.lock().unwrap();
            summary.ground_tasks(|id| state.segments.get(&id));
        }
        self.vault.put_summary(meeting, &summary.to_value())?;
        if let Some(title) = summary.title.as_deref() {
            let _ = self.vault.suggest_title(meeting, title);
        }
        {
            let mut state = track.state.lock().unwrap();
            state.summarized.extend(new.iter().map(|(id, _)| *id));
            state.running = Some(summary.clone());
        }
        self.emit(Event::Summary { meeting: meeting.to_owned(), summary });
        Ok(())
    }

    /// The final summary of the whole transcript, and the title that comes from it.
    fn finalize(&self, meeting: &str, mut segments: Vec<Segment>, profile: Option<&Profile>) -> Result<(), Code> {
        segments.sort_by_key(|segment| (segment.start_ms, segment.id));
        let names = self.names(meeting);
        let (marks, marked_lines) = self.vault.read(meeting).map(|read| (read.marks, read.marked)).unwrap_or_default();
        let marked = prompt::marked(&segments.iter().collect::<Vec<_>>(), &marks, &marked_lines);
        let settings = self.settings();
        let style = prompt::Style { language: settings.summary_language, instructions: settings.summary_instructions.clone() };
        self.state(meeting, "final", "working", None);
        let progress = self.stage(meeting, "final");
        progress("sending", None);
        let summary = self.engines.run_with(Role::Summary, profile, |engine| {
            final_summary(engine, &style, &segments, &names, &marked, &progress)
        })?;
        self.vault.put_summary(meeting, &summary.to_value())?;
        if let Some(title) = summary.title.as_deref() {
            let _ = self.vault.suggest_title(meeting, title);
        }
        self.emit(Event::Summary { meeting: meeting.to_owned(), summary });
        self.state(meeting, "final", "done", None);
        Ok(())
    }
}

/// Summarize stable lines in chronological order. Each part can cite only its own
/// lines, even if another part of the same meeting happens to have the cited id.
pub(super) fn final_summary(
    engine: &dyn Writer, style: &prompt::Style, segments: &[Segment], names: &prompt::Names, marked: &[u64], progress: Progress,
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
        ask(engine, &prompt::merge(style, &parts), &known, false, progress)
    })?;
    let by_id: HashMap<_, _> = segments.iter().map(|line| (line.id, line)).collect();
    summary.ground_tasks(|id| by_id.get(&id).copied());
    Ok(summary)
}

/// Runs `work` with a window budget. A model with a smaller window than the engine's budget answers "too long": the work
/// runs again with half the budget, until it fits or the windows are too small to be of use.
fn shrinking<T>(budget: usize, mut work: impl FnMut(usize) -> Result<T, Code>) -> Result<T, Code> {
    let mut budget = budget;
    loop {
        match work(budget) {
            Err(TOO_LONG) if budget / 2 >= LEAST_WINDOW => budget /= 2,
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
