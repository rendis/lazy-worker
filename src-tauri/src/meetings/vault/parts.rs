//! "Separar aquí" and "Unir con otra": one document becomes two, or two become one. Every line, picture, mark and voice
//! goes with its time. The new document is whole on disk before the old one changes, so a crash between the two steps
//! leaves something twice and never loses it.
//!
//! The summaries are the caller's: what they say was written for the document as it was.

use super::{container, id_of, meeting_of, records, repoint_markers, repoint_sources, Meta, PassRewrite, Pause, PictureInfo, Segment, Unlocked, Vault, Voiceprint, Voices, LIBRARY};
use crate::{meetings::{model::Task, transcribe::YOU}, platform::Code};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

/// The document still changes by itself: it records, or its end pass reads it again.
pub const STILL_WRITING: Code = "meetingStillWriting";
/// There is nothing on one of the two sides.
pub const NOTHING_THERE: Code = "meetingNothingToSplit";

/// The kinds that go with a time or a voice, which both operations write again. The vectors of search are made anew.
const TIMED: &[u8] = &[records::SEGMENT, records::FORMATTED, records::PICTURE, records::MARKS, records::MARKED, records::VOICES, records::VOICEPRINT, records::EMBEDDINGS];

/// What a document holds, read whole.
#[derive(Default)]
struct Content {
    segments: BTreeMap<u64, Segment>,
    formatted: BTreeMap<u64, records::Formatted>,
    pictures: BTreeMap<u64, (PictureInfo, Zeroizing<Vec<u8>>)>,
    marks: Vec<u64>,
    marked: Vec<u64>,
    voices: Voices,
    prints: BTreeMap<String, Voiceprint>,
    summary: Option<Value>,
    doc: Option<Value>,
    notes: String,
}

impl Content {
    fn read(unlocked: &Unlocked, meeting: u64) -> Result<Self, Code> {
        let mut content = Self::default();
        let kinds = [TIMED, &[records::SUMMARY, records::SUMMARY_DOC, records::NOTES]].concat();
        for (kind, _, data) in unlocked.container.read(meeting, &kinds)? {
            match kind {
                records::SEGMENT => {
                    // A line that cannot be read must stop the change: the rewrite would drop it.
                    let segment: Segment = records::decode(&data).ok_or(container::FAILED)?;
                    content.segments.insert(segment.id, segment);
                }
                records::FORMATTED => content.formatted.extend(records::decode::<records::Formatted>(&data).map(|line| (line.id, line))),
                records::PICTURE => {
                    let (info, bytes) = records::decode_picture(&data).ok_or(container::FAILED)?;
                    let bytes = Zeroizing::new(bytes.to_vec());
                    content.pictures.insert(info.id, (info, bytes));
                }
                records::MARKS => content.marks = records::decode(&data).unwrap_or_default(),
                records::MARKED => content.marked = records::decode(&data).unwrap_or_default(),
                records::VOICES => content.voices = records::decode(&data).ok_or(container::FAILED)?,
                records::VOICEPRINT => content.prints.extend(records::decode::<Voiceprint>(&data).map(|print| (print.id.clone(), print))),
                records::SUMMARY => content.summary = records::decode(&data),
                records::SUMMARY_DOC => content.doc = serde_json::from_slice(&data).ok(),
                records::NOTES => content.notes = String::from_utf8_lossy(&data).into_owned(),
                _ => {}
            }
        }
        Ok(content)
    }

    /// The records of the kinds in `TIMED`.
    fn records(&self) -> Vec<(u8, Vec<u8>)> {
        let mut out: Vec<(u8, Vec<u8>)> = Vec::new();
        out.extend(self.segments.values().map(|line| (records::SEGMENT, records::encode(line))));
        out.extend(self.formatted.values().map(|line| (records::FORMATTED, records::encode(line))));
        out.extend(self.pictures.values().map(|(info, bytes)| (records::PICTURE, records::encode_picture(info, bytes))));
        out.push((records::MARKS, records::encode(&self.marks)));
        out.push((records::MARKED, records::encode(&self.marked)));
        out.push((records::VOICES, records::encode(&self.voices)));
        // As they were read: a print of another model keeps saying so, and stays unread.
        out.extend(self.prints.values().map(|print| (records::VOICEPRINT, records::encode(print))));
        out
    }

    /// The voices that say something, as they speak now.
    fn speaking(&self) -> BTreeSet<String> {
        self.segments.values().filter_map(|line| line.speaker.as_deref()).map(|voice| self.voices.resolve(voice).to_owned()).collect()
    }

    fn end_ms(&self) -> u64 {
        let lines = self.segments.values().map(|line| line.end_ms);
        lines.chain(self.pictures.values().map(|(info, _)| info.at_ms)).max().unwrap_or(0)
    }

    /// Everything from `at` on, on a clock that starts there. What comes before stays.
    fn split_off(&mut self, at: u64) -> Self {
        let later: BTreeSet<u64> = self.segments.values().filter(|line| line.start_ms >= at).map(|line| line.id).collect();
        let mut tail = Self::default();
        for id in &later {
            let mut line = self.segments.remove(id).expect("the id came from here");
            line.start_ms -= at;
            line.end_ms = line.end_ms.saturating_sub(at);
            tail.segments.insert(*id, line);
            tail.formatted.extend(self.formatted.remove(id).map(|line| (*id, line)));
        }
        let pictures: Vec<u64> = self.pictures.values().filter(|(info, _)| info.at_ms >= at).map(|(info, _)| info.id).collect();
        for id in pictures {
            let (mut info, bytes) = self.pictures.remove(&id).expect("the id came from here");
            info.at_ms -= at;
            tail.pictures.insert(id, (info, bytes));
        }
        (tail.marks, self.marks) = self.marks.iter().partition(|mark| **mark >= at);
        tail.marks.iter_mut().for_each(|mark| *mark -= at);
        (tail.marked, self.marked) = self.marked.iter().partition(|line| later.contains(line));
        tail.voices = self.voices.clone();
        tail.prints = self.prints.clone();
        self.only_speaking();
        tail.only_speaking();
        tail
    }

    /// Lets go of the voices that say nothing here, so no name of someone who was not there stays.
    fn only_speaking(&mut self) {
        let speaking = self.speaking();
        let voices = &mut self.voices;
        // An alias stays while the voice it became does.
        let aliases: BTreeMap<String, String> = voices.merged.iter().filter(|(from, _)| speaking.contains(voices.resolve(from))).map(|(from, to)| (from.clone(), to.clone())).collect();
        let stays = |voice: &String| speaking.contains(voice) || aliases.contains_key(voice);
        voices.names.retain(|voice, _| stays(voice));
        voices.known.retain(|voice, _| stays(voice));
        voices.assigned.retain(|voice, _| stays(voice));
        voices.rejected.retain(|voice, _| stays(voice));
        voices.proposals.retain(|voice, _| stays(voice));
        self.prints.retain(|voice, _| stays(voice));
        voices.merged = aliases;
    }

    /// Takes the content of another document in, `later` milliseconds after the start of this one. Its lines, pictures and
    /// voices get ids of their own, except a voice with a name that this document has: that is the same person. It answers
    /// how the voices are called here.
    fn take_in(&mut self, other: Self, later: u64) -> (u64, BTreeMap<String, String>) {
        let first_line = self.segments.keys().max().map_or(0, |id| id + 1);
        let first_picture = self.pictures.keys().max().map_or(0, |id| id + 1);
        let names = |voices: &Voices| voices.names.iter().map(|(voice, name)| (name.trim().to_lowercase(), voices.resolve(voice).to_owned())).collect::<BTreeMap<_, _>>();
        let (here, there) = (names(&self.voices), &other.voices);
        let number = |voice: &str| voice.strip_prefix('v').and_then(|number| number.parse::<u64>().ok());
        let mine = self.all_voices();
        let mut next = mine.iter().filter_map(|voice| number(voice)).max().map_or(1, |number| number + 1);
        let mut called = BTreeMap::new();
        for voice in other.all_voices() {
            let same = there.names.get(there.resolve(&voice)).and_then(|name| here.get(&name.trim().to_lowercase()));
            let id = if voice == YOU {
                YOU.to_owned()
            } else if let Some(same) = same {
                same.clone()
            } else {
                next += 1;
                format!("v{}", next - 1)
            };
            called.insert(voice, id);
        }
        let call = |voice: &str| called.get(voice).cloned().unwrap_or_else(|| voice.to_owned());
        for mut line in other.segments.into_values() {
            line.id += first_line;
            line.start_ms += later;
            line.end_ms += later;
            line.speaker = line.speaker.as_deref().map(call);
            self.segments.insert(line.id, line);
        }
        for mut line in other.formatted.into_values() {
            line.id += first_line;
            self.formatted.insert(line.id, line);
        }
        for (mut info, bytes) in other.pictures.into_values() {
            info.id += first_picture;
            info.at_ms += later;
            self.pictures.insert(info.id, (info, bytes));
        }
        self.marks.extend(other.marks.into_iter().map(|mark| mark + later));
        self.marks.sort_unstable();
        self.marked.extend(other.marked.into_iter().map(|line| line + first_line));
        // What this document says of a voice stands; the other adds the voices that are new here.
        let voices = &mut self.voices;
        let theirs = other.voices;
        for (from, name) in theirs.names {
            voices.names.entry(call(&from)).or_insert(name);
        }
        for (from, id) in theirs.known {
            if !mine.contains(&call(&from)) {
                voices.known.insert(call(&from), id);
            }
        }
        for (from, id) in theirs.assigned {
            voices.assigned.entry(call(&from)).or_insert(id);
        }
        for (from, names) in theirs.rejected {
            voices.rejected.entry(call(&from)).or_insert(names);
        }
        for (from, proposal) in theirs.proposals {
            voices.proposals.entry(call(&from)).or_insert(proposal);
        }
        for (from, to) in theirs.merged {
            let (from, to) = (call(&from), call(&to));
            if from != to {
                voices.merged.entry(from).or_insert(to);
            }
        }
        for (from, print) in other.prints {
            let id = call(&from);
            self.prints.entry(id.clone()).or_insert(Voiceprint { id, ..print });
        }
        (first_line, called)
    }

    fn all_voices(&self) -> BTreeSet<String> {
        let voices = &self.voices;
        let said = self.segments.values().filter_map(|line| line.speaker.clone());
        said.chain(voices.names.keys().cloned())
            .chain(voices.merged.iter().flat_map(|(from, to)| [from.clone(), to.clone()]))
            .chain(voices.proposals.keys().cloned())
            .chain(voices.rejected.keys().cloned())
            .chain(voices.assigned.keys().cloned())
            .chain(self.prints.keys().cloned())
            .collect()
    }

    /// The names of the people who speak here, as the library lists them.
    fn people(&self, listed: &[String]) -> Vec<String> {
        let names: BTreeSet<String> = self.voices.names.values().map(|name| name.trim().to_lowercase()).collect();
        listed.iter().filter(|person| names.contains(&person.trim().to_lowercase())).cloned().collect()
    }
}

/// The pauses that stay once something was said in some of them.
fn still_paused(pauses: Vec<Pause>, said: &Pause) -> Vec<Pause> {
    let sides = pauses.into_iter().flat_map(|pause| {
        if pause.end_ms <= said.start_ms || said.end_ms <= pause.start_ms {
            return vec![pause];
        }
        vec![Pause { start_ms: pause.start_ms, end_ms: said.start_ms }, Pause { start_ms: said.end_ms, end_ms: pause.end_ms }]
    });
    sides.filter(|pause| pause.end_ms > pause.start_ms).collect()
}

/// The recorded time before `at`, in seconds.
fn recorded_before(at: u64, pauses: &[Pause]) -> u64 {
    let paused: u64 = pauses.iter().map(|pause| pause.end_ms.min(at).saturating_sub(pause.start_ms.min(at))).sum();
    at.saturating_sub(paused) / 1000
}

fn settled(unlocked: &Unlocked, meeting: u64) -> Result<Meta, Code> {
    let meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?;
    if meta.transcribing || meta.improving {
        return Err(STILL_WRITING);
    }
    if meta.summary_only {
        return Err(NOTHING_THERE);
    }
    Ok(meta.clone())
}

impl Vault {
    /// Makes a second document of what comes from the line `segment` on, and answers its id. The first one keeps its
    /// title, its notes and its summary, whose sources keep only the lines that stay.
    pub fn split(&self, id: &str, segment: u64) -> Result<String, Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let mut meta = settled(unlocked, meeting)?;
            let mut content = Content::read(unlocked, meeting)?;
            let at = content.segments.get(&segment).ok_or(crate::meetings::NOT_FOUND)?.start_ms;
            let tail = content.split_off(at);
            if content.segments.is_empty() || tail.segments.is_empty() {
                return Err(NOTHING_THERE);
            }
            let (after, before): (Vec<_>, Vec<_>) = meta.losses.iter().copied().partition(|loss| loss.start_ms >= at);
            let (pauses_after, pauses_before): (Vec<_>, Vec<_>) = meta.pauses.iter().copied().partition(|pause| pause.end_ms > at);
            let seconds = recorded_before(at, &meta.pauses).min(meta.seconds);
            let started_at = meta.started_at + at / 1000;
            let second = Meta {
                title: crate::meetings::title_at(meta.app.as_deref(), started_at),
                title_auto: true,
                started_at,
                seconds: meta.seconds - seconds,
                app: meta.app.clone(),
                folder: meta.folder.clone(),
                placed_by_hand: meta.placed_by_hand,
                people: tail.people(&meta.people),
                losses: after.into_iter().map(|loss| crate::meetings::capture::losses::Loss { start_ms: loss.start_ms - at, end_ms: loss.end_ms.saturating_sub(at), ..loss }).collect(),
                // A pause just before the line belongs to neither.
                pauses: pauses_after.into_iter().filter(|pause| pause.start_ms > at).map(|pause| Pause { start_ms: pause.start_ms - at, end_ms: pause.end_ms - at }).collect(),
                ..Meta::default()
            };
            let made = self.create_in(unlocked, second)?;
            for (kind, data) in tail.records() {
                unlocked.container.append(made, kind, &data)?;
            }

            let kept: std::collections::HashSet<u64> = content.segments.keys().copied().collect();
            let follow = |id: u64| kept.contains(&id).then_some(id);
            let (mut drop, mut add) = (TIMED.to_vec(), content.records());
            if let Some(mut summary) = content.summary.take() {
                repoint_sources(&mut summary, &follow);
                drop.push(records::SUMMARY);
                add.push((records::SUMMARY, records::encode(&summary)));
            }
            if let Some(mut doc) = content.doc.take() {
                repoint_markers(&mut doc, &follow);
                drop.push(records::SUMMARY_DOC);
                add.push((records::SUMMARY_DOC, doc.to_string().into_bytes()));
            }
            for task in &mut meta.tasks {
                task.sources.retain(|line| kept.contains(line));
            }
            meta.seconds = seconds;
            meta.losses = before;
            // The wait between the two is in neither: a pause stays while something was said after it.
            let last = content.segments.values().map(|line| line.start_ms).max().unwrap_or(0);
            meta.pauses = pauses_before.into_iter().filter(|pause| pause.start_ms < last).collect();
            // Someone who only speaks in the new document goes with it.
            let (here, there) = (content.people(&meta.people), tail.people(&meta.people));
            meta.people.retain(|person| here.contains(person) || !there.contains(person));
            drop.push(records::META);
            add.push((records::META, records::encode(&meta)));
            unlocked.container.rewrite_in_place(records::REPLACED, container::Replace { meeting, drop, add })?;
            unlocked.index.insert(meeting, meta);
            self.rewritten(meeting, kept);

            // A voice that only speaks in the new document was learned there.
            let (here, there) = (content.speaking(), tail.speaking());
            let gone: BTreeMap<String, String> = there.difference(&here).map(|voice| (voice.clone(), voice.clone())).collect();
            self.move_samples(unlocked, id, &id_of(made), &gone)?;
            Ok(id_of(made))
        })
    }

    /// Puts the document `other` into `id` at the time it happened, and deletes it. The title, the folder and the summary
    /// stay the ones of `id`; the notes and the items of both stay. `kept` is text to add to the notes, for a summary that
    /// nothing will write again.
    pub fn join(&self, id: &str, other: &str, kept: Option<&str>) -> Result<(), Code> {
        let (meeting, second) = (meeting_of(id)?, meeting_of(other)?);
        if meeting == second {
            return Err("badRequest");
        }
        self.with(|unlocked| {
            let (mut meta, theirs) = (settled(unlocked, meeting)?, settled(unlocked, second)?);
            // Before anything changes: the delete at the end must be able to finish.
            self.recovery_to_keep()?;
            let mut content = Content::read(unlocked, meeting)?;
            let mut added = Content::read(unlocked, second)?;
            let other_first = theirs.started_at < meta.started_at;
            let gap = meta.started_at.abs_diff(theirs.started_at) * 1000;
            let (early, late) = if other_first { (&added, &content) } else { (&content, &added) };
            let (early_end, late_end) = (early.end_ms(), late.end_ms());
            // A call that was answered while the other waited fits in its pause; otherwise it goes after everything.
            let free = early.segments.values().all(|line| line.end_ms <= gap || line.start_ms >= gap + late_end);
            let later = if free { gap } else { early_end.max(gap) };
            let (shift, their_shift) = if other_first { (later, 0) } else { (0, later) };
            if shift > 0 {
                content.move_by(shift);
            }
            let notes = std::mem::take(&mut added.notes);
            let their_tasks = theirs.tasks.clone();
            let (first_line, called) = content.take_in(added, their_shift);

            let moved = |pause: &Pause, by: u64| Pause { start_ms: pause.start_ms + by, end_ms: pause.end_ms + by };
            let mut pauses: Vec<Pause> = meta.pauses.iter().map(|pause| moved(pause, shift)).chain(theirs.pauses.iter().map(|pause| moved(pause, their_shift))).collect();
            if early_end < later {
                pauses.push(Pause { start_ms: early_end, end_ms: later });
            }
            pauses = still_paused(pauses, &Pause { start_ms: later, end_ms: later + late_end });
            // The pauses inside the later one were cut with the rest: they are its own.
            let own = if other_first { &meta.pauses } else { &theirs.pauses };
            pauses.extend(own.iter().map(|pause| moved(pause, later)));
            pauses.sort_unstable_by_key(|pause| pause.start_ms);
            pauses.dedup();
            let span = |loss: &crate::meetings::capture::losses::Loss, by: u64| crate::meetings::capture::losses::Loss { start_ms: loss.start_ms + by, end_ms: loss.end_ms + by, ..*loss };
            meta.losses = meta.losses.iter().map(|loss| span(loss, shift)).chain(theirs.losses.iter().map(|loss| span(loss, their_shift))).collect();
            meta.pauses = pauses;
            meta.started_at = meta.started_at.min(theirs.started_at);
            meta.seconds += theirs.seconds;
            meta.favorite |= theirs.favorite;
            meta.app = meta.app.or(theirs.app);
            for (mine, more) in [(&mut meta.tags, theirs.tags), (&mut meta.people, theirs.people)] {
                for entry in more {
                    if !mine.iter().any(|known| known.eq_ignore_ascii_case(&entry)) {
                        mine.push(entry);
                    }
                }
            }
            meta.tasks_edited |= theirs.tasks_edited;
            meta.tasks.extend(their_tasks.into_iter().map(|task| Task {
                sources: task.sources.iter().map(|line| line + first_line).collect(),
                owner_voice: task.owner_voice.map(|voice| called.get(&voice).cloned().unwrap_or(voice)),
                ..task
            }));
            let text: Vec<&str> = [content.notes.as_str(), notes.as_str(), kept.unwrap_or_default()].into_iter().map(str::trim).filter(|text| !text.is_empty()).collect();
            let text = text.join("\n\n");

            let (mut drop, mut add) = (TIMED.to_vec(), content.records());
            drop.extend([records::META, records::NOTES]);
            add.push((records::META, records::encode(&meta)));
            add.push((records::NOTES, text.into_bytes()));
            unlocked.container.rewrite_in_place(records::REPLACED, container::Replace { meeting, drop, add })?;
            unlocked.index.insert(meeting, meta);
            self.rewritten(meeting, content.segments.keys().copied().collect());
            self.move_samples(unlocked, other, id, &called)
        })?;
        self.delete(other)
    }

    /// The lines of a document were written again and none of them moved to another id.
    fn rewritten(&self, meeting: u64, kept: std::collections::HashSet<u64>) {
        let mut rewrites = self.rewrites.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let rewrite = rewrites.entry(meeting).or_default();
        *rewrite = PassRewrite { count: rewrite.count + 1, kept, moved: BTreeMap::new() };
    }

    /// The saved voices say where each was heard, so a correction can take it back: these voices are in another document now.
    fn move_samples(&self, unlocked: &mut Unlocked, from: &str, to: &str, called: &BTreeMap<String, String>) -> Result<(), Code> {
        for mut print in super::newest_voices(unlocked.container.read(LIBRARY, &[records::VOICEPRINT])?) {
            let mut moved = false;
            for sample in print.samples.iter_mut().filter(|sample| sample.meeting == from) {
                if let Some(voice) = called.get(&sample.voice) {
                    sample.meeting = to.to_owned();
                    sample.voice = voice.clone();
                    moved = true;
                }
            }
            if moved {
                unlocked.container.append(LIBRARY, records::VOICEPRINT, &super::encode_voice(&print))?;
            }
        }
        Ok(())
    }
}

impl Content {
    /// The whole document starts `by` milliseconds later.
    fn move_by(&mut self, by: u64) {
        for line in self.segments.values_mut() {
            line.start_ms += by;
            line.end_ms += by;
        }
        self.pictures.values_mut().for_each(|(info, _)| info.at_ms += by);
        self.marks.iter_mut().for_each(|mark| *mark += by);
    }
}
