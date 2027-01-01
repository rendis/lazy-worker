//! Cohere Transcribe 2.0 through transcribe.cpp, and the small detector that says which language each person speaks. Both come
//! only from the app's verified descriptors.

use crate::{words::Recognition, Staged};
use flate2::bufread::GzDecoder;
use meetings_wire::{language::Guard, Language, Word, FIRST_MODEL_FD, MAX_WORDS, SAMPLE_RATE};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader, Read},
    ops::Range,
    os::fd::FromRawFd,
};
use tinyasr::lid;
use transcribe_cpp::{Error, Model as Weights, RunOptions, Session, TimestampKind, Transcript};

/// Where the two files of this module are among the descriptors.
const WEIGHTS: i32 = 0;
const DETECTOR: i32 = 4;
/// The least speech that says which language it is in, and how sure the detector must be of it: its score among all the
/// languages it knows, and its share among the ones of the meeting.
const CLIP: usize = 4 * SAMPLE_RATE as usize;
/// The length of the quiet where a chunk is cut.
const QUIET: usize = SAMPLE_RATE as usize / 5;
const HEARD: f32 = 0.5;
const CLEAR: f32 = 0.9;

pub struct Model {
    session: Session,
    detector: lid::Model,
    /// The language of each source of audio (`Request::Transcribe`).
    guards: HashMap<u32, Guard>,
}

// Neither a gzip header nor the stream can increase the allocation. Require a single
// complete member with a valid trailer and exactly the expected number of bytes.
fn unpack(reader: impl BufRead, size: usize) -> Option<Vec<u8>> {
    let mut gzip = GzDecoder::new(reader);
    let mut data = vec![0; size];
    gzip.read_exact(&mut data).ok()?;
    if gzip.read(&mut [0]).ok()? != 0 || !gzip.into_inner().fill_buf().ok()?.is_empty() {
        return None;
    }
    Some(data)
}

fn detector() -> Option<lid::Model> {
    // SAFETY: the speech mode owns this descriptor and consumes it once, here.
    let file = unsafe { File::from_raw_fd(FIRST_MODEL_FD + DETECTOR) };
    let mut detector = lid::Model::from_bytes(&unpack(BufReader::new(file), 4_443_098)?).ok()?;
    detector.set_threads(2);
    Some(detector)
}

impl Model {
    pub fn load() -> Option<Box<Self>> {
        transcribe_cpp::disable_logging();
        // The weights stay mapped after the name goes, so the system can take their memory back when it needs it.
        let file = Staged::new(WEIGHTS).ok()?;
        let session = Weights::load(file.path()).ok()?.session().ok()?;
        Some(Box::new(Self { session, detector: detector()?, guards: HashMap::new() }))
    }

    // The helper's Silero pass already removed noise. Keep both probabilities so the
    // guard can distinguish a close result from a clear change of language.
    fn scores(&self, allowed: &[String], samples: &[f32]) -> Vec<(String, f32)> {
        let codes: Vec<_> = allowed.iter().map(String::as_str).collect();
        let scores = self.detector.predict_parallel(samples, lid::Mode::Fast);
        self.detector.languages().iter().zip(self.detector.restrict(&scores, &codes))
            .filter(|(code, _)| allowed.contains(code))
            .map(|(code, score)| (code.clone(), score))
            .collect()
    }

    // Provisional readings reuse the current language, or predict one without changing the guard.
    fn language(&mut self, language: Language, source: u32, samples: &[f32], provisional: bool) -> Option<String> {
        let allowed = language.allowed();
        if provisional {
            let current = self.guards.get(&source).and_then(Guard::current);
            if let Some(code) = current.filter(|code| allowed.iter().any(|candidate| candidate == code)) {
                return Some(code.to_owned());
            }
        }
        let scores = if allowed.len() > 1 { self.scores(&allowed, samples) } else { Vec::new() };
        if provisional {
            return Guard::default().choose(&allowed, &scores, 0.);
        }
        self.guards.entry(source).or_default().choose(&allowed, &scores, samples.len() as f32 / SAMPLE_RATE as f32)
    }

    /// Writes down the speech of one source. A chunk that goes from one language to another is read in parts, each in its own:
    /// the model writes one language at a time, and leaves out what comes in another.
    pub fn recognize(&mut self, language: Language, source: u32, samples: &[f32], provisional: bool) -> Option<Recognition> {
        let allowed = language.allowed();
        let parts = if allowed.len() > 1 && !provisional {
            parts(samples, |clip| {
                let scores = self.scores(&allowed, clip);
                let total: f32 = scores.iter().map(|(_, score)| score).sum();
                scores.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).filter(|(_, score)| *score >= HEARD && *score >= CLEAR * total).map(|(code, _)| code)
            })
        } else {
            Vec::new()
        };
        if parts.is_empty() {
            let language = self.language(language, source, samples, provisional)?;
            return self.read(language, samples, provisional);
        }
        let mut whole: Option<Recognition> = None;
        for (range, code) in parts {
            // This much clear speech settles the language of the source: no second chunk has to agree.
            self.guards.entry(source).or_default().choose(&allowed, &[(code.clone(), 1.)], f32::INFINITY);
            let offset = range.start as u64 * 1000 / u64::from(SAMPLE_RATE);
            let mut part = self.read(code, &samples[range], provisional)?;
            part.shift(offset);
            match &mut whole {
                Some(whole) => whole.join(part),
                None => whole = Some(part),
            }
        }
        whole
    }

    fn read(&mut self, language: String, samples: &[f32], provisional: bool) -> Option<Recognition> {
        let timestamps = if provisional { TimestampKind::None } else { TimestampKind::Word };
        let options = RunOptions { timestamps, language: Some(language.clone()), ..RunOptions::default() };
        let mut run = |samples: &[f32]| {
            let (Transcript { text, words, .. }, whole) = match self.session.run(samples, &options) {
                Ok(transcript) => (transcript, true),
                Err(Error::OutputTruncated { partial, .. } | Error::OutputRepetition { partial, .. }) => (partial.map(|partial| *partial).unwrap_or_default(), false),
                Err(_) => return None,
            };
            let words = words.into_iter().take(MAX_WORDS)
                .map(|word| Word { text: word.text.trim().to_owned(), start_ms: word.t0_ms.max(0) as u64, end_ms: word.t1_ms.max(word.t0_ms).max(0) as u64 })
                .filter(|word| !word.text.is_empty())
                .collect();
            Some((Recognition { language: language.clone(), text: text.trim().to_owned(), words }, whole))
        };
        // A preview that is cut shows what there is: the final reading comes soon.
        if provisional { run(samples).map(|(read, _)| read) } else { whole(samples, run) }
    }
}

/// Reads a chunk with `run`, which gives the text and whether the model came to the end of the audio. The limit is far over what
/// 30 s of speech hold, so a reading that stops before the end repeated itself. Then each half is read alone, in the same
/// language, which takes the model out of what it repeated. Two halves that came to their end take the place of the first
/// reading, also when they say less: what ran on may be long and never said. Otherwise the one that says more stays, and the
/// first reading when a half cannot be read or nothing is heard in them.
fn whole(samples: &[f32], mut run: impl FnMut(&[f32]) -> Option<(Recognition, bool)>) -> Option<Recognition> {
    let (first, done) = run(samples)?;
    if done || samples.len() < 2 * CLIP {
        return Some(first);
    }
    let middle = samples.len() / 2;
    let cut = quietest(samples, middle - CLIP / 2..middle + CLIP / 2);
    let Some((mut read, start_done)) = run(&samples[..cut]) else { return Some(first) };
    let Some((mut rest, rest_done)) = run(&samples[cut..]) else { return Some(first) };
    rest.shift(cut as u64 * 1000 / u64::from(SAMPLE_RATE));
    read.join(rest);
    let ended = start_done && rest_done && !read.text.is_empty();
    Some(if ended || read.text.chars().count() >= first.text.chars().count() { read } else { first })
}

/// The middle of the quietest `QUIET` of the samples that starts in `range`, or its start when there is none.
fn quietest(samples: &[f32], range: Range<usize>) -> usize {
    let energy = |at: &usize| samples[*at..*at + QUIET].iter().map(|x| x * x).sum::<f32>();
    let start = range.start;
    range.step_by(QUIET / 2).min_by(|a, b| energy(a).total_cmp(&energy(b))).unwrap_or(start) + QUIET / 2
}

/// The parts of a chunk, each in one language, or none when no clip of it is clear. `hear` says the language of a clip, or none
/// when it is not sure: such a clip goes with the one before it. Every cut is at the quietest moment between two clear clips.
fn parts(samples: &[f32], hear: impl Fn(&[f32]) -> Option<String>) -> Vec<(Range<usize>, String)> {
    let mut parts: Vec<(Range<usize>, String)> = Vec::new();
    // The middle of the last clear clip.
    let mut before = 0;
    let Some(last) = samples.len().checked_sub(CLIP) else { return parts };
    for start in (0..last).step_by(CLIP / 2).chain([last]) {
        let Some(code) = hear(&samples[start..start + CLIP]) else { continue };
        let middle = start + CLIP / 2;
        match parts.last_mut() {
            None => parts.push((0..samples.len(), code)),
            Some(part) if part.1 != code => {
                let cut = quietest(samples, before..middle - QUIET);
                part.0.end = cut;
                parts.push((cut..samples.len(), code));
            }
            Some(_) => {}
        }
        before = middle;
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::{parts, unpack, whole, CLIP};
    use crate::words::Recognition;
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;

    #[test]
    fn a_pack_has_one_complete_member_of_exactly_the_expected_size() {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(b"hello").unwrap();
        let mut bytes = encoder.finish().unwrap();
        assert_eq!(unpack(&bytes[..], 5).unwrap(), b"hello");
        assert!(unpack(&bytes[..], 4).is_none());
        assert!(unpack(&bytes[..], 6).is_none());
        assert!(unpack(&bytes[..bytes.len() - 1], 5).is_none());
        bytes.push(0);
        assert!(unpack(&bytes[..], 5).is_none());
    }

    #[test]
    fn a_reading_that_repeats_itself_is_read_in_halves_and_never_lost() {
        let audio = vec![0.1; 4 * CLIP];
        let read = |text: &str, done| {
            let words = vec![meetings_wire::Word { text: text.into(), start_ms: 100, end_ms: 200 }];
            Some((Recognition { language: "es".into(), text: text.into(), words }, done))
        };
        // Both halves are read: their text takes the place of the cut one, with its times on the chunk.
        let halves = whole(&audio, |clip| if clip.len() == audio.len() { read("uno", false) } else { read("uno dos", true) }).unwrap();
        assert_eq!(halves.text, "uno dos uno dos");
        assert!((6000..10_100).contains(&halves.words[1].start_ms), "{}", halves.words[1].start_ms);
        // The engine fails on the second half: what the first reading wrote stays.
        let mut calls = 0;
        let kept = whole(&audio, |clip| {
            calls += 1;
            if clip.len() == audio.len() { read("uno dos", false) } else if calls == 2 { read("uno", true) } else { None }
        });
        assert_eq!((kept.unwrap().text.as_str(), calls), ("uno dos", 3));
        // The first reading ran on with words that nobody said: the halves came to their end, so they stay, though shorter.
        let ran_on = |done| whole(&audio, |clip| if clip.len() == audio.len() { read("uno dos tres cuatro cinco seis", false) } else { read("uno", done) }).unwrap().text;
        assert_eq!(ran_on(true), "uno uno");
        assert_eq!(ran_on(false), "uno dos tres cuatro cinco seis", "halves that were cut too prove nothing");
        // Halves where nothing is heard do not replace the first reading, and a whole reading is not repeated.
        assert_eq!(whole(&audio, |clip| if clip.len() == audio.len() { read("uno dos", false) } else { read("", true) }).unwrap().text, "uno dos");
        assert_eq!(whole(&audio, |clip| (clip.len() == audio.len()).then(|| read("uno", true)).flatten()).unwrap().text, "uno");
        assert!(whole(&audio, |_| None).is_none(), "an engine that fails at once is a failure");
    }

    #[test]
    fn a_chunk_is_cut_in_the_quiet_where_the_language_clearly_changes() {
        // Spanish is 0.1 loud and English 0.2, with a pause between them. A clip with both is not clear.
        let second = CLIP / 4;
        let mut audio = vec![0.1; 20 * second];
        audio[13 * second..].fill(0.2);
        audio[12 * second + second / 2..13 * second].fill(0.);
        let hear = |clip: &[f32]| match (clip.contains(&0.1), clip.contains(&0.2)) {
            (true, false) => Some("es".to_owned()),
            (false, true) => Some("en".to_owned()),
            _ => None,
        };
        let cut = parts(&audio, hear);
        assert_eq!(cut.iter().map(|(_, code)| code.as_str()).collect::<Vec<_>>(), ["es", "en"]);
        assert!((12 * second + second / 2..13 * second).contains(&cut[0].0.end), "{cut:?}");
        assert_eq!((cut[0].0.start, cut[1].0.clone()), (0, cut[0].0.end..audio.len()));
        assert_eq!(parts(&audio[..12 * second], hear), [(0..12 * second, "es".to_owned())]);
        assert!(parts(&audio, |_| None).is_empty());
        assert!(parts(&audio[..CLIP - 1], hear).is_empty(), "too short to tell");
    }
}
