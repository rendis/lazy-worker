//! Cuts the audio of one channel into chunks at its pauses. Whisper reads windows of up to 30 s, and a whole file makes it
//! loop and keep one language (`poc/meetings/p1-models`), so a chunk ends where the speaker stops, never at a fixed
//! length. Silence between chunks is dropped: nothing goes to the model that nobody said.
//!
//! The voice activity is an energy gate on 10 ms hops: a hop is voiced when it is `ABOVE_FLOOR_DB` over the noise floor
//! of the channel (which the gate follows by itself) and over `MIN_DB`. It needs no model, and Whisper's own
//! no-speech check is the second line against noise.
//!
//! - A pause of `PAUSE_MS` ends the chunk. After `SOFT_MS` of speech a shorter pause (`SOFT_PAUSE_MS`) does, so a long
//!   turn shows its text while it goes on.
//! - A turn that never pauses is cut at `HARD_MS` at the quietest `DIP_MS` of its last `DIP_SEARCH_MS`, and the rest
//!   starts the next chunk.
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
const PAUSE_MS: usize = 600;
const SOFT_MS: usize = 12_000;
const SOFT_PAUSE_MS: usize = 300;
const HARD_MS: usize = 25_000;
const DIP_MS: usize = 300;
const DIP_SEARCH_MS: usize = 6_000;
const MIN_SPEECH_MS: usize = 250;

/// The most audio one chunk holds. The helper refuses more than 30 s.
#[cfg(test)]
pub const MAX_CHUNK_MS: usize = HARD_MS + TAIL_MS + PAUSE_MS;

#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    /// Where the chunk starts on the meeting clock.
    pub start_ms: u64,
    pub samples: Vec<f32>,
}

pub struct Chunker {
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
        Self { buffer: Vec::new(), start: 0, expected: None, floor_db: FLOOR_MIN_DB, speaking: false, onset: 0, first: 0, voiced_end: 0, voiced_hops: 0, judged: 0 }
    }
}

fn level_db(hop: &[f32]) -> f32 {
    let energy = hop.iter().map(|sample| sample * sample).sum::<f32>() / hop.len() as f32;
    10.0 * energy.max(1e-12).log10()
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
        let pause = if length >= SOFT_MS * SAMPLES_PER_MS { SOFT_PAUSE_MS } else { PAUSE_MS } * SAMPLES_PER_MS;
        if quiet >= pause {
            let end = (self.voiced_end + TAIL_MS * SAMPLES_PER_MS).min(length);
            chunks.extend(self.cut(end));
            self.speaking = false;
            self.onset = 0;
        } else if length >= HARD_MS * SAMPLES_PER_MS {
            let end = self.quietest(length);
            chunks.extend(self.cut(end));
            // The turn goes on: what is left starts the next chunk, and it is speech already.
            self.speaking = true;
            self.voiced_hops = self.buffer.len() / HOP;
        }
    }

    /// The middle of the quietest `DIP_MS` of the last `DIP_SEARCH_MS`.
    fn quietest(&self, length: usize) -> usize {
        let window = DIP_MS * SAMPLES_PER_MS;
        let from = length.saturating_sub(DIP_SEARCH_MS * SAMPLES_PER_MS);
        let mut best = (f32::MAX, length);
        let mut at = from;
        while at + window <= length {
            let energy = self.buffer[at..at + window].iter().map(|sample| sample * sample).sum::<f32>();
            if energy < best.0 {
                best = (energy, at + window / 2);
            }
            at += HOP;
        }
        best.1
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
    fn speech_is_cut_at_its_pauses_and_the_silence_is_dropped() {
        let chunks = cut(&signal(&[(3.0, false), (2.0, true), (1.5, false), (3.0, true), (4.0, false)]));
        assert_eq!(chunks.len(), 2, "{:?}", chunks.iter().map(ms).collect::<Vec<_>>());
        let (first, second) = (ms(&chunks[0]), ms(&chunks[1]));
        // Each chunk holds its speech, a little room around it, and none of the long silence.
        assert!(first.0 <= 3000 && first.0 >= 2500 && first.1 >= 5000 && first.1 <= 5700, "{first:?}");
        assert!(second.0 <= 6500 && second.0 >= 6000 && second.1 >= 9500 && second.1 <= 10_200, "{second:?}");
        assert!(chunks.iter().all(|chunk| chunk.samples.len() < 4 * RATE));
    }

    #[test]
    fn the_phrase_that_is_being_said_can_be_read_before_it_ends() {
        let audio = signal(&[(1.0, false), (3.0, true), (1.0, false)]);
        let mut chunker = Chunker::default();
        let mut seen = Vec::new();
        for (i, frame) in audio.chunks(RATE / 50).enumerate() {
            assert!(chunker.push(i as u64 * 20, frame).is_empty() || i * 20 >= 4000);
            if let Some((start, samples, voiced)) = chunker.open_phrase() {
                seen.push((i as u64 * 20, start, samples.len() / (RATE / 1000), voiced));
            }
        }
        // It opens about a second after the speech starts, and its audio grows with the speech.
        let first = seen.first().expect("the open phrase is visible");
        assert!(first.0 >= 1000 && first.0 <= 1200 && first.1 >= 600 && first.1 <= 1000, "{first:?}");
        assert!(seen.iter().any(|(at, _, length, voiced)| *at >= 3500 && *length >= 2800 && *voiced >= 2500), "{seen:?}");
        // After the pause the phrase is closed.
        assert!(chunker.open_phrase().is_none());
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
    fn a_long_turn_is_cut_at_a_short_pause_after_twelve_seconds() {
        let chunks = cut(&signal(&[(1.0, false), (14.0, true), (0.35, false), (6.0, true), (2.0, false)]));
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
}
