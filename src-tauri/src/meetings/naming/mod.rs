//! Naming voices (stage S7): from the anonymous voices of a meeting (`v1`, `v2`, ...) to the people they are.
//!
//! ```text
//! meeting window --name read at turns--> sightings --+
//! transcript (voice of each phrase) ----------------+--> votes (`vote`) --> a proposal for the person
//! person: Sí / No / Otro nombre ---------------------> names, rejected names, merged voices (vault, `Voices`)
//! voiceprints of earlier meetings -------------------> a name for a voice that sounds like a known one
//! ```
//!
//! - A proposal is only a question: nothing is named without the person's yes (`name`). A no stops that name for that
//!   voice (`reject`). Two voices given one name become one (`merge`): the phrases of the second are written again with
//!   the first, and the voice that is still being heard speaks as the first from then on (`alias`).
//! - A named voice is learned: its voiceprint goes to the known voices of the library under that name, and a later
//!   voice that sounds like it gets the name by itself (`voice_heard`). The numbers never leave the device, and no
//!   request answers them.
//! - The names go to the people of the meeting, to the lines that the summary engine reads, and to the owner of the
//!   pending items. The text of a name is content: it reaches no log, title or notification.

pub mod vote;

use super::{
    transcribe::{self, YOU},
    vault::{random_id, Meeting, Proposal, Segment, Vault, Voiceprint, Voices, VoicesView},
};
use crate::platform::Code;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex},
};
use vote::{Sighting, Turn};

/// How alike a voice and a known voice must be. Stricter than the match inside one meeting (0.5): a wrong name is worse
/// than no name, and the person can name the voice at any time.
pub const KNOWN_MATCH: f32 = 0.6;
/// The known voice must beat the second best by this much.
pub const KNOWN_MARGIN: f32 = 0.05;
/// A voice is measured against the known voices only after it spoke this long, so a short sound does not name it.
pub const KNOWN_AFTER_MS: u64 = 6_000;
/// A voice with this many phrases and no name waits for the person.
pub const WORTH_NAMING: usize = 3;
/// The longest name.
pub const NAME_MAX: usize = 60;

pub const BAD_NAME: Code = "badRequest";

/// What the views hear while a meeting runs.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    Voices { meeting: String, voices: VoicesView },
}

type Events = Arc<dyn Fn(Event) + Send + Sync>;

/// A known voice as the settings list it: its name, and nothing of how it sounds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownVoice {
    pub id: String,
    pub name: String,
}

/// A selection never trusts a name or a voiceprint from the webview.
#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Target {
    #[serde(rename = "self")]
    Owner {},
    Known { id: String },
}

enum Identity {
    Owner,
    Named { name: String, selected: Option<String>, unique: bool },
}

#[derive(Default)]
struct Live {
    sightings: Vec<Sighting>,
    /// The program whose window the sightings came from.
    program: String,
    turns: BTreeMap<u64, Turn>,
    voices: Option<Voices>,
    known: Option<Vec<Voiceprint>>,
}

pub struct Naming {
    vault: Arc<Vault>,
    live: Mutex<HashMap<String, Live>>,
    events: Mutex<Events>,
}

fn clean(name: &str) -> Result<String, Code> {
    if name.chars().any(char::is_control) {
        return Err(BAD_NAME);
    }
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > NAME_MAX {
        return Err(BAD_NAME);
    }
    Ok(name)
}

/// A window can show a shortened label. A deliberate merge requires the whole name,
/// including initials, suffixes or numbers the person used to distinguish two people.
fn same_person(a: &str, b: &str) -> bool {
    use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};
    let key = |name: &str| name.to_lowercase().nfd().filter(|c| !is_combining_mark(*c)).collect::<String>();
    key(a) == key(b)
}

fn normalized(embedding: &[f32]) -> Option<Vec<f32>> {
    let length = embedding.iter().map(|x| x * x).sum::<f32>().sqrt();
    (length > 1e-6 && embedding.iter().all(|x| x.is_finite())).then(|| embedding.iter().map(|x| x / length).collect())
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// The voices of a meeting that have something to say and no name: the count that the library shows.
fn unnamed(voices: &Voices, segments: &[Segment]) -> u32 {
    let mut said: BTreeMap<&str, usize> = BTreeMap::new();
    for segment in segments {
        if let Some(voice) = segment.speaker.as_deref().filter(|voice| *voice != YOU) {
            let resolved = voices.resolve(voice);
            if resolved != YOU {
                *said.entry(resolved).or_default() += 1;
            }
        }
    }
    said.into_iter().filter(|(voice, count)| *count >= WORTH_NAMING && !voices.names.contains_key(*voice)).count() as u32
}

impl Naming {
    pub fn new(vault: Arc<Vault>) -> Arc<Self> {
        Arc::new(Self { vault, live: Mutex::default(), events: Mutex::new(Arc::new(|_| {})) })
    }

    pub fn set_events(&self, events: Events) {
        *self.events.lock().unwrap() = events;
    }

    fn emit(&self, meeting: &str, voices: &Voices) {
        let events = self.events.lock().unwrap().clone();
        events(Event::Voices { meeting: meeting.to_owned(), voices: voices.view() });
    }

    /// The live state of a meeting, with the voices as the vault has them. A locked vault leaves the state empty.
    fn live<T>(&self, meeting: &str, work: impl FnOnce(&mut Live) -> T) -> T {
        let mut all = self.live.lock().unwrap();
        let live = all.entry(meeting.to_owned()).or_default();
        if live.voices.is_none() {
            live.voices = self.vault.voices(meeting).ok();
        }
        work(live)
    }

    /// Writes the voices, and the people and the count of the meeting that follow them.
    fn save(&self, meeting: &str, voices: &Voices, segments: Option<&[Segment]>, replaced: Option<&str>) -> Result<(), Code> {
        self.vault.put_voices(meeting, voices)?;
        if let Some(segments) = segments {
            let count = unnamed(voices, segments);
            self.vault.edit_meta(meeting, |meta| {
                // Keep manually added participants and the names of any other speakers.
                if let Some(old) = replaced.filter(|old| !voices.names.values().any(|name| name == old)) {
                    meta.people.retain(|person| person != old);
                }
                meta.unnamed = count;
                meta.waiting = count > 0;
                for (voice, name) in &voices.names {
                    let present = meta.people.iter().any(|known| {
                        if voices.confirmed(voice) { same_person(known, name) } else { vote::same(known, name) }
                    });
                    if !present {
                        meta.people.push(name.clone());
                    }
                }
            })?;
        }
        self.emit(meeting, voices);
        Ok(())
    }

    // ---- while the meeting runs ----

    /// The name that the window of `program` (`zoom`, `meet` or `teams`) showed at a moment of the meeting.
    pub fn sighted(&self, meeting: &str, at_ms: u64, name: &str, program: &str) {
        self.live(meeting, |live| {
            live.program = program.to_owned();
            if live.sightings.len() < vote::MAX_SIGHTINGS {
                live.sightings.push(Sighting { at_ms, name: name.to_owned() });
            }
        });
        self.refresh(meeting);
    }

    /// The transcript: the voice of each phrase is what the sightings are counted against.
    pub fn heard(&self, event: &transcribe::Event) {
        match event {
            transcribe::Event::Segments { meeting, segments } => {
                self.live(meeting, |live| {
                    for segment in segments {
                        match segment.speaker.as_deref() {
                            Some(voice) if voice != YOU => {
                                live.turns.insert(segment.id, Turn { start_ms: segment.start_ms, end_ms: segment.end_ms, voice: voice.to_owned() });
                            }
                            _ => {
                                live.turns.remove(&segment.id);
                            }
                        }
                    }
                });
                self.refresh(meeting);
            }
            // The end-of-meeting pass gave every line again: the voices count on the new lines.
            transcribe::Event::Replaced { meeting, segments } => {
                self.live(meeting, |live| {
                    live.turns.clear();
                    for segment in segments {
                        if let Some(voice) = segment.speaker.as_deref().filter(|voice| *voice != YOU) {
                            live.turns.insert(segment.id, Turn { start_ms: segment.start_ms, end_ms: segment.end_ms, voice: voice.to_owned() });
                        }
                    }
                });
            }
            transcribe::Event::State { meeting, state: "done" | "incomplete" } => self.finish(meeting),
            // Provisional text is for the views only: it is never counted, kept or summarized.
            transcribe::Event::State { .. } | transcribe::Event::Partial { .. } => {}
        }
    }

    /// Counts the votes again, and writes and announces the proposals when they changed.
    fn refresh(&self, meeting: &str) {
        let changed = self.live(meeting, |live| {
            // A meeting that was read no more (it ended) keeps the proposals that it ended with.
            if live.sightings.is_empty() {
                return None;
            }
            let voices = live.voices.as_mut()?;
            let turns: Vec<Turn> = live.turns.values().map(|turn| Turn { voice: voices.resolve(&turn.voice).to_owned(), ..turn.clone() }).collect();
            let mut proposals: BTreeMap<String, Proposal> = BTreeMap::new();
            for (voice, tally) in vote::tally(&live.sightings, &turns) {
                if voice == YOU || voices.names.contains_key(&voice) {
                    continue;
                }
                let rejected: BTreeSet<String> = voices.rejected.get(&voice).into_iter().flatten().cloned().collect();
                if let Some(proposal) = vote::propose(&tally, &rejected) {
                    proposals.insert(voice, Proposal { program: live.program.clone(), ..proposal });
                }
            }
            (proposals != voices.proposals).then(|| {
                voices.proposals = proposals;
                voices.clone()
            })
        });
        if let Some(voices) = changed {
            let _ = self.save(meeting, &voices, None, None);
        }
    }

    /// The live clusterer uses only ids. Include old aliases so an explicit merge survives fresh audio.
    pub fn confirmed(&self, meeting: &str) -> std::collections::HashSet<String> {
        self.live(meeting, |live| {
            let Some(voices) = &live.voices else { return Default::default() };
            voices.names.keys().chain(voices.merged.keys()).filter(|voice| voices.confirmed(voice)).cloned().collect()
        })
    }

    /// The voice that a new phrase belongs to: a voice that was merged into another speaks as that one.
    pub fn alias(&self, meeting: &str, voice: &str) -> String {
        self.live(meeting, |live| live.voices.as_ref().map_or(voice, |voices| voices.resolve(voice)).to_owned())
    }

    /// A voice that the meeting still hears, measured now. When it sounds like a known voice, it takes that name.
    pub fn voice_heard(&self, meeting: &str, voice: &str, embedding: &[f32], speech_ms: u64) {
        if voice == YOU || speech_ms < KNOWN_AFTER_MS {
            return;
        }
        let Some(heard) = normalized(embedding) else { return };
        let named = self.live(meeting, |live| {
            if live.known.is_none() {
                live.known = Some(self.vault.voiceprints(None).unwrap_or_default());
            }
            let known = live.known.clone().unwrap_or_default();
            let voices = live.voices.as_mut()?;
            if voices.names.contains_key(voice) || voices.merged.contains_key(voice) {
                return None;
            }
            let mut scored: Vec<(f32, &Voiceprint)> = known.iter().filter_map(|print| Some((cosine(&heard, &normalized(&print.embedding)?), print))).collect();
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
            let (best, print) = *scored.first()?;
            let second = scored.get(1).map_or(0.0, |next| next.0);
            if best < KNOWN_MATCH || best - second < KNOWN_MARGIN {
                return None;
            }
            let name = print.name.clone()?;
            voices.names.insert(voice.to_owned(), name);
            voices.known.insert(voice.to_owned(), print.id.clone());
            voices.proposals.remove(voice);
            Some(voices.clone())
        });
        if let Some(voices) = named {
            let _ = self.save(meeting, &voices, None, None);
        }
    }

    /// Whether some voice with something to say still has no name, so reading the window is still worth its cost.
    pub fn wants_names(&self, meeting: &str) -> bool {
        self.live(meeting, |live| {
            let Some(voices) = live.voices.as_ref() else { return true };
            let mut said: BTreeMap<&str, usize> = BTreeMap::new();
            for turn in live.turns.values() {
                let voice = voices.resolve(&turn.voice);
                if voice != YOU {
                    *said.entry(voice).or_default() += 1;
                }
            }
            said.is_empty() || said.iter().any(|(voice, count)| *count < WORTH_NAMING || !voices.names.contains_key(*voice))
        })
    }

    /// The meeting ended and its last phrase was written: the proposals are final, and the voiceprints that the person
    /// named are learned again from their final averages.
    pub fn finish(&self, meeting: &str) {
        self.refresh(meeting);
        let Ok(read) = self.vault.read(meeting) else { return };
        let voices = self.live(meeting, |live| live.voices.clone().unwrap_or_default());
        let _ = self.save(meeting, &voices, Some(&read.segments), None);
        let named: Vec<(String, String)> = voices.names.iter().filter(|(voice, _)| !voices.known.contains_key(*voice)).map(|(voice, name)| (voice.clone(), name.clone())).collect();
        for (voice, name) in named {
            let _ = self.learn(meeting, &voices, &voice, &name);
        }
        self.live.lock().unwrap().remove(meeting);
    }

    // ---- the person ----

    fn read(&self, meeting: &str) -> Result<Meeting, Code> {
        self.vault.read(meeting)
    }

    /// The person gave a voice this name: "Sí, es Laura" or "Otro nombre". A name that another voice has makes the two
    /// one voice. The voiceprint is learned under the name.
    pub fn name(&self, meeting: &str, voice: &str, name: &str) -> Result<VoicesView, Code> {
        self.identify(meeting, voice, Identity::Named { name: clean(name)?, selected: None, unique: true })
    }

    pub fn assign(&self, meeting: &str, voice: &str, target: Target) -> Result<VoicesView, Code> {
        let identity = match target {
            Target::Owner {} => Identity::Owner,
            Target::Known { id } => {
                // Known voices use the vault's random 16-digit hexadecimal ids.
                if id.len() != 16 || !id.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) {
                    return Err(BAD_NAME);
                }
                let known = self.known()?;
                let person = known.iter().find(|person| person.id == id).ok_or(crate::meetings::NOT_FOUND)?;
                let unique = !known.iter().any(|other| other.id != id && same_person(&other.name, &person.name));
                Identity::Named { name: person.name.clone(), selected: Some(id), unique }
            }
        };
        self.identify(meeting, voice, identity)
    }

    fn identify(&self, meeting: &str, source: &str, identity: Identity) -> Result<VoicesView, Code> {
        let read = self.read(meeting)?;
        let (voices, merged, target, replaced) = self.live(meeting, |live| {
            let voices = live.voices.get_or_insert_with(Voices::default);
            let voice = voices.resolve(source).to_owned();
            if voice == YOU || !read.segments.iter().any(|line| line.speaker.as_deref() == Some(&voice)) {
                return Err(crate::meetings::NOT_FOUND);
            }
            let replaced = voices.names.get(&voice).cloned();
            let target = match identity {
                Identity::Owner => YOU.to_owned(),
                Identity::Named { name, selected, unique } => {
                    // A merge must match the visible name even if a library entry was renamed.
                    // A typed name may only join a single confirmed speaker.
                    let mut candidates = voices.names.iter().filter(|(other, label)| {
                        if **other == voice || !voices.confirmed(other) || !same_person(label, &name) {
                            return false;
                        }
                        match (&selected, voices.assigned.get(*other)) {
                            (Some(id), Some(other_id)) => id == other_id,
                            _ => unique,
                        }
                    });
                    let other = candidates.next().map(|(id, _)| id.clone()).filter(|_| candidates.next().is_none());
                    let target = other.clone().unwrap_or_else(|| voice.clone());
                    if let Some(id) = selected {
                        voices.assigned.insert(target.clone(), id);
                        voices.names.insert(target.clone(), name);
                    } else if other.is_none() {
                        // Accepting an automatic match keeps its exact library identity.
                        if replaced.as_deref().is_some_and(|old| same_person(old, &name)) {
                            if let Some(id) = voices.known.get(&target) {
                                voices.assigned.insert(target.clone(), id.clone());
                            }
                        } else {
                            voices.assigned.remove(&target);
                        }
                        voices.names.insert(target.clone(), name);
                    }
                    voices.known.remove(&target);
                    voices.proposals.remove(&target);
                    target
                }
            };
            if voice != target {
                voices.merged.insert(voice.clone(), target.clone());
                for to in voices.merged.values_mut().filter(|to| **to == voice) {
                    *to = target.clone();
                }
                voices.names.remove(&voice);
                voices.known.remove(&voice);
                voices.assigned.remove(&voice);
                voices.proposals.remove(&voice);
                for turn in live.turns.values_mut() {
                    turn.voice = voices.resolve(&turn.voice).to_owned();
                }
            }
            Ok((voices.clone(), voice != target, target, replaced))
        })?;
        if merged {
            // Under the vault lock, from the newest lines, changing only the speaker: a line that the end pass rewrote or
            // dropped since `read` keeps its new words, or stays gone.
            self.vault.move_speakers(meeting, |segment| {
                segment.speaker.as_deref().filter(|speaker| voices.resolve(speaker) == target && *speaker != target).map(|_| target.clone())
            })?;
        }
        let fresh = self.read(meeting)?;
        self.save(meeting, &voices, Some(&fresh.segments), replaced.as_deref())?;
        if let Some(name) = voices.names.get(&target) {
            self.learn(meeting, &voices, &target, name)?;
        }
        Ok(voices.view())
    }

    /// "No": the window's name stops being proposed for this voice.
    pub fn reject(&self, meeting: &str, voice: &str) -> Result<VoicesView, Code> {
        self.read(meeting)?;
        let voices = self.live(meeting, |live| {
            let voices = live.voices.get_or_insert_with(Voices::default);
            if let Some(proposal) = voices.proposals.remove(voice) {
                voices.rejected.entry(voice.to_owned()).or_default().push(vote::key(&proposal.name));
            }
            voices.clone()
        });
        self.refresh(meeting);
        let voices = self.live(meeting, |live| live.voices.clone().unwrap_or(voices));
        self.save(meeting, &voices, None, None)?;
        Ok(voices.view())
    }

    /// Learns the voice of a named person: its voiceprint (with the ones that were merged into it) goes to the known
    /// voices under the name, averaged with what was known of that name.
    fn learn(&self, meeting: &str, voices: &Voices, voice: &str, name: &str) -> Result<(), Code> {
        let prints = self.vault.voiceprints(Some(meeting))?;
        let variants: Vec<_> = prints.iter()
            .filter(|print| voices.resolve(&print.id) == voice)
            .filter_map(|print| normalized(&print.embedding))
            .collect();
        let Some(mut sum) = variants.first().cloned() else { return Ok(()) };
        for next in variants.iter().skip(1) {
            if sum.len() == next.len() {
                sum.iter_mut().zip(next).for_each(|(a, b)| *a += b);
            }
        }
        let Some(embedding) = normalized(&sum) else { return Ok(()) };
        let known = self.vault.voiceprints(None)?;
        let existing = if let Some(id) = voices.assigned.get(voice) {
            // A rename or deletion while recording must not get undone by final learning.
            let Some(print) = known.into_iter().find(|print| print.id == *id) else { return Ok(()) };
            Some(print)
        } else {
            let mut matches = known.into_iter().filter(|print| print.name.as_deref().is_some_and(|known| same_person(known, name)));
            let first = matches.next();
            if matches.next().is_some() {
                return Ok(());
            }
            first
        };
        let name = existing.as_ref().and_then(|print| print.name.as_deref()).unwrap_or(name).to_owned();
        let print = match existing {
            // Confirming a name learns the first variant before the user can merge the second.
            // A one-variant mean already in this group must not vote again as historical evidence.
            Some(print) if print.embedding.len() == embedding.len()
                && !variants.iter().any(|variant| normalized(variant).as_ref() == Some(&print.embedding)) => {
                let before = normalized(&print.embedding).unwrap_or_else(|| embedding.clone());
                let merged: Vec<f32> = before.iter().zip(&embedding).map(|(a, b)| a + b).collect();
                Voiceprint { embedding: normalized(&merged).unwrap_or(embedding), name: Some(name.to_owned()), ..print }
            }
            Some(print) => Voiceprint { embedding, name: Some(name.to_owned()), ..print },
            None => Voiceprint { id: random_id(), name: Some(name.to_owned()), embedding },
        };
        self.vault.put_voiceprint(None, &print)?;
        self.live.lock().unwrap().values_mut().for_each(|live| live.known = None);
        Ok(())
    }

    // ---- the known voices ----

    pub fn known(&self) -> Result<Vec<KnownVoice>, Code> {
        let mut voices: Vec<KnownVoice> = self.vault.voiceprints(None)?.into_iter().filter_map(|print| Some(KnownVoice { id: print.id, name: print.name? })).collect();
        voices.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
        Ok(voices)
    }

    pub fn rename_known(&self, id: &str, name: &str) -> Result<(), Code> {
        let name = clean(name)?;
        let print = self.vault.voiceprints(None)?.into_iter().find(|print| print.id == id).ok_or(crate::meetings::NOT_FOUND)?;
        self.vault.put_voiceprint(None, &Voiceprint { name: Some(name), ..print })?;
        self.live.lock().unwrap().values_mut().for_each(|live| live.known = None);
        Ok(())
    }

    pub fn delete_known(&self, id: &str) -> Result<(), Code> {
        self.vault.delete_known_voice(id)?;
        self.live.lock().unwrap().values_mut().for_each(|live| live.known = None);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
