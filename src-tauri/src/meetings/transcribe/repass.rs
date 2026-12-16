//! The end-of-meeting pass (layer three of the transcript): when the recording ends, the whole meeting is read again the
//! way WhisperX reads a file (Bain et al. 2023): each channel cut at its pauses and merged into windows of up to 30 s
//! (`chunker::Merger`), beam search of 5 with the temperature fallback, no previous text (WhisperX and faster-whisper
//! batched force `condition_on_previous_text` off; the live text keeps it off too), the glossary as the initial prompt and
//! the language of each window from `language::Guard`, as live. Offline reading beats live reading (whisper_streaming,
//! Macháček et al. 2023, Table 3: 7.9 against 8.0–8.5 WER in English).
//!
//! This file holds what is pure: how the lines that the pass heard take the place of the live lines (`realign`).
//!
//! - Speakers: the meeting channel takes the speaker of the final diarization of the whole channel (`Diarist::finish`, the
//!   pass that labels the live lines when the recording stops), mapped to the voices of the meeting as the live lines were;
//!   a line whose live line the person moved to another voice, or whose voice has a confirmed name, keeps that voice. The
//!   microphone keeps the voice of its live line ("you", or someone else in the room). A line with no live line under it
//!   takes the nearest one of its channel.
//! - The live rules stay: a microphone line that repeats what the meeting said at that moment is its echo and goes, and a
//!   phrase of fewer than `SHORT_WORDS` words joins the next one of its speaker.
//! - Ids: a new line takes the id of the live line of its channel that it overlaps most, if no other took it, so most
//!   citations (the summary, the tasks, the marked lines) stay as they are; a new line under no free id gets a new one after
//!   the last. Each live id that goes points to the new line of its channel that overlaps it most, or to the nearest line
//!   (`Transcript::moved`), and the vault re-points what cites it.
//! - Safety (our rule, no source): a pass that heard nothing, or less than half the words of the live text, is taken for a
//!   failure and the live text stays.

use super::{words, ECHO_MIN_WORDS, ECHO_SHARE, ECHO_SLACK_MS, JOIN_GAP_MS, SHORT_WORDS, YOU};
use crate::meetings::vault::{Segment, Transcript};
use std::collections::{BTreeMap, HashSet};

/// A live line of the transcript, as the pass sees it.
#[derive(Clone, Debug)]
pub struct Live {
    pub id: u64,
    pub start_ms: u64,
    pub end_ms: u64,
    /// 0 is the microphone, 1 the meeting.
    pub channel: usize,
    /// The voice that it speaks as now (merges resolved).
    pub speaker: Option<String>,
    /// The person moved it to this voice, or the voice has a confirmed name: its voice stands.
    pub settled: bool,
    pub words: usize,
}

/// A line that the pass heard.
#[derive(Clone, Debug)]
pub struct Heard {
    pub channel: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// The voice of the meeting that the final diarization gives its time, when there is one.
    pub diarized: Option<String>,
}

fn overlap(a: (u64, u64), b: (u64, u64)) -> u64 {
    a.1.min(b.1).saturating_sub(a.0.max(b.0))
}

fn distance(a: (u64, u64), b: (u64, u64)) -> u64 {
    if a.1 < b.0 { b.0 - a.1 } else { a.0.saturating_sub(b.1) }
}

/// The live line of `channel` under a span: the one it overlaps most, else the nearest. Ties go to the lower id.
fn under(live: &[Live], channel: usize, span: (u64, u64)) -> Option<&Live> {
    let mine = || live.iter().filter(move |line| line.channel == channel);
    mine()
        .filter(|line| overlap(span, (line.start_ms, line.end_ms)) > 0)
        .max_by(|a, b| overlap(span, (a.start_ms, a.end_ms)).cmp(&overlap(span, (b.start_ms, b.end_ms))).then(b.id.cmp(&a.id)))
        .or_else(|| mine().min_by_key(|line| (distance(span, (line.start_ms, line.end_ms)), line.id)))
}

/// A line of the pass with its speaker, before its id.
struct Line {
    channel: usize,
    start_ms: u64,
    end_ms: u64,
    speaker: Option<String>,
    text: String,
}

/// The new transcript from what the pass heard (see the module). None keeps the live text.
pub fn realign(live: &[Live], heard: Vec<Heard>, model: Option<&str>) -> Option<Transcript> {
    let heard_words: usize = heard.iter().map(|line| words(&line.text).len()).sum();
    let live_words: usize = live.iter().map(|line| line.words).sum();
    if heard_words == 0 || heard_words * 2 < live_words {
        return None;
    }
    let mut heard = heard;
    heard.sort_by_key(|line| (line.start_ms, line.channel));
    // The speaker of each line.
    let mut lines: Vec<Line> = heard
        .into_iter()
        .filter(|line| !line.text.trim().is_empty())
        .map(|line| {
            let span = (line.start_ms, line.end_ms);
            let parent = under(live, line.channel, span);
            let speaker = match (line.channel, parent) {
                (0, Some(parent)) => parent.speaker.clone(),
                (0, None) => Some(YOU.to_owned()),
                (_, Some(parent)) if parent.settled => parent.speaker.clone(),
                (_, parent) => line.diarized.or_else(|| parent.and_then(|parent| parent.speaker.clone())),
            };
            Line { channel: line.channel, start_ms: line.start_ms, end_ms: line.end_ms, speaker, text: line.text.trim().to_owned() }
        })
        .collect();
    // The echo of the meeting in the microphone goes, as it does live (`Ledger::is_echo`).
    let said: Vec<(u64, u64, HashSet<String>)> = lines.iter().filter(|line| line.channel == 1).map(|line| (line.start_ms, line.end_ms, words(&line.text).into_iter().collect())).collect();
    lines.retain(|line| {
        let spoken = words(&line.text);
        line.channel == 1
            || spoken.len() < ECHO_MIN_WORDS
            || !said.iter().filter(|(start, end, _)| *start <= line.end_ms + ECHO_SLACK_MS && line.start_ms <= end + ECHO_SLACK_MS).any(|(_, _, words)| {
                spoken.iter().filter(|word| words.contains(*word)).count() as f32 >= ECHO_SHARE * spoken.len() as f32
            })
    });
    // A short phrase joins the next phrase of its speaker on its channel, as it does live (`Ledger::join`).
    let mut joined: Vec<Line> = Vec::new();
    let mut carry: [Option<Line>; 2] = [None, None];
    for line in lines {
        let at = line.channel.min(1);
        let line = match carry[at].take() {
            Some(short) if short.speaker == line.speaker && line.start_ms.saturating_sub(short.end_ms) <= JOIN_GAP_MS => {
                Line { start_ms: short.start_ms, text: format!("{} {}", short.text, line.text), ..line }
            }
            Some(short) => {
                joined.push(short);
                line
            }
            None => line,
        };
        if words(&line.text).len() < SHORT_WORDS {
            carry[at] = Some(line);
        } else {
            joined.push(line);
        }
    }
    joined.extend(carry.into_iter().flatten());
    joined.sort_by_key(|line| (line.start_ms, line.channel));
    // The ids: the live line under it that is free, else a new one.
    let mut next = live.iter().map(|line| line.id).max().unwrap_or(0);
    let mut used: HashSet<u64> = HashSet::new();
    let mut segments = Vec::with_capacity(joined.len());
    // The channel of each new line, as it was heard: a line of someone else in the room is still the microphone's.
    let mut channels = Vec::with_capacity(joined.len());
    for line in joined {
        let span = (line.start_ms, line.end_ms);
        let reuse = live
            .iter()
            .filter(|old| old.channel == line.channel && !used.contains(&old.id) && overlap(span, (old.start_ms, old.end_ms)) > 0)
            .max_by(|a, b| overlap(span, (a.start_ms, a.end_ms)).cmp(&overlap(span, (b.start_ms, b.end_ms))).then(b.id.cmp(&a.id)))
            .map(|old| old.id);
        let id = reuse.unwrap_or_else(|| {
            next += 1;
            next
        });
        used.insert(id);
        channels.push(line.channel);
        segments.push(Segment { id, start_ms: line.start_ms, end_ms: line.end_ms, speaker: line.speaker, text: line.text, tentative: false, model: model.map(str::to_owned) });
    }
    // Where each live id that went is cited from now on.
    let new: Vec<Live> = segments.iter().zip(&channels).map(|(segment, channel)| Live { id: segment.id, start_ms: segment.start_ms, end_ms: segment.end_ms, channel: *channel, speaker: None, settled: false, words: 0 }).collect();
    let mut moved = BTreeMap::new();
    for old in live.iter().filter(|old| !used.contains(&old.id)) {
        let span = (old.start_ms, old.end_ms);
        let to = under(&new, old.channel, span).or_else(|| new.iter().min_by_key(|line| (distance(span, (line.start_ms, line.end_ms)), line.id)));
        if let Some(to) = to {
            moved.insert(old.id, to.id);
        }
    }
    Some(Transcript { segments, moved })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(id: u64, channel: usize, span: (u64, u64), speaker: &str, settled: bool) -> Live {
        Live { id, start_ms: span.0, end_ms: span.1, channel, speaker: Some(speaker.to_owned()), settled, words: 4 }
    }

    fn heard(channel: usize, span: (u64, u64), text: &str, diarized: Option<&str>) -> Heard {
        Heard { channel, start_ms: span.0, end_ms: span.1, text: text.to_owned(), diarized: diarized.map(str::to_owned) }
    }

    #[test]
    fn new_lines_keep_the_ids_names_and_moves_of_the_live_lines_under_them() {
        let old = [
            live(1, 1, (0, 4000), "v1", false),
            // The person moved this line to Laura (v3): it stays Laura whatever the diarization says.
            live(2, 1, (4500, 9000), "v3", true),
            live(3, 0, (9500, 12_000), "you", false),
            live(4, 1, (12_500, 15_000), "v2", false),
        ];
        let pass = vec![
            heard(1, (100, 4100), "hola a todos, empezamos con el plan", Some("v1")),
            heard(1, (4600, 8900), "el lanzamiento es el quince de enero", Some("v2")),
            heard(0, (9600, 11_900), "perfecto lo anoto ahora mismo", None),
            heard(1, (12_600, 14_900), "reviso los precios mañana temprano", Some("v1")),
        ];
        let done = realign(&old, pass, Some("whisper")).expect("a pass");
        let lines: Vec<(u64, &str)> = done.segments.iter().map(|segment| (segment.id, segment.speaker.as_deref().unwrap())).collect();
        // Ids are the live ones; the moved line keeps Laura; an unsettled line takes the final diarization.
        assert_eq!(lines, vec![(1, "v1"), (2, "v3"), (3, "you"), (4, "v1")]);
        assert!(done.moved.is_empty());
        assert!(done.segments.iter().all(|segment| segment.model.as_deref() == Some("whisper") && !segment.tentative));
    }

    #[test]
    fn a_line_that_goes_is_cited_by_the_new_line_that_holds_its_words() {
        // Live: two short chunks of one turn. The pass hears the turn as one line.
        let old = [live(1, 1, (0, 3000), "v1", false), live(2, 1, (3200, 7000), "v1", false), live(3, 1, (20_000, 22_000), "v2", false)];
        let pass = vec![heard(1, (0, 7000), "buenos días a todos y gracias por venir hoy", Some("v1")), heard(1, (19_900, 22_000), "gracias a ti por la invitación", Some("v2")), heard(1, (30_000, 33_000), "una frase que el vivo perdió entera", Some("v2"))];
        let done = realign(&old, pass, None).unwrap();
        assert_eq!(done.segments.iter().map(|segment| segment.id).collect::<Vec<_>>(), vec![2, 3, 4]);
        assert_eq!(done.moved, BTreeMap::from([(1, 2)]));
    }

    #[test]
    fn echo_and_short_phrases_follow_the_live_rules() {
        let old = [live(1, 1, (0, 5000), "v1", false), live(2, 0, (6000, 8000), "you", false)];
        let pass = vec![
            heard(1, (0, 5000), "el precio final es de diez euros", Some("v1")),
            // The microphone caught the speakers: the same words at the same time.
            heard(0, (200, 4800), "el precio final es de diez euros", None),
            heard(0, (6000, 6400), "sí", None),
            heard(0, (6600, 8000), "me parece bien el precio", None),
        ];
        let done = realign(&old, pass, None).unwrap();
        let texts: Vec<&str> = done.segments.iter().map(|segment| segment.text.as_str()).collect();
        assert_eq!(texts, vec!["el precio final es de diez euros", "sí me parece bien el precio"]);
        assert_eq!(done.segments[1].speaker.as_deref(), Some("you"));
    }

    #[test]
    fn a_pass_that_lost_the_words_keeps_the_live_text() {
        let old: Vec<Live> = (1..=5).map(|id| live(id, 1, (id * 5000, id * 5000 + 4000), "v1", false)).collect();
        assert!(realign(&old, vec![], None).is_none());
        assert!(realign(&old, vec![heard(1, (5000, 9000), "solo esto", None)], None).is_none());
        assert!(realign(&[], vec![heard(1, (0, 1000), "algo nuevo que decir", None)], None).is_some(), "a meeting with no live text takes the pass");
    }

    #[test]
    fn a_dropped_microphone_line_moves_to_a_microphone_line_of_someone_else_in_the_room() {
        // Live: a guest in the room (v9) on the microphone, a short line after it, and the meeting later.
        let old = [live(1, 0, (0, 1000), "v9", true), live(2, 0, (1100, 1300), "v9", true), live(3, 1, (5000, 8000), "v1", false)];
        // The pass hears the guest's second line a little later, under no free id: it is new, and still the microphone's.
        let pass = vec![
            heard(0, (0, 1000), "la primera frase del invitado aquí", None),
            heard(0, (1350, 3000), "y la segunda frase del invitado también", None),
            heard(1, (5000, 8000), "una frase de la reunión sin más", Some("v1")),
        ];
        let done = realign(&old, pass, None).unwrap();
        let second = done.segments.iter().find(|segment| segment.text.contains("segunda")).unwrap();
        assert_eq!((second.id, second.speaker.as_deref()), (4, Some("v9")));
        // The microphone id that went points to the nearest microphone line, which is the guest's new one.
        assert_eq!(done.moved.get(&2), Some(&4));
    }
}
