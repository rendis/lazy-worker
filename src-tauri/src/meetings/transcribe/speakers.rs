//! Who speaks when in the meeting channel, for the whole meeting (`platform::Speakers`: FluidAudio's offline diarization,
//! pyannote community-1 segmentation, WeSpeaker embeddings, PLDA and VBx).
//!
//! The voices of one chunk (`voices`) cannot tell people apart over a whole meeting: their clustering joins different
//! people into one voice. Offline diarization over all of the meeting does (on four AMI meetings: 7.4 % of phrases with
//! the wrong speaker, against 17.6 %; see the build log). So a thread of its own (`Diarist`) hands the meeting channel to
//! the speakers helper as one stream, and diarizes all of it again from time to time: first after `FIRST_MS`, then each
//! `MIN_EVERY_MS` or `COST_SHARE` times the last diarization, whichever is longer, so it takes about a tenth of the time
//! of the meeting at most. Each diarization can change who said what so far, and the writer relabels the phrases. A new
//! phrase between two diarizations is named by the speaker that sounds most like it (`who`), unless it sounds like none of
//! them (the writer opens a provisional voice and calls `soon`, which pulls the next diarization forward). The last diarization runs
//! when the recording ends and is the final transcript.
//!
//! The stream has its own clock: the audio of the channel end to end. A short hole is filled with silence, a long one
//! (a pause) is skipped, and `Clock` maps the times of the meeting to the stream and back.

use crate::platform::{Code, Diarizing, Match, SpeakerModels, Speakers, Turn, SAMPLE_RATE};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Opens the files of the speaker models, checked.
pub type SpeakerFiles = Arc<dyn Fn() -> Result<SpeakerModels, Code> + Send + Sync>;

/// The first diarization, after this much of the stream.
const FIRST_MS: u64 = 30_000;
/// The least time between two diarizations.
const MIN_EVERY_MS: u64 = 60_000;
/// The next diarization waits at least this many times as long as the last one took.
const COST_SHARE: u32 = 10;
/// A voice that sounds like nobody the diarization knows pulls the next diarization forward (`sooner`), but the cost
/// stays within this many times the last diarization (twice the share of `COST_SHARE`), so the helper never takes more
/// than a fifth of the meeting.
const EARLY_COST_SHARE: u64 = 5;
/// A hole in the channel up to this long is filled with silence. A longer one (a pause) is left out of the stream.
const PAD_MS: u64 = 5_000;
/// The most audio that waits for the helper while it diarizes: more is dropped, and the stream skips it.
const PENDING_MAX_MS: u64 = 10 * 60_000;
/// How long the writer waits for `who`. The helper may be diarizing, and the transcript must not wait for it.
const WHO_WAIT: Duration = Duration::from_secs(1);
/// How often the thread looks for new audio when nobody asks it anything.
const TICK: Duration = Duration::from_millis(250);

fn samples_ms(samples: usize) -> u64 {
    samples as u64 * 1000 / SAMPLE_RATE as u64
}

fn ms_samples(ms: u64) -> usize {
    (ms * SAMPLE_RATE as u64 / 1000) as usize
}

/// Where the times of the meeting are in the stream: one anchor at its start and one after each pause.
#[derive(Default)]
pub struct Clock {
    /// (meeting ms, stream ms), in order of both.
    anchors: Vec<(u64, u64)>,
    /// The meeting time where the stream ends now.
    end: Option<u64>,
    /// How much the stream holds, in samples.
    length: u64,
}

impl Clock {
    /// Places a frame that starts at `start_ms` of the meeting, and gives what the stream takes of it: silence to fill a
    /// short hole, then the samples that do not repeat what it holds.
    pub fn place(&mut self, start_ms: u64, samples: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        let mut samples = samples;
        match self.end {
            None => self.anchors.push((start_ms, 0)),
            Some(end) if start_ms < end => {
                let overlap = ms_samples(end - start_ms).min(samples.len());
                samples = &samples[overlap..];
            }
            Some(end) if start_ms - end <= PAD_MS => out.resize(ms_samples(start_ms - end), 0.0),
            Some(_) => self.anchors.push((start_ms, samples_ms(self.length as usize))),
        }
        out.extend_from_slice(samples);
        if !out.is_empty() || self.end.is_none() {
            self.length += out.len() as u64;
            let anchor = *self.anchors.last().unwrap_or(&(start_ms, 0));
            self.end = Some(anchor.0 + samples_ms(self.length as usize) - anchor.1);
        }
        out
    }

    /// How long the stream is, in ms.
    pub fn heard_ms(&self) -> u64 {
        samples_ms(self.length as usize)
    }

    /// The place in the stream of a time of the meeting. A time in a pause is the start of what came after it.
    pub fn to_stream(&self, meeting_ms: u64) -> u64 {
        let at = self.anchors.partition_point(|(meeting, _)| *meeting <= meeting_ms);
        match at.checked_sub(1).map(|index| self.anchors[index]) {
            Some((meeting, stream)) => {
                let limit = self.anchors.get(at).map_or(u64::MAX, |next| next.1);
                (stream + (meeting_ms - meeting)).min(limit)
            }
            None => 0,
        }
    }

    /// The time of the meeting of a place in the stream.
    pub fn to_meeting(&self, stream_ms: u64) -> u64 {
        let at = self.anchors.partition_point(|(_, stream)| *stream <= stream_ms);
        at.checked_sub(1).map(|index| self.anchors[index]).map_or(stream_ms, |(meeting, stream)| meeting + (stream_ms - stream))
    }
}

/// One diarization, in the times of the meeting. `generation` counts them from 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refresh {
    pub generation: u64,
    pub turns: Vec<Turn>,
}

/// What the reader hands over: frames of the meeting channel as they came.
#[derive(Default)]
struct Pending {
    frames: Vec<(u64, Vec<f32>)>,
    samples: usize,
}

enum Command {
    /// The nearest speakers of stretches of the meeting, with the diarization they come from.
    Who(Vec<(u64, u64)>, Sender<Option<(u64, Vec<Option<Match>>)>>),
    /// The final diarization, then the thread ends.
    End(Sender<Option<Vec<Turn>>>),
}

struct Shared {
    pending: Mutex<Pending>,
    latest: Mutex<Option<Refresh>>,
    /// The writer heard a voice that sounds like nobody the last diarization found.
    soon: AtomicBool,
}

/// When the next diarization is due after a voice that nobody matches: `MIN_EVERY_MS` of stream from now, so the new
/// voice has some speech to be found by, and never sooner than `EARLY_COST_SHARE` times the last diarization after it
/// ended (`last_end_ms`, `took_ms`).
fn sooner(heard_ms: u64, last_end_ms: u64, took_ms: u64) -> u64 {
    (heard_ms + MIN_EVERY_MS).max(last_end_ms + took_ms * EARLY_COST_SHARE)
}

/// The thread that diarizes the meeting channel of one recording.
pub struct Diarist {
    shared: Arc<Shared>,
    commands: Sender<Command>,
    worker: Option<JoinHandle<()>>,
}

impl Diarist {
    /// Starts the thread. It opens the helper itself, so the writer does not wait for the models.
    pub fn start(speakers: Arc<dyn Speakers>, files: SpeakerFiles) -> Self {
        let shared = Arc::new(Shared { pending: Mutex::default(), latest: Mutex::default(), soon: AtomicBool::new(false) });
        let (commands, incoming) = channel();
        let worker = {
            let shared = shared.clone();
            thread::Builder::new().name("meeting-speakers".into()).spawn(move || work(&speakers, &files, &shared, &incoming)).ok()
        };
        Self { shared, commands, worker }
    }

    /// A feed for the reader of the recording.
    pub fn feed(&self) -> Feed {
        Feed { shared: self.shared.clone() }
    }

    /// The newest diarization, once: None when there is none since the last call.
    pub fn latest(&self) -> Option<Refresh> {
        self.shared.latest.lock().unwrap().take()
    }

    /// Asks for the next diarization sooner: the writer heard a voice that matches nobody. One call per diarization counts.
    pub fn soon(&self) {
        self.shared.soon.store(true, Ordering::Release);
    }

    /// The nearest speaker of each stretch, by the diarization of `generation`. None when the helper is busy, gone, or has
    /// no diarization yet.
    pub fn who(&self, spans: &[(u64, u64)]) -> Option<(u64, Vec<Option<Match>>)> {
        let (reply, answer) = channel();
        self.commands.send(Command::Who(spans.to_vec(), reply)).ok()?;
        answer.recv_timeout(WHO_WAIT).ok().flatten()
    }

    /// The final diarization of all of the meeting, in its times. It waits for it. None when the helper is gone.
    pub fn finish(mut self) -> Option<Vec<Turn>> {
        let (reply, answer) = channel();
        let turns = self.commands.send(Command::End(reply)).ok().and_then(|()| answer.recv().ok().flatten());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        turns
    }
}

/// Where the reader puts the audio of the meeting channel. It never blocks on the helper.
#[derive(Clone)]
pub struct Feed {
    shared: Arc<Shared>,
}

impl Feed {
    pub fn hear(&self, start_ms: u64, samples: &[f32]) {
        let mut pending = self.shared.pending.lock().unwrap();
        // A helper that is far behind loses the newest audio; the stream skips it as a pause.
        if pending.samples + samples.len() > ms_samples(PENDING_MAX_MS) {
            return;
        }
        pending.samples += samples.len();
        pending.frames.push((start_ms, samples.to_vec()));
    }
}

/// The thread: opens the helper, hands it the audio, diarizes when it is due, and answers the writer.
fn work(speakers: &Arc<dyn Speakers>, files: &SpeakerFiles, shared: &Shared, commands: &Receiver<Command>) {
    let opened = files().and_then(|models| speakers.open(models));
    let mut session = match opened {
        Ok(session) => session,
        Err(code) => {
            // No models or no helper: the writer keeps the voices of the transcriber. Everything it asks is answered None.
            super::diagnostics::note(format_args!("speakers unavailable code={code}"));
            crate::journal::event("meeting", &[("part", "speakers".into()), ("code", code.into())]);
            answer_none(commands);
            return;
        }
    };
    let mut clock = Clock::default();
    let mut generation = 0;
    let mut due = FIRST_MS;
    // Where the last diarization ended in the stream, and how long it took.
    let (mut last_end, mut last_took) = (0, 0);
    loop {
        let command = match commands.recv_timeout(TICK) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if feed(session.as_mut(), &mut clock, shared).is_err() {
            break;
        }
        match command {
            Some(Command::Who(spans, reply)) => {
                let answer = (generation > 0).then(|| {
                    let spans: Vec<(u64, u64)> = spans.iter().map(|&(start, end)| (clock.to_stream(start), clock.to_stream(end))).collect();
                    session.who(&spans).ok().map(|speakers| (generation, speakers))
                });
                let _ = reply.send(answer.flatten());
            }
            Some(Command::End(reply)) => {
                let _ = reply.send(session.diarize().ok().map(|turns| in_meeting(&clock, turns)));
                return;
            }
            None => {}
        }
        // Only once a diarization exists to be wrong: the first one is already the earliest.
        if shared.soon.swap(false, Ordering::AcqRel) && generation > 0 {
            due = due.min(sooner(clock.heard_ms(), last_end, last_took));
        }
        if clock.heard_ms() >= due {
            let started = Instant::now();
            let Ok(turns) = session.diarize() else { break };
            generation += 1;
            *shared.latest.lock().unwrap() = Some(Refresh { generation, turns: in_meeting(&clock, turns) });
            let took = started.elapsed().as_millis() as u64;
            super::diagnostics::note(format_args!("speakers refresh={generation} stream_ms={} model_ms={took}", clock.heard_ms()));
            (last_end, last_took) = (clock.heard_ms(), took);
            due = clock.heard_ms() + MIN_EVERY_MS.max(took * COST_SHARE as u64);
        }
    }
    // The helper failed. The writer keeps what it has.
    super::diagnostics::note(format_args!("speakers failed refresh={generation}"));
    crate::journal::event("meeting", &[("part", "speakers".into()), ("code", "stopped".into()), ("refresh", generation.into())]);
    drop(session);
    answer_none(commands);
}

fn answer_none(commands: &Receiver<Command>) {
    while let Ok(command) = commands.recv() {
        match command {
            Command::Who(_, reply) => {
                let _ = reply.send(None);
            }
            Command::End(reply) => {
                let _ = reply.send(None);
                return;
            }
        }
    }
}

/// Hands the waiting audio to the helper, through the clock.
fn feed(session: &mut dyn Diarizing, clock: &mut Clock, shared: &Shared) -> Result<(), Code> {
    let frames = std::mem::take(&mut *shared.pending.lock().unwrap()).frames;
    let mut stream = Vec::new();
    for (start_ms, samples) in frames {
        stream.extend(clock.place(start_ms, &samples));
    }
    if stream.is_empty() {
        Ok(())
    } else {
        session.listen(&stream)
    }
}

fn in_meeting(clock: &Clock, turns: Vec<Turn>) -> Vec<Turn> {
    turns.into_iter().map(|turn| Turn { start_ms: clock.to_meeting(turn.start_ms), end_ms: clock.to_meeting(turn.end_ms), ..turn }).collect()
}

/// The speaker of the turns that overlaps `start_ms..end_ms` most, if any does.
pub fn speaker_of(turns: &[Turn], start_ms: u64, end_ms: u64) -> Option<u32> {
    let mut overlaps: Vec<(u32, u64)> = Vec::new();
    for turn in turns {
        let overlap = turn.end_ms.min(end_ms).saturating_sub(turn.start_ms.max(start_ms));
        if overlap == 0 {
            continue;
        }
        match overlaps.iter_mut().find(|(speaker, _)| *speaker == turn.speaker) {
            Some(entry) => entry.1 += overlap,
            None => overlaps.push((turn.speaker, overlap)),
        }
    }
    overlaps.into_iter().max_by_key(|(_, overlap)| *overlap).map(|(speaker, _)| speaker)
}

/// The speaker of the turn closest to `start_ms..end_ms`, for a phrase that no turn covers (the diarization left a short
/// stretch out): the gap to a turn, then its start, decide.
pub fn nearest_speaker(turns: &[Turn], start_ms: u64, end_ms: u64) -> Option<u32> {
    turns
        .iter()
        .min_by_key(|turn| (turn.start_ms.saturating_sub(end_ms).max(start_ms.saturating_sub(turn.end_ms)), turn.start_ms))
        .map(|turn| turn.speaker)
}

/// Gives each speaker of a diarization one of the voices the meeting already has, one to one, by how much of what each
/// voice said the speaker said (`weights`: speaker, voice, ms). The heaviest pair goes first. A speaker left with no voice
/// is new, and gets None.
pub fn assign(speakers: &[u32], weights: &[(u32, String, u64)]) -> Vec<(u32, Option<String>)> {
    let mut pairs: Vec<&(u32, String, u64)> = weights.iter().filter(|(_, _, ms)| *ms > 0).collect();
    pairs.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(&b.1)).then(a.0.cmp(&b.0)));
    let mut given: Vec<(u32, Option<String>)> = speakers.iter().map(|speaker| (*speaker, None)).collect();
    let mut taken: Vec<&str> = Vec::new();
    for (speaker, voice, _) in pairs {
        let Some(entry) = given.iter_mut().find(|(s, _)| s == speaker) else { continue };
        if entry.1.is_none() && !taken.contains(&voice.as_str()) {
            entry.1 = Some(voice.clone());
            taken.push(voice);
        }
    }
    given
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(ms: u64) -> Vec<f32> {
        vec![0.5; ms_samples(ms)]
    }

    #[test]
    fn a_voice_nobody_matches_pulls_the_next_diarization_forward_within_its_cost() {
        // A pass at minute 20 that took 2 s: the next one was due at 20:00 + 60 s, a new voice at 20:30 asks for 21:30.
        assert_eq!(sooner(1_230_000, 1_200_000, 2_000), 1_290_000);
        // Without the cost rule it would be 21:30 too; with a slow helper (30 s a pass) the cost rule holds it back.
        assert_eq!(sooner(1_230_000, 1_200_000, 30_000), 1_350_000);
        // Four minutes of waiting would have been due at 20:00 + 10 x 24 s: the early pass still comes sooner.
        assert!(sooner(1_230_000, 1_200_000, 24_000) < 1_200_000 + 24_000 * COST_SHARE as u64);
    }

    #[test]
    fn the_clock_fills_a_short_hole_and_skips_a_pause() {
        let mut clock = Clock::default();
        assert_eq!(clock.place(1_000, &tone(2_000)).len(), ms_samples(2_000));
        // A hole of 1 s is silence in the stream.
        let filled = clock.place(4_000, &tone(1_000));
        assert_eq!(filled.len(), ms_samples(2_000));
        assert!(filled[..ms_samples(1_000)].iter().all(|x| *x == 0.0));
        assert_eq!(clock.heard_ms(), 4_000);
        // A pause of a minute is left out.
        assert_eq!(clock.place(65_000, &tone(1_000)).len(), ms_samples(1_000));
        assert_eq!(clock.heard_ms(), 5_000);
        assert_eq!(clock.to_stream(1_000), 0);
        assert_eq!(clock.to_stream(4_500), 3_500);
        assert_eq!(clock.to_stream(65_500), 4_500);
        // A time in the pause is where the stream goes on.
        assert_eq!(clock.to_stream(30_000), 4_000);
        assert_eq!(clock.to_meeting(3_500), 4_500);
        assert_eq!(clock.to_meeting(4_500), 65_500);
    }

    #[test]
    fn the_clock_takes_a_repeated_stretch_once() {
        let mut clock = Clock::default();
        clock.place(0, &tone(1_000));
        assert_eq!(clock.place(500, &tone(1_000)).len(), ms_samples(500));
        assert!(clock.place(200, &tone(300)).is_empty());
        assert_eq!(clock.heard_ms(), 1_500);
    }

    #[test]
    fn a_phrase_belongs_to_the_speaker_who_covers_it_most() {
        let turns = [Turn { start_ms: 0, end_ms: 1_000, speaker: 0 }, Turn { start_ms: 1_000, end_ms: 4_000, speaker: 1 }, Turn { start_ms: 4_000, end_ms: 4_500, speaker: 0 }];
        assert_eq!(speaker_of(&turns, 500, 3_000), Some(1));
        assert_eq!(speaker_of(&turns, 0, 900), Some(0));
        assert_eq!(speaker_of(&turns, 5_000, 6_000), None);
    }

    #[test]
    fn speakers_take_the_voices_they_share_most_one_to_one() {
        let weights = vec![(0, "v1".to_owned(), 9_000), (1, "v1".to_owned(), 8_000), (1, "v2".to_owned(), 1_000), (2, "v2".to_owned(), 500)];
        // Speaker 0 takes v1, so speaker 1 takes v2 even though it said more as v1; speaker 2 is new.
        assert_eq!(assign(&[0, 1, 2], &weights), vec![(0, Some("v1".to_owned())), (1, Some("v2".to_owned())), (2, None)]);
    }
}
