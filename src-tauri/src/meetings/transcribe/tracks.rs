//! Read each voice on its own track. Separate only two-way crossings and use the
//! unmixed parts of this block to identify the separator's unordered outputs.

mod acoustics;

use super::{audio, audio_ms, chunker, witness::Evidence, Code, Phrase, Rereader, Speaker, Turn};
use meetings_wire::{MAX_SAMPLES, SAMPLE_RATE};
use std::{collections::{hash_map::Entry, BTreeSet, HashMap}, ops::Range};

const FRAME: usize = SAMPLE_RATE as usize / 100; // 10 ms
const BATCH: usize = 25 * 100;
const PAD: usize = 30;
// The edges of a turn are not exact. Audio this close to one belongs to it, and less than `UNCLAIMED` is a pause.
const EDGE: usize = 30;
const UNCLAIMED: usize = 60;
/// The source of the audio with no owner: the meeting channel itself. Each voice has one of its own after it.
const OTHERS: u32 = 1;

#[derive(Default)]
struct Frame {
    active: Vec<u32>,
    // If no channel is reliable, keep the audio once with no named owner.
    owners: [Option<u32>; 2],
    // Far from every turn: what is said here is a voice that the diarizer missed.
    unclaimed: bool,
}

impl Frame {
    fn clean(&self, id: u32) -> bool {
        self.active == [id] && self.owners[0] == Some(id)
    }

    fn source(&self, id: Option<u32>) -> Option<usize> {
        match id {
            Some(id) => self.owners.iter().position(|&who| who == Some(id)),
            None => (self.unclaimed || !self.active.is_empty() && self.owners == [None, None]).then_some(0),
        }
    }
}

fn timeline(turns: &[Turn], size: usize) -> (Vec<Frame>, bool) {
    let mut frames: Vec<_> = (0..size).map(|_| Frame::default()).collect();
    let tick = |ms: u64| ((ms as f64 / 10.).round_ties_even() as usize).min(size);
    for turn in turns.iter().filter(|t| t.start_ms < t.end_ms) {
        for frame in &mut frames[tick(turn.start_ms)..tick(turn.end_ms)] {
            frame.active.push(turn.speaker);
        }
    }
    for frame in &mut frames {
        frame.active.sort_unstable();
        frame.active.dedup();
        if let [only] = frame.active[..] { frame.owners[0] = Some(only) }
    }
    for gap in spans(size, 0, |i| frames[i].active.is_empty()) {
        let (start, end) = (if gap.start == 0 { 0 } else { gap.start + EDGE }, if gap.end == size { size } else { gap.end.saturating_sub(EDGE) });
        if start + UNCLAIMED <= end {
            frames[start..end].iter_mut().for_each(|frame| frame.unclaimed = true);
        }
    }
    // A more precise detector may split a single exchange many times.
    // Measure the time spent in exchanges, independent of turn count.
    let mut speech = 0;
    let mut crossed = 0;
    for passage in frames.split(|f| f.active.is_empty()) {
        speech += passage.len();
        if passage.iter().any(|f| f.active.len() > 1) { crossed += passage.len() }
    }
    (frames, crossed * 2 > speech)
}

#[derive(Debug, PartialEq)]
struct Crossing {
    window: Range<usize>,
    // Context may overlap a neighboring window. Only the core owns output.
    core: Range<usize>,
    pair: [u32; 2],
}

// Join repeated exchanges of the same pair up to 900 ms apart. Neither the
// exchange nor the 1.6 s of context on either side may include a third voice.
fn crossings(frames: &[Frame]) -> Vec<Crossing> {
    let mut windows = Vec::new();
    let mut i = 0;
    while i < frames.len() {
        let [p, q] = frames[i].active[..] else { i += 1; continue };
        let pair = [p, q];
        let allowed = |f: &Frame| f.active.iter().all(|id| pair.contains(id));
        let (mut start, mut end, mut overlap) = (i, i, 0);
        while i < frames.len() && i - end <= 90 && allowed(&frames[i]) {
            if frames[i].active.len() == 2 {
                end = i + 1;
                overlap += 1;
            }
            i += 1;
        }
        if overlap < 12 { continue }
        let core = start..end;
        let left = start.saturating_sub(160);
        let right = (end + 160).min(frames.len());
        while start > left && allowed(&frames[start - 1]) { start -= 1 }
        while end < right && allowed(&frames[end]) { end += 1 }
        if end - start >= 38 {
            for window in parts(start..end, MAX_SAMPLES / FRAME) {
                let core = window.start.max(core.start)..window.end.min(core.end);
                if core.clone().any(|i| frames[i].active == pair) {
                    windows.push(Crossing { window, core, pair });
                }
            }
        }
    }
    windows
}

// Balance long uninterrupted passages so the last request is never a tiny tail.
fn parts(span: Range<usize>, limit: usize) -> impl Iterator<Item = Range<usize>> {
    let n = span.len().div_ceil(limit);
    (0..n).map(move |i| span.start + i * span.len() / n..span.start + (i + 1) * span.len() / n)
}

fn spans(size: usize, gap: usize, keep: impl Fn(usize) -> bool) -> Vec<Range<usize>> {
    let mut spans: Vec<Range<usize>> = Vec::new();
    for i in (0..size).filter(|&i| keep(i)) {
        if let Some(last) = spans.last_mut().filter(|last| i - last.end <= gap) {
            last.end = i + 1;
        } else {
            spans.push(i..i + 1);
        }
    }
    spans
}

fn anchor(frames: &[Frame], window: &Range<usize>, id: u32) -> Vec<Range<usize>> {
    let excluded = window.start.saturating_sub(12)..window.end + 12;
    let solo = spans(frames.len(), 0, |i| !excluded.contains(&i) && frames[i].clean(id));
    let mut ranges = Vec::new();
    let mut remaining = MAX_SAMPLES;
    for s in solo.into_iter().filter(|s| s.len() >= 45) {
        let start = (s.start + 6) * FRAME;
        let range = start..((s.end - 6) * FRAME).min(start + remaining);
        remaining -= range.len();
        ranges.push(range);
        if remaining == 0 { break }
    }
    ranges
}

// Use the relative energy of each output during adjacent solo speech to
// distinguish the two possible orders when voice similarity alone is close.
fn dominance(tracks: &[Vec<f32>; 2], frames: &[Frame], id: u32) -> f64 {
    let mut total = 0.;
    let mut solo = [0.; 2];
    for (ch, track) in tracks.iter().enumerate() {
        for (x, frame) in track.as_chunks::<FRAME>().0.iter().zip(frames) {
            let energy: f64 = x.iter().map(|&v| f64::from(v * v)).sum();
            total += energy;
            if frame.clean(id) { solo[ch] += energy }
        }
    }
    let both = solo[0] + solo[1];
    if both < 0.02 * total { 0. } else { (solo[1] - solo[0]) / (both + 1e-15) }
}

// Keep the diarizer's pair when both clean references prefer different
// outputs and each is also dominant during its own adjacent solo speech.
fn agreed(scores: &[(u32, [f64; 2])], tracks: &[Vec<f32>; 2], frames: &[Frame]) -> bool {
    let [(p, [a, b]), (q, [c, d])] = *scores else { return false };
    if a > b && d > c && a > 0. && d > 0. {
        dominance(tracks, frames, p) < 0. && dominance(tracks, frames, q) > 0.
    } else if b > a && c > d && b > 0. && c > 0. {
        dominance(tracks, frames, p) > 0. && dominance(tracks, frames, q) < 0.
    } else {
        false
    }
}

// Maximize joint similarity over distinct speakers. A tie cannot choose an owner.
fn best_pair(scores: &[(u32, [f64; 2])]) -> Option<[u32; 2]> {
    let mut best = None;
    let mut high = f64::NEG_INFINITY;
    for &(p, [a, _]) in scores {
        for &(q, [_, b]) in scores {
            if p == q { continue }
            if a + b > high {
                high = a + b;
                best = Some([p, q]);
            } else if a + b == high {
                best = None;
            }
        }
    }
    best
}

// Bound memory even on a long call. Prefer a quiet boundary after two minutes.
// A capture gap starts a new block so every timestamp stays on the meeting clock.
pub(super) fn review(reader: &mut Rereader<'_>, turns: &[Turn], evidence: &mut Evidence) -> Result<(), Code> {
    let mut audio = Vec::new();
    let mut start = 0;
    let mut result = Ok(());
    reader.audio.read(|block| {
        if block.speaker != Speaker::Others || result.is_err() { return }
        let length = audio_ms(&audio);
        let end = start + length;
        if length > 0 && (block.start_ms.abs_diff(end) > audio::FOLLOW_MS || length >= 150_000
            || length >= 120_000 && !turns.iter().any(|t| t.start_ms < end + 100 && end < t.end_ms + 100))
        {
            result = read_block(reader, &audio, start, turns, evidence);
            audio.clear();
        }
        if audio.is_empty() { start = block.start_ms }
        audio.extend(block.samples);
    })?;
    result?;
    read_block(reader, &audio, start, turns, evidence)
}

fn read_block(reader: &mut Rereader<'_>, samples: &[f32], start: u64, turns: &[Turn], evidence: &mut Evidence) -> Result<(), Code> {
    let end = start + audio_ms(samples);
    let local: Vec<_> = turns.iter().filter(|t| t.start_ms < end && t.end_ms > start)
        .map(|t| Turn { start_ms: t.start_ms.saturating_sub(start), end_ms: t.end_ms.min(end) - start, speaker: t.speaker })
        .collect();
    let cuts = chunker::pauses(samples);
    let corrections = acoustics::measure(reader, samples, start, &local, &cuts, evidence)?;
    let (mut frames, dense) = timeline(&local, samples.len() / FRAME);
    for change in corrections {
        evidence.uncertain.insert(change.speaker);
        let first = (change.start_ms / 10) as usize;
        let last = (change.end_ms / 10) as usize;
        for frame in &mut frames[first..last] {
            if frame.active.len() == 1 {
                frame.owners[0] = Some(change.speaker);
            }
        }
    }
    let audio = separate(reader, samples, &mut frames, dense)?;
    for frame in frames.iter().filter(|f| f.active.len() > 1) {
        evidence.uncertain.extend(frame.owners.into_iter().flatten());
    }
    let phrases = transcribe(reader, &frames, &audio, start)?;
    for (speaker, mut phrase) in phrases.into_iter().flat_map(|(speaker, phrase)| {
        utterances(phrase, &cuts).into_iter().map(move |p| (speaker, p))
    }) {
        phrase.start_ms += start;
        phrase.end_ms += start;
        phrase.voice = speaker;
        phrase.words.clear(); // Word offsets served to restore the time of the phrase.
        reader.heard.push((Speaker::Others, phrase));
    }
    Ok(())
}

// A short "yes" can be attached to the entire next sentence by both models.
// Keep word order and the original speaker, with a boundary in the actual quiet.
fn utterances(phrase: Phrase, cuts: &[u64]) -> Vec<Phrase> {
    let first = cuts.partition_point(|&ms| ms <= phrase.start_ms);
    let end = cuts.partition_point(|&ms| ms < phrase.end_ms);
    if first >= end || phrase.words.len() < 2 || !phrase.words.is_sorted_by_key(|word| word.start_ms) {
        return vec![phrase];
    }
    let cuts = &cuts[first..end];
    let mut parts = phrase.split(None, |start, _, _| Some(cuts.partition_point(|&ms| ms <= start) as u32));
    for i in 1..parts.len() {
        let Some(&boundary) = parts[i].voice.and_then(|n| n.checked_sub(1)).and_then(|n| cuts.get(n as usize)) else { continue };
        parts[i - 1].end_ms = boundary;
        parts[i].start_ms = boundary;
    }
    parts
}

fn separate(reader: &mut Rereader<'_>, samples: &[f32], frames: &mut [Frame], local: bool) -> Result<[Vec<f32>; 2], Code> {
    let ids: Vec<_> = frames.iter().flat_map(|f| &f.active).copied().collect::<BTreeSet<_>>().into_iter().collect();
    let mut audio = [samples.to_vec(), vec![0.; samples.len()]];
    // The exact sample ranges include each window's exclusion. Never reuse a
    // reference from another block, or one that heard this crossing's context.
    let mut anchors = HashMap::new();
    for Crossing { window, core, pair } in crossings(frames) {
        let mix = &samples[window.start * FRAME..window.end * FRAME];
        let tracks = reader.listening()?.separate(mix)?;
        let probes = [reader.listening()?.embedding(&tracks[0])?, reader.listening()?.embedding(&tracks[1])?];
        let mut scores = Vec::new();
        let rest = ids.iter().filter(|id| !pair.contains(id));
        for (i, &id) in pair.iter().chain(rest).enumerate() {
            if i == pair.len() && (local || agreed(&scores, &tracks, &frames[window.clone()])) { break }
            let ranges = anchor(frames, &window, id);
            if !local && ranges.iter().map(Range::len).sum::<usize>() < 40 * FRAME { continue }
            let mut score = [0.; 2];
            if !ranges.is_empty() {
                let reference = match anchors.entry(ranges) {
                    Entry::Occupied(e) => e.into_mut(),
                    Entry::Vacant(e) => {
                        let clip: Vec<_> = e.key().iter().flat_map(|r| &samples[r.clone()]).copied().collect();
                        e.insert(reader.listening()?.embedding(&clip)?)
                    }
                };
                score = probes.each_ref().map(|v| v.iter().zip(reference.iter()).map(|(&a, &b)| f64::from(a) * f64::from(b)).sum());
            }
            if local {
                score[1] += 0.25 * dominance(&tracks, &frames[window.clone()], id);
            }
            scores.push((id, score));
        }
        // Silence or two unrelated references cannot identify a crossing.
        if !scores.iter().any(|(id, s)| pair.contains(id) && s.iter().any(|&v| v > 0.)) { continue }
        let Some(owners) = best_pair(&scores).filter(|owners| owners.iter().any(|id| pair.contains(id))) else { continue };
        for i in core {
            let j = i - window.start;
            if frames[i].active != pair { continue }
            frames[i].owners = owners.map(Some);
            for ch in 0..2 {
                audio[ch][i * FRAME..(i + 1) * FRAME].copy_from_slice(&tracks[ch][j * FRAME..(j + 1) * FRAME]);
            }
        }
    }
    Ok(audio)
}

fn transcribe(reader: &mut Rereader<'_>, frames: &[Frame], audio: &[Vec<f32>; 2], _origin: u64) -> Result<Vec<(Option<u32>, Phrase)>, Code> {
    let ids: BTreeSet<_> = frames.iter().flat_map(|f| f.owners.into_iter().flatten()).collect();
    let mut lines = Vec::new();
    for id in ids.into_iter().map(Some).chain([None]) {
        let mut batch = Batch::default();
        for span in spans(frames.len(), 18, |i| frames[i].source(id).is_some()) {
            if span.len() < 12 { continue }
            let Range { mut start, mut end } = span;
            while start > span.start.saturating_sub(14) && frames[start - 1].active.is_empty() { start -= 1 }
            while end < (span.end + 14).min(frames.len()) && frames[end].active.is_empty() { end += 1 }
            for part in parts(start..end, BATCH) {
                let Some(clip) = render(id, part.clone(), frames, audio) else { continue };
                #[cfg(test)]
                if let Some(observe) = &reader.transcription.observe_track {
                    observe(id, _origin + part.start as u64 * 10, &clip);
                }
                if batch.samples.len() + clip.len() > BATCH * FRAME {
                    batch.read(reader, id, &mut lines)?;
                }
                batch.append(part.start, &clip);
            }
        }
        batch.read(reader, id, &mut lines)?;
    }
    lines.sort_by_key(|(_, phrase)| phrase.start_ms);
    Ok(lines)
}

#[derive(Default)]
struct Batch {
    samples: Vec<f32>,
    clips: Vec<Clip>,
}

#[derive(PartialEq)]
struct Clip {
    original: u64,
    start: u64,
    end: u64,
}

// Preserve silence at the edges, but mute other speakers in short internal gaps.
fn render(id: Option<u32>, span: Range<usize>, frames: &[Frame], audio: &[Vec<f32>; 2]) -> Option<Vec<f32>> {
    let mut clip = vec![0.; span.len() * FRAME];
    let unclaimed = frames[span.clone()].iter().any(|frame| frame.unclaimed);
    for (i, samples) in span.zip(clip.as_chunks_mut::<FRAME>().0) {
        let frame = &frames[i];
        let channel = if frame.active.is_empty() { Some(0) } else { frame.source(id) };
        if let Some(ch) = channel {
            samples.copy_from_slice(&audio[ch][i * FRAME..(i + 1) * FRAME]);
        }
    }
    let peak = clip.iter().map(|x| x.abs()).fold(0., f32::max);
    if peak < 0.005 { return None }
    // Louder noise could pass for speech where no voice was found.
    let gain = if unclaimed { 1. } else { (10_f32.powf(-3. / 20.) / peak).min(6.) };
    for x in &mut clip { *x *= gain }
    Some(clip)
}

impl Batch {
    fn append(&mut self, original: usize, clip: &[f32]) {
        let offset = self.samples.len() + PAD * FRAME;
        self.samples.resize(offset, 0.);
        self.samples.extend_from_slice(clip);
        self.clips.push(Clip {
            original: original as u64 * 10,
            start: (offset / FRAME) as u64 * 10,
            end: (self.samples.len() / FRAME) as u64 * 10,
        });
    }

    fn read(&mut self, reader: &mut Rereader<'_>, id: Option<u32>, lines: &mut Vec<(Option<u32>, Phrase)>) -> Result<(), Code> {
        if self.clips.is_empty() { return Ok(()) }
        let language = reader.read.language;
        for phrase in reader.listening()?.hear(&self.samples, language, id.map_or(OTHERS, |id| OTHERS + 1 + id), false)?.phrases {
            restore(&self.clips, id, phrase, lines);
        }
        self.samples.clear();
        self.clips.clear();
        Ok(())
    }
}

// A decoder phrase can span several excerpts. Match each word by greatest
// overlap (then nearest midpoint) and put both phrase and words back in time.
fn restore(clips: &[Clip], id: Option<u32>, phrase: Phrase, lines: &mut Vec<(Option<u32>, Phrase)>) {
    let pick = |start: u64, end: u64| {
        clips.iter().rev().max_by_key(|c| (
            i128::from(end.min(c.end)) - i128::from(start.max(c.start)),
            std::cmp::Reverse(start.saturating_add(end).abs_diff(c.start + c.end)),
        )).unwrap()
    };
    let untimed = phrase.words.is_empty();
    let mut words = phrase.words;
    // Where each word is in the text, which keeps its own spaces: Japanese has none, and a word there is a piece of one.
    let mut byte = 0;
    let places: Option<Vec<usize>> = words.iter().map(|word| {
        let at = byte + phrase.text.get(byte..)?.find(&word.text)?;
        byte = at + word.text.len();
        Some(at)
    }).collect();
    let text = phrase.text.clone();
    let mut done = 0;
    if untimed {
        words.push(meetings_wire::Word { start_ms: phrase.start_ms, end_ms: phrase.end_ms, text: phrase.text });
    }
    for group in words.chunk_by_mut(|a, b| pick(a.start_ms, a.end_ms) == pick(b.start_ms, b.end_ms)) {
        let first = done;
        done += group.len();
        let start = group[0].start_ms;
        let end = group[group.len() - 1].end_ms;
        let clip = pick(start, group[0].end_ms);
        if start > clip.end + 300 || end.saturating_add(300) < clip.start { continue }
        let text = match places.as_ref().filter(|_| !untimed) {
            Some(places) => text[if first == 0 { 0 } else { places[first] }..places.get(done).copied().unwrap_or(text.len())].trim().to_owned(),
            None => group.iter().map(|word| word.text.trim()).collect::<Vec<_>>().join(" "),
        };
        if text.is_empty() { continue }
        let stamp = |t: u64| clip.original + (t.clamp(clip.start, clip.end) - clip.start);
        for word in &mut *group {
            word.start_ms = stamp(word.start_ms);
            word.end_ms = stamp(word.end_ms).max(word.start_ms);
        }
        lines.push((id, Phrase {
            start_ms: stamp(start), end_ms: stamp(end).max(stamp(start)), text,
            language: phrase.language.clone(), voice: None, words: if untimed { vec![] } else { group.to_vec() },
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meetings_wire::Word;

    #[test]
    fn a_pause_splits_whole_words_only_with_ordered_times() {
        let a = Word { text: "Yes".into(), start_ms: 0, end_ms: 400 };
        let b = Word { text: "Wait".into(), start_ms: 800, end_ms: 1200 };
        let mut p = Phrase { start_ms: 0, end_ms: 1200, text: "Yes. Wait!".into(), words: vec![a,b], voice: None, language: None };
        let parts = utterances(p.clone(), &[600]);
        assert_eq!(parts.iter().map(|p| (p.start_ms, p.end_ms, p.text.as_str())).collect::<Vec<_>>(), [(0,600,"Yes."),(600,1200,"Wait!")]);
        p.words[0].start_ms = 850;
        assert_eq!(utterances(p.clone(), &[600]), [p]);
    }

    #[test]
    fn distinct_speakers_even_when_both_channels_prefer_the_same_anchor() {
        let scores = [(4, [0.9, 0.95]), (11, [0.8, 0.4]), (53, [0.1, 0.5])];
        assert_eq!(best_pair(&scores), Some([11, 4]));
        assert_eq!(best_pair(&scores[..1]), None);
        assert_eq!(best_pair(&[(4, [0.; 2]), (11, [0.; 2])]), None);
        assert_eq!(best_pair(&[(4, [0.8, 0.9]), (11, [0.8, 0.9])]), None);
    }

    #[test]
    fn splitting_one_crossing_cannot_make_an_orderly_call_dense() {
        let mut turns = vec![
            Turn { speaker: 0, start_ms: 0, end_ms: 4000 },
            Turn { speaker: 1, start_ms: 5000, end_ms: 7000 },
        ];
        for start_ms in (5000..7000).step_by(200) {
            turns.push(Turn { speaker: 2, start_ms, end_ms: start_ms + 200 });
        }
        assert!(!timeline(&turns, 700).1);
        assert!(timeline(&turns[1..], 700).1);
    }

    #[test]
    fn speech_that_no_turn_covers_is_read_once_with_no_owner_and_a_pause_is_not() {
        // Five seconds between two turns where the diarizer found nobody, and a pause of half a second.
        let turns = [
            Turn { speaker: 3, start_ms: 0, end_ms: 2000 },
            Turn { speaker: 4, start_ms: 7000, end_ms: 9000 },
            Turn { speaker: 3, start_ms: 9500, end_ms: 11_000 },
        ];
        let (frames, _) = timeline(&turns, 1100);
        let read = spans(frames.len(), 0, |i| frames[i].source(None).is_some());
        assert_eq!((read.len(), read[0].clone()), (1, 230..670), "away from the edges of the turns");
        assert!(frames[230..670].iter().all(|f| f.source(Some(3)).is_none() && f.source(Some(4)).is_none()));
        // It keeps its level: louder noise could pass for speech.
        let audio = [vec![0.01; 1100 * FRAME], vec![0.; 1100 * FRAME]];
        assert!(render(None, 230..670, &frames, &audio).unwrap().iter().all(|&x| x == 0.01));
        assert!(render(Some(3), 0..200, &frames, &audio).unwrap().iter().all(|&x| x > 0.05));
        // A block with no turn at all is read too.
        assert!(timeline(&[], 300).0.iter().all(|f| f.source(None) == Some(0)));
    }

    #[test]
    fn a_third_voice_ends_the_exchange_and_stays_out_of_the_separator() {
        let turns = [
            Turn { speaker: 70, start_ms: 0, end_ms: 3000 },
            Turn { speaker: 6, start_ms: 300, end_ms: 700 },
            Turn { speaker: 6, start_ms: 900, end_ms: 1200 },
            Turn { speaker: 15, start_ms: 1100, end_ms: 1200 },
            Turn { speaker: 6, start_ms: 1300, end_ms: 1600 },
        ];
        let (frames, local) = timeline(&turns, 300);
        assert!(local);
        assert_eq!(crossings(&frames), [
            Crossing { window: 0..110, core: 30..110, pair: [6, 70] },
            Crossing { window: 120..300, core: 130..160, pair: [6, 70] },
        ]);
        assert_eq!(frames[115].owners, [None, None]);
        assert_eq!(frames[115].source(Some(70)), None);
        assert_eq!(frames[115].source(None), Some(0));
        let ranges = anchor(&frames, &(0..110), 70);
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0], 166 * FRAME..294 * FRAME);
        let mut frames = frames;
        frames[160..300].iter_mut().for_each(|f| f.owners[0] = Some(6));
        assert!(anchor(&frames, &(0..110), 70).is_empty());
        assert!(anchor(&frames, &(0..110), 6).is_empty());
    }

    #[test]
    fn words_straddling_padding_return_to_their_own_excerpts() {
        let mut batch = Batch::default();
        batch.append(80, &vec![0.1; 50 * FRAME]);
        batch.append(420, &vec![0.1; 50 * FRAME]);
        let phrase = Phrase {
            start_ms: 280, end_ms: 1650, text: "Blue sky".into(), language: Some("en".into()), voice: None,
            words: vec![
                Word { start_ms: 280, end_ms: 820, text: "Blue".into() },
                Word { start_ms: 1010, end_ms: 1650, text: "sky".into() },
            ],
        };
        let mut lines = Vec::new();
        restore(&batch.clips, Some(19), phrase, &mut lines);
        assert_eq!(lines.len(), 2);
        for ((id, line), (text, start, end)) in lines.iter().zip([("Blue", 800, 1300), ("sky", 4200, 4700)]) {
            assert_eq!((*id, line.text.as_str(), line.start_ms, line.end_ms), (Some(19), text, start, end));
            assert_eq!(line.words, [Word { text: text.into(), start_ms: start, end_ms: end }]);
        }
    }

    #[test]
    fn a_rebuilt_line_keeps_the_spaces_of_the_text() {
        let mut batch = Batch::default();
        batch.append(80, &vec![0.1; 100 * FRAME]);
        let word = |text: &str, start_ms, end_ms| Word { start_ms, end_ms, text: text.into() };
        for (text, words) in [
            ("会議を始めます。", vec![word("会議", 200, 500), word("を", 500, 600), word("始め", 600, 900), word("ます。", 900, 1200)]),
            ("Blue, big sky.", vec![word("Blue,", 200, 500), word("sky.", 900, 1200)]),
        ] {
            let phrase = Phrase { start_ms: 200, end_ms: 1200, text: text.into(), language: None, voice: None, words };
            let mut lines = Vec::new();
            restore(&batch.clips, Some(19), phrase, &mut lines);
            assert_eq!(lines.iter().map(|(_, line)| line.text.as_str()).collect::<Vec<_>>(), [text]);
        }
    }

    #[test]
    fn long_crossings_and_solos_leave_no_short_tail_or_repeated_frame() {
        for limit in [MAX_SAMPLES / FRAME, BATCH] {
            let span = 17..(18 + limit * 3);
            let cuts: Vec<_> = parts(span.clone(), limit).collect();
            assert!(cuts.iter().all(|c| (38..=limit).contains(&c.len())));
            assert!(cuts.into_iter().flatten().eq(span));
        }
    }
}
