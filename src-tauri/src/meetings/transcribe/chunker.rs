//! Cut each channel at pauses and merge speech into 10–28 s chunks. The helper
//! accepts up to 30 s. The speech model and language detection both need some context.
//! A short answer can join the next utterance without delaying the preview.
//! The words still show at once: the provisional reading (`open_phrase`) covers the open chunk while it grows.
//!
//! The voice activity is an energy gate on 10 ms hops: a hop is voiced when it is `ABOVE_FLOOR_DB` over the noise floor
//! of the channel (which the gate follows by itself) and over `MIN_DB`. The helper's Silero detector checks the result.
//!
//! - Before `SOFT_MS` only a turn end (`PAUSE_MS` of quiet) ends the chunk; shorter pauses stay inside it. After `SOFT_MS`
//!   the next pause of `SOFT_PAUSE_MS` does. `PAUSE_MS` is faster-whisper's default `min_silence_duration_ms` (2000), the
//!   silence that its VAD takes for the end of speech; `SOFT_PAUSE_MS` is the 300 ms that the helper's Silero takes too.
//! - A turn that never pauses is cut at `HARD_MS` at the quietest `DIP_MS` between `SOFT_MS` and `HARD_MS` (WhisperX's
//!   min-cut), and the rest starts the next chunk.
//! - The end-of-meeting pass takes the whole channel in windows of up to `MERGE_MS`, with no gate (`Merger`).
//! - A chunk keeps `PRE_ROLL_MS` before its first voiced hop and `TAIL_MS` after its last, so no word is clipped.
//! - Less than `MIN_SPEECH_MS` of voiced audio is a click, not speech, and is dropped.
//!
//! The clock is the meeting clock. A frame that starts later than the end of the previous one (a pause of the recording)
//! ends the chunk first.

use crate::platform::SAMPLE_RATE;

const SAMPLES_PER_MS: usize = SAMPLE_RATE as usize / 1000;
const HOP: usize = 10 * SAMPLES_PER_MS;
const ABOVE_FLOOR_DB: f32 = 9.0;
const MIN_DB: f32 = -48.0;
const FLOOR_MIN_DB: f32 = -80.0;
const FLOOR_MAX_DB: f32 = -42.0;
/// How fast the floor follows a louder room: about 10 s, in hops.
const FLOOR_RISE: f32 = 0.001;
const ONSET_HOPS: usize = 3;
const PRE_ROLL_MS: usize = 300;
const TAIL_MS: usize = 200;
const PAUSE_MS: usize = 2_000;
const SOFT_MS: usize = 10_000;
const SOFT_PAUSE_MS: usize = 300;
const HARD_MS: usize = 28_000;
const DIP_MS: usize = 300;
const MIN_SPEECH_MS: usize = 250;
/// A window of the end-of-meeting pass whose samples are all under this (-60 dBFS) is silence.
const SILENT: f32 = 0.001;
/// The longest window of the end-of-meeting pass: the 30 s wire limit. The helper takes
/// up to `meetings_wire::MAX_SAMPLES`, which is the same.
pub const MERGE_MS: usize = meetings_wire::MAX_CHUNK_SECONDS * 1000;

/// The most audio one chunk holds: a chunk is cut at `HARD_MS` at the latest. The helper refuses more than 30 s.
#[cfg(test)]
pub const MAX_CHUNK_MS: usize = HARD_MS;

/// Where the chunker cuts. A meeting always uses `Rules::default()`; the dev-only speech benchmark tries others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    pub pause_ms: usize,
    pub soft_ms: usize,
    pub soft_pause_ms: usize,
    pub hard_ms: usize,
}

impl Default for Rules {
    fn default() -> Self {
        Self { pause_ms: PAUSE_MS, soft_ms: SOFT_MS, soft_pause_ms: SOFT_PAUSE_MS, hard_ms: HARD_MS }
    }
}

impl Rules {
    /// The chunks of the app before the merge (one utterance each: a pause of 600 ms ended a chunk), for the benchmark.
    #[cfg(test)]
    pub const UTTERANCE_CHUNKS: Self = Self { pause_ms: 600, soft_ms: 12_000, soft_pause_ms: SOFT_PAUSE_MS, hard_ms: 25_000 };
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    /// Where the chunk starts on the meeting clock.
    pub start_ms: u64,
    pub samples: Vec<f32>,
}

pub struct Chunker {
    rules: Rules,
    /// The audio since the last cut. It starts at `start` (in samples of the meeting clock).
    buffer: Vec<f32>,
    start: u64,
    /// The end of the last frame, so a jump in the clock shows.
    expected: Option<u64>,
    floor_db: f32,
    speaking: bool,
    onset: usize,
    /// Where the first voiced hop of the chunk starts, the end of the last one, and how many the chunk holds (all in `buffer`).
    first: usize,
    voiced_end: usize,
    voiced_hops: usize,
    /// Where the hops that are not yet judged start.
    judged: usize,
}

impl Default for Chunker {
    fn default() -> Self {
        Self::with(Rules::default())
    }
}

impl Chunker {
    pub fn with(rules: Rules) -> Self {
        Self { rules, buffer: Vec::new(), start: 0, expected: None, floor_db: FLOOR_MIN_DB, speaking: false, onset: 0, first: 0, voiced_end: 0, voiced_hops: 0, judged: 0 }
    }
}

fn level_db(hop: &[f32]) -> f32 {
    let energy = hop.iter().map(|sample| sample * sample).sum::<f32>() / hop.len() as f32;
    10.0 * energy.max(1e-12).log10()
}

/// A decoder boundary inside continuous sound is not evidence of a pause.
pub(super) fn continuous(samples: &[f32]) -> bool {
    samples.len() >= HOP && samples.as_chunks::<HOP>().0.iter().all(|hop| level_db(hop) > MIN_DB)
}

/// A single diarizer turn can contain a pause and a different person after
/// it. Keep short replies here even when they could not open a chunk alone.
pub(super) fn pauses(samples: &[f32]) -> Vec<u64> {
    let mut last = None;
    let mut cuts = Vec::new();
    for (i, frame) in samples.as_chunks::<HOP>().0.iter().enumerate() {
        if level_db(frame) <= MIN_DB {
            continue;
        }
        let at = i * HOP / SAMPLES_PER_MS;
        if let Some(end) = last {
            if at - end >= SOFT_PAUSE_MS {
                cuts.push(((end + at) / 2) as u64);
            }
        }
        last = Some(at + HOP / SAMPLES_PER_MS);
    }
    cuts
}

impl Chunker {
    /// Takes the next frame of the channel (`start_ms` on the meeting clock). Returns the chunks that it ended.
    pub fn push(&mut self, start_ms: u64, samples: &[f32]) -> Vec<Chunk> {
        let mut chunks = Vec::new();
        let at = start_ms * SAMPLES_PER_MS as u64;
        // A first frame, or a frame after a hole: what came before is a chunk of its own.
        if self.expected.is_none_or(|expected| at > expected + 20 * SAMPLES_PER_MS as u64) {
            chunks.extend(self.flush());
            self.reset(at);
        }
        self.expected = Some(at + samples.len() as u64);
        self.buffer.extend_from_slice(samples);
        while self.buffer.len() - self.judged >= HOP {
            let end = self.judged + HOP;
            let level = level_db(&self.buffer[self.judged..end]);
            self.judged = end;
            let voiced = level > (self.floor_db + ABOVE_FLOOR_DB).max(MIN_DB);
            // The floor falls at once and rises slowly, so speech does not lift it.
            self.floor_db = if level < self.floor_db { level } else { self.floor_db + (level - self.floor_db) * FLOOR_RISE }.clamp(FLOOR_MIN_DB, FLOOR_MAX_DB);
            self.hop(voiced, &mut chunks);
        }
        chunks
    }

    /// Ends the chunk that runs, if it holds speech. Called when the recording pauses or ends.
    pub fn flush(&mut self) -> Option<Chunk> {
        let chunk = self.speaking.then(|| self.cut(self.buffer.len().min(self.voiced_end + TAIL_MS * SAMPLES_PER_MS))).flatten();
        let at = self.start + self.buffer.len() as u64;
        self.reset(at);
        chunk
    }

    /// The phrase that is being said now: where it starts on the meeting clock, its audio so far, and how much of it is
    /// voiced (in ms). None between phrases. Nothing is cut: the chunk still ends at its pause. A provisional reading
    /// takes this (`Transcription` reads it every `STEP`), so the words show while the speaker still speaks.
    pub fn open_phrase(&self) -> Option<(u64, &[f32], usize)> {
        if !self.speaking {
            return None;
        }
        let first = self.first.saturating_sub(PRE_ROLL_MS * SAMPLES_PER_MS);
        Some(((self.start + first as u64) / SAMPLES_PER_MS as u64, &self.buffer[first..], self.voiced_hops * 10))
    }

    fn reset(&mut self, at: u64) {
        self.buffer.clear();
        self.start = at;
        self.speaking = false;
        self.onset = 0;
        self.first = 0;
        self.voiced_end = 0;
        self.voiced_hops = 0;
        self.judged = 0;
    }

    fn hop(&mut self, voiced: bool, chunks: &mut Vec<Chunk>) {
        let length = self.judged;
        if !self.speaking {
            self.onset = if voiced { self.onset + 1 } else { 0 };
            if self.onset >= ONSET_HOPS {
                self.speaking = true;
                self.first = length - ONSET_HOPS * HOP;
                self.voiced_end = length;
                self.voiced_hops = self.onset;
            } else {
                // Idle: keep only what a chunk may need before its first word.
                let keep = (PRE_ROLL_MS * SAMPLES_PER_MS + ONSET_HOPS * HOP).max(HOP);
                if length > keep + HOP {
                    self.drop_front(length - keep);
                }
            }
            return;
        }
        if voiced {
            self.voiced_end = length;
            self.voiced_hops += 1;
        }
        let quiet = length - self.voiced_end;
        let pause = if length >= self.rules.soft_ms * SAMPLES_PER_MS { self.rules.soft_pause_ms } else { self.rules.pause_ms } * SAMPLES_PER_MS;
        if quiet >= pause {
            let end = (self.voiced_end + TAIL_MS * SAMPLES_PER_MS).min(length);
            chunks.extend(self.cut(end));
            self.speaking = false;
            self.onset = 0;
        } else if length >= self.rules.hard_ms * SAMPLES_PER_MS {
            let first = self.first.saturating_sub(PRE_ROLL_MS * SAMPLES_PER_MS);
            // The chunk is long enough from there on.
            let end = quietest(&self.buffer, first + self.rules.soft_ms.min(self.rules.hard_ms / 2) * SAMPLES_PER_MS, length);
            chunks.extend(self.cut(end));
            // The turn goes on: what is left starts the next chunk, and it is speech already.
            self.speaking = true;
            self.voiced_hops = self.buffer.len() / HOP;
        }
    }

    /// Takes the first `end` samples as a chunk, from where its speech began, and keeps the rest.
    fn cut(&mut self, end: usize) -> Option<Chunk> {
        let voiced_ms = self.voiced_hops * 10;
        let first = self.first.saturating_sub(PRE_ROLL_MS * SAMPLES_PER_MS);
        let chunk = (voiced_ms >= MIN_SPEECH_MS && end > first).then(|| Chunk {
            start_ms: (self.start + first as u64) / SAMPLES_PER_MS as u64,
            samples: self.buffer[first..end].to_vec(),
        });
        self.drop_front(end);
        self.voiced_hops = 0;
        chunk
    }

    fn drop_front(&mut self, count: usize) {
        let count = count.min(self.buffer.len());
        self.buffer.drain(..count);
        self.start += count as u64;
        self.judged = self.judged.saturating_sub(count);
        self.first = self.first.saturating_sub(count);
        self.voiced_end = self.voiced_end.saturating_sub(count);
    }
}

/// The end-of-meeting pass over one channel: windows of up to `MERGE_MS`, one after the other, each cut at the quietest
/// `DIP_MS` of its last part. Every sound goes to the helper, whose voice detector says what is speech: the energy gate of the
/// live chunks would leave out who speaks low or far from the microphone. Only silence is left out.
#[derive(Default)]
pub struct Merger {
    /// The audio of the channel from `start` (samples on the meeting clock), with no hole.
    buffer: Vec<f32>,
    start: u64,
}

impl Merger {
    /// Takes the next frame of the channel. Returns the windows that it closed.
    pub fn push(&mut self, start_ms: u64, samples: &[f32]) -> Vec<Chunk> {
        let at = start_ms * SAMPLES_PER_MS as u64;
        let mut out = Vec::new();
        // The same rule as the chunker: a frame up to 20 ms late follows on, a later one starts anew.
        if self.buffer.is_empty() || at > self.start + (self.buffer.len() + 20 * SAMPLES_PER_MS) as u64 {
            out.extend(self.flush());
            self.start = at;
        }
        self.buffer.extend_from_slice(samples);
        let most = MERGE_MS * SAMPLES_PER_MS;
        while self.buffer.len() > most {
            let end = quietest(&self.buffer, most * 2 / 3, most);
            out.extend(self.take(end));
        }
        out
    }

    /// The last window of the channel.
    pub fn flush(&mut self) -> Option<Chunk> {
        self.take(self.buffer.len())
    }

    fn take(&mut self, end: usize) -> Option<Chunk> {
        let samples: Vec<f32> = self.buffer.drain(..end).collect();
        let start_ms = self.start / SAMPLES_PER_MS as u64;
        self.start += end as u64;
        samples.iter().any(|sample| sample.abs() > SILENT).then_some(Chunk { start_ms, samples })
    }
}

/// The middle of the quietest `DIP_MS` of `audio` between `from` and `to`, or `to` when there is not that much.
fn quietest(audio: &[f32], from: usize, to: usize) -> usize {
    let window = DIP_MS * SAMPLES_PER_MS;
    let mut best = (f32::MAX, to);
    let mut at = from.min(to.saturating_sub(window));
    while at + window <= to {
        let energy = audio[at..at + window].iter().map(|sample| sample * sample).sum::<f32>();
        if energy < best.0 {
            best = (energy, at + window / 2);
        }
        at += HOP;
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = SAMPLE_RATE as usize;

    /// A tone at about -20 dBFS stands for speech. A little noise at about -62 dBFS stands for a quiet room.
    fn signal(parts: &[(f32, bool)]) -> Vec<f32> {
        let mut out = Vec::new();
        let mut noise = 12345u32;
        for &(seconds, speech) in parts {
            for i in 0..(seconds * RATE as f32) as usize {
                noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                let hiss = ((noise >> 16) as f32 / 65535.0 - 0.5) * 0.0025;
                let tone = if speech { 0.14 * (i as f32 * 0.21).sin() * (1.0 + (i as f32 * 0.0013).sin() * 0.3) } else { 0.0 };
                out.push(hiss + tone);
            }
        }
        out
    }

    /// Feeds the audio as 20 ms frames on one clock, then flushes.
    fn cut(audio: &[f32]) -> Vec<Chunk> {
        let mut chunker = Chunker::default();
        let mut chunks = Vec::new();
        for (i, frame) in audio.chunks(RATE / 50).enumerate() {
            chunks.extend(chunker.push(i as u64 * 20, frame));
        }
        chunks.extend(chunker.flush());
        chunks
    }

    fn ms(chunk: &Chunk) -> (u64, u64) {
        (chunk.start_ms, chunk.start_ms + chunk.samples.len() as u64 * 1000 / RATE as u64)
    }

    #[test]
    fn speech_is_cut_at_the_end_of_a_turn_and_the_silence_is_dropped() {
        let chunks = cut(&signal(&[(3.0, false), (2.0, true), (2.5, false), (3.0, true), (4.0, false)]));
        assert_eq!(chunks.len(), 2, "{:?}", chunks.iter().map(ms).collect::<Vec<_>>());
        let (first, second) = (ms(&chunks[0]), ms(&chunks[1]));
        // Each chunk holds its speech, a little room around it, and none of the long silence.
        assert!(first.0 <= 3000 && first.0 >= 2500 && first.1 >= 5000 && first.1 <= 5700, "{first:?}");
        assert!(second.0 <= 7500 && second.0 >= 7000 && second.1 >= 10_500 && second.1 <= 11_200, "{second:?}");
        assert!(chunks.iter().all(|chunk| chunk.samples.len() < 4 * RATE));
    }

    #[test]
    fn pauses_shorter_than_a_turn_end_merge_the_speech_until_ten_seconds() {
        // Three utterances with pauses of 1.5 s: before 10 s no pause cuts, so they are one chunk with their pauses.
        let chunks = cut(&signal(&[(1.0, false), (2.0, true), (1.5, false), (2.0, true), (1.5, false), (2.0, true), (3.0, false)]));
        assert_eq!(chunks.len(), 1, "{:?}", chunks.iter().map(ms).collect::<Vec<_>>());
        let (start, end) = ms(&chunks[0]);
        assert!((500..=1000).contains(&start) && (10_000..=10_400).contains(&end), "{start}..{end}");
    }

    #[test]
    fn after_ten_seconds_the_next_short_pause_cuts() {
        // 4 s, a pause of 1 s, 6 s (now past 10 s), a pause of 0.4 s, 3 s: the first cut is at the short pause after 10 s.
        let chunks = cut(&signal(&[(1.0, false), (4.0, true), (1.0, false), (6.0, true), (0.4, false), (3.0, true), (3.0, false)]));
        assert_eq!(chunks.len(), 2, "{:?}", chunks.iter().map(ms).collect::<Vec<_>>());
        let first = ms(&chunks[0]);
        assert!(first.1 - first.0 >= 10_000 && first.1 >= 12_000 && first.1 <= 12_400, "{first:?}");
    }

    #[test]
    fn the_phrase_that_is_being_said_can_be_read_before_it_ends() {
        let audio = signal(&[(1.0, false), (3.0, true), (2.5, false)]);
        let mut chunker = Chunker::default();
        let mut seen = Vec::new();
        for (i, frame) in audio.chunks(RATE / 50).enumerate() {
            assert!(chunker.push(i as u64 * 20, frame).is_empty() || i * 20 >= 5500);
            if let Some((start, samples, voiced)) = chunker.open_phrase() {
                seen.push((i as u64 * 20, start, samples.len() / (RATE / 1000), voiced));
            }
        }
        // It opens about a second after the speech starts, and its audio grows with the speech.
        let first = seen.first().expect("the open phrase is visible");
        assert!(first.0 >= 1000 && first.0 <= 1200 && first.1 >= 600 && first.1 <= 1000, "{first:?}");
        assert!(seen.iter().any(|(at, _, length, voiced)| *at >= 3500 && *length >= 2800 && *voiced >= 2500), "{seen:?}");
        // After the end of the turn the phrase is closed.
        assert!(chunker.open_phrase().is_none());
    }

    #[test]
    fn the_open_phrase_spans_the_whole_chunk_across_its_short_pauses() {
        let audio = signal(&[(1.0, false), (3.0, true), (1.0, false), (3.0, true)]);
        let mut chunker = Chunker::default();
        for (i, frame) in audio.chunks(RATE / 50).enumerate() {
            assert!(chunker.push(i as u64 * 20, frame).is_empty());
        }
        // The provisional reading covers both utterances, so the final chunk replaces exactly what it showed.
        let (start, samples, voiced) = chunker.open_phrase().expect("still open");
        assert!((600..=1000).contains(&start), "{start}");
        assert!(samples.len() >= 7 * RATE && voiced >= 5500, "{} {voiced}", samples.len());
    }

    #[test]
    fn a_click_is_not_speech_and_a_short_word_is() {
        assert!(cut(&signal(&[(2.0, false), (0.12, true), (2.0, false)])).is_empty());
        assert_eq!(cut(&signal(&[(2.0, false), (0.5, true), (2.0, false)])).len(), 1);
        assert!(cut(&signal(&[(5.0, false)])).is_empty(), "silence makes no chunk");
    }

    #[test]
    fn a_short_pause_inside_a_sentence_does_not_cut_it() {
        let chunks = cut(&signal(&[(1.0, false), (2.0, true), (0.4, false), (2.0, true), (2.0, false)]));
        assert_eq!(chunks.len(), 1);
    }

    #[test]
    fn a_long_turn_is_cut_at_a_short_pause_after_ten_seconds() {
        let chunks = cut(&signal(&[(1.0, false), (14.0, true), (0.35, false), (6.0, true), (2.5, false)]));
        assert_eq!(chunks.len(), 2, "{:?}", chunks.iter().map(ms).collect::<Vec<_>>());
        assert!(ms(&chunks[0]).1 >= 15_000 && ms(&chunks[0]).1 <= 15_800);
    }

    #[test]
    fn speech_that_never_pauses_is_cut_under_thirty_seconds_and_loses_nothing() {
        let audio = signal(&[(1.0, false), (70.0, true), (2.0, false)]);
        let chunks = cut(&audio);
        assert!(chunks.len() >= 3);
        for chunk in &chunks {
            assert!(chunk.samples.len() <= MAX_CHUNK_MS * RATE / 1000, "{} s", chunk.samples.len() / RATE);
            assert!(chunk.samples.len() <= meetings_wire::MAX_SAMPLES);
            // Never cut before the chunk holds ten seconds.
            assert!(chunk.samples.len() >= 10 * RATE || chunk == chunks.last().unwrap(), "{} s", chunk.samples.len() / RATE);
        }
        // The chunks follow each other: each one starts where the one before it ended, within the pre-roll.
        for pair in chunks.windows(2) {
            let gap = ms(&pair[1]).0 as i64 - ms(&pair[0]).1 as i64;
            assert!((-400..=100).contains(&gap), "gap {gap} ms");
        }
        let heard: usize = chunks.iter().map(|chunk| chunk.samples.len()).sum();
        assert!(heard >= 69 * RATE, "{} s of 70", heard / RATE);
    }

    #[test]
    fn a_pause_of_the_recording_ends_the_chunk_and_the_clock_jumps() {
        let mut chunker = Chunker::default();
        let speech = signal(&[(0.0, false), (2.0, true)]);
        // (The pause of the recording ends the chunk at once, with no turn-end pause.)
        let mut chunks = Vec::new();
        for (i, frame) in speech.chunks(RATE / 50).enumerate() {
            chunks.extend(chunker.push(i as u64 * 20, frame));
        }
        chunks.extend(chunker.flush());
        assert_eq!(chunks.len(), 1);
        // After the pause the frames start at the clock of the meeting, 60 s later.
        let again = signal(&[(2.0, true), (2.0, false)]);
        for (i, frame) in again.chunks(RATE / 50).enumerate() {
            chunks.extend(chunker.push(60_000 + i as u64 * 20, frame));
        }
        chunks.extend(chunker.flush());
        assert_eq!(chunks.len(), 2);
        assert!(chunks[1].start_ms >= 59_500 && chunks[1].start_ms <= 60_100, "{}", chunks[1].start_ms);
    }

    #[test]
    fn a_noisy_room_raises_the_gate_and_speech_still_passes() {
        // Hiss at about -40 dBFS in the whole recording; speech 20 dB over it.
        let mut audio = signal(&[(3.0, false), (2.0, true), (3.0, false)]);
        let mut state = 99u32;
        for sample in &mut audio {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            *sample += ((state >> 16) as f32 / 65535.0 - 0.5) * 0.03;
        }
        let chunks = cut(&audio);
        assert_eq!(chunks.len(), 1, "{:?}", chunks.iter().map(ms).collect::<Vec<_>>());
    }

    /// Feeds the audio to the end-of-meeting merger as 20 ms frames from `offset_ms`, then flushes.
    fn merge(audio: &[f32], offset_ms: u64) -> Vec<Chunk> {
        let mut merger = Merger::default();
        let mut windows = Vec::new();
        for (i, frame) in audio.chunks(RATE / 50).enumerate() {
            windows.extend(merger.push(offset_ms + i as u64 * 20, frame));
        }
        windows.extend(merger.flush());
        windows
    }

    #[test]
    fn the_end_pass_covers_all_of_the_channel_also_who_speaks_low() {
        // A low voice (-52 dBFS) between two loud ones, under the gate of the live chunks.
        let loud = signal(&[(1.0, false), (20.0, true), (0.5, false)]);
        let low: Vec<f32> = signal(&[(18.0, true)]).iter().map(|sample| sample * 0.025).collect();
        let audio = [&loud[..], &low[..], &loud[..]].concat();
        assert!(cut(&audio).iter().all(|chunk| !(ms(chunk).0..ms(chunk).1).contains(&30_000)));
        let windows = merge(&audio, 0);
        assert!(windows.iter().all(|window| window.samples.len() <= meetings_wire::MAX_SAMPLES));
        assert!(windows.iter().flat_map(|window| &window.samples).eq(&audio), "no sample is left out or read twice");
        // The cuts are in the pauses.
        assert!(windows.len() >= 3);
    }

    #[test]
    fn the_end_pass_leaves_out_long_silence() {
        let audio = [signal(&[(2.0, true)]), vec![0.0; 300 * RATE], signal(&[(2.0, true)])].concat();
        let windows = merge(&audio, 0);
        assert_eq!(windows.len(), 2, "{:?}", windows.iter().map(ms).collect::<Vec<_>>());
    }

    #[test]
    fn the_end_pass_cuts_a_turn_that_never_pauses_and_a_pause_of_the_recording() {
        let windows = merge(&signal(&[(1.0, false), (70.0, true), (2.0, false)]), 0);
        assert!(windows.len() >= 3);
        assert!(windows.iter().all(|window| window.samples.len() <= meetings_wire::MAX_SAMPLES));
        // Two stretches on one clock with a hole of a minute between them never share a window.
        let mut merger = Merger::default();
        let speech = signal(&[(0.5, false), (3.0, true), (0.5, false)]);
        let mut windows = Vec::new();
        for (i, frame) in speech.chunks(RATE / 50).enumerate() {
            windows.extend(merger.push(i as u64 * 20, frame));
        }
        for (i, frame) in speech.chunks(RATE / 50).enumerate() {
            windows.extend(merger.push(60_000 + i as u64 * 20, frame));
        }
        windows.extend(merger.flush());
        assert_eq!(windows.len(), 2, "{:?}", windows.iter().map(ms).collect::<Vec<_>>());
        assert!(windows[1].start_ms >= 60_000 && windows[0].start_ms + 5000 < 60_000);
    }
}
