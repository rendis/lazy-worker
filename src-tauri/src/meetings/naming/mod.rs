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
//! - A named voice is learned: how it sounded goes to the known voices of the library under that name, and a later voice
//!   that sounds like it gets the name by itself (`voices_heard`, `known`), to confirm. Those names are decided again for
//!   the whole meeting each time its voices are measured, so an early guess never stays. A correction takes back what was
//!   learned from the voice. The numbers never leave the device, and no request answers them.
//! - The names go to the people of the meeting, to the lines that the summary engine reads, and to the owner of the
//!   pending items. The text of a name is content: it reaches no log, title or notification.

mod known;
pub mod vote;

use super::{
    transcribe::{self, YOU},
    vault::{random_id, Meeting, Proposal, Segment, Vault, VoiceSample, Voiceprint, Voices, VoicesView},
};
use crate::platform::Code;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex},
};
use known::normalized;
use vote::{Sighting, Turn};

/// A voice is measured against the known voices, and learned, only after it spoke this long: a short sound says too little.
pub const KNOWN_AFTER_MS: u64 = 6_000;
/// The newest meetings that a known voice is kept from.
const MAX_SAMPLES: usize = 5;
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

/// How a known voice sounded each time it was learned, as unit vectors.
fn heard_as(print: &Voiceprint) -> Vec<Vec<f32>> {
    let whole = print.samples.is_empty().then_some(&print.embedding);
    print.samples.iter().map(|sample| &sample.embedding).chain(whole).filter_map(|embedding| normalized(embedding)).collect()
}

/// The known voice with these samples, and their mean as its embedding.
fn with_samples(print: Voiceprint, samples: Vec<VoiceSample>) -> Voiceprint {
    let length = samples.last().map_or(0, |sample| sample.embedding.len());
    let mut sum = vec![0.0; length];
    for sample in samples.iter().filter(|sample| sample.embedding.len() == length) {
        sum.iter_mut().zip(&sample.embedding).for_each(|(a, b)| *a += b);
    }
    Voiceprint { embedding: normalized(&sum).unwrap_or(sum), samples, ..print }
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
    fn save(&self, meeting: &str, voices: &Voices, segments: Option<&[Segment]>, replaced: &[String]) -> Result<(), Code> {
        self.vault.put_voices(meeting, voices)?;
        // Keep manually added participants and the names of any other speakers.
        let gone = |person: &String| replaced.contains(person) && !voices.names.values().any(|name| name == person);
        if segments.is_none() && !replaced.is_empty() {
            self.vault.edit_meta(meeting, |meta| meta.people.retain(|person| !gone(person)))?;
        }
        if let Some(segments) = segments {
            let count = unnamed(voices, segments);
            self.vault.edit_meta(meeting, |meta| {
                meta.people.retain(|person| !gone(person));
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

    /// The people and the count of a document whose lines changed place (`Vault::split`, `Vault::join`).
    pub fn recount(&self, meeting: &str) -> Result<(), Code> {
        self.save(meeting, &self.vault.voices(meeting)?, Some(&self.read(meeting)?.segments), &[])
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
                if voices.confirmed(&voice) {
                    continue;
                }
                let rejected: BTreeSet<String> = voices.rejected.get(&voice).into_iter().flatten().cloned().collect();
                // A name that the voice took by its sound is a guess too: the window only adds the name it disagrees with.
                let guess = voices.names.get(&voice);
                if let Some(proposal) = vote::propose(&tally, &rejected).filter(|proposal| guess.is_none_or(|name| !vote::same(&proposal.name, name))) {
                    proposals.insert(voice, Proposal { program: live.program.clone(), ..proposal });
                }
            }
            (proposals != voices.proposals).then(|| {
                voices.proposals = proposals;
                voices.clone()
            })
        });
        if let Some(voices) = changed {
            let _ = self.save(meeting, &voices, None, &[]);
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

    /// How every voice of the meeting sounds now: `(voice, embedding, milliseconds of speech)`. Each one that sounds like a
    /// known voice takes that name, and one that no longer does loses it (`known::pair`). What the person named is never
    /// touched, nor given to another voice.
    pub fn voices_heard(&self, meeting: &str, heard: &[(String, Vec<f32>, u64)]) {
        let named = self.live(meeting, |live| {
            if live.known.is_none() {
                live.known = self.vault.voiceprints(None).ok();
            }
            let people: Vec<&Voiceprint> = live.known.iter().flatten().filter(|print| print.name.is_some()).collect();
            let voices = live.voices.as_mut()?;
            let (open, sounds): (Vec<&String>, Vec<Vec<f32>>) = heard
                .iter()
                .filter(|(voice, _, speech_ms)| *speech_ms >= KNOWN_AFTER_MS && !voices.merged.contains_key(voice) && !voices.confirmed(voice))
                .filter_map(|(voice, embedding, _)| Some((voice, normalized(embedding)?)))
                .unzip();
            let samples: Vec<Vec<Vec<f32>>> = people.iter().map(|print| heard_as(print)).collect();
            let mut found: BTreeMap<String, (String, String)> = BTreeMap::new();
            for (voice, person) in open.into_iter().zip(known::pair(&sounds, &samples)) {
                let Some((id, name)) = person.and_then(|at| Some((people[at].id.clone(), people[at].name.clone()?))) else { continue };
                // The person already said which voice is this one, or that this voice is not.
                let taken = voices.names.iter().any(|(other, label)| voices.confirmed(other) && voices.assigned.get(other).map_or_else(|| same_person(label, &name), |other| *other == id));
                let refused = voices.rejected.get(voice).is_some_and(|names| names.contains(&vote::key(&name)));
                if !taken && !refused {
                    found.insert(voice.clone(), (id, name));
                }
            }
            let same = voices.known.len() == found.len() && found.iter().all(|(voice, (id, name))| voices.known.get(voice) == Some(id) && voices.names.get(voice) == Some(name));
            if same {
                return None;
            }
            let mut gone = Vec::new();
            for voice in std::mem::take(&mut voices.known).into_keys() {
                gone.extend(voices.names.remove(&voice));
            }
            for (voice, (id, name)) in found {
                voices.names.insert(voice.clone(), name);
                voices.known.insert(voice, id);
            }
            Some((voices.clone(), gone))
        });
        if let Some((voices, gone)) = named {
            let _ = self.save(meeting, &voices, None, &gone);
            // A voice that lost its name may have one from the window, and one that took it may not need it.
            self.refresh(meeting);
        }
    }

    /// Whether some voice with something to say still has no name that the person gave, so reading the window is still worth its cost.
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
            said.is_empty() || said.iter().any(|(voice, count)| *count < WORTH_NAMING || !voices.confirmed(voice))
        })
    }

    /// The meeting ended and its last phrase was written: the proposals are final, and the voiceprints that the person
    /// named are learned again from their final averages.
    pub fn finish(&self, meeting: &str) {
        self.refresh(meeting);
        let Ok(read) = self.vault.read(meeting) else { return };
        let voices = self.live(meeting, |live| live.voices.clone().unwrap_or_default());
        let _ = self.save(meeting, &voices, Some(&read.segments), &[]);
        let named: Vec<(String, String)> = voices.names.iter().filter(|(voice, _)| !voices.known.contains_key(*voice)).map(|(voice, name)| (voice.clone(), name.clone())).collect();
        for (voice, name) in named {
            let _ = self.learn(meeting, &voices, &voice, Some(&name));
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
        self.save(meeting, &voices, Some(&fresh.segments), replaced.as_slice())?;
        self.learn(meeting, &voices, &target, voices.names.get(&target).map(String::as_str))?;
        Ok(voices.view())
    }

    /// "No": the name that waits for this voice, from a known voice or from the window, is not proposed for it again.
    pub fn reject(&self, meeting: &str, voice: &str) -> Result<VoicesView, Code> {
        self.read(meeting)?;
        let mut gone = Vec::new();
        let voices = self.live(meeting, |live| {
            let voices = live.voices.get_or_insert_with(Voices::default);
            // The known voice's name is the one that shows, so it is the one that the person said no to.
            let refused = if voices.known.remove(voice).is_some() {
                gone.extend(voices.names.remove(voice));
                gone.first().cloned()
            } else {
                voices.proposals.remove(voice).map(|proposal| proposal.name)
            };
            if let Some(name) = refused {
                voices.rejected.entry(voice.to_owned()).or_default().push(vote::key(&name));
            }
            voices.clone()
        });
        self.refresh(meeting);
        let voices = self.live(meeting, |live| live.voices.clone().unwrap_or(voices));
        self.save(meeting, &voices, None, &gone)?;
        Ok(voices.view())
    }

    /// Learns the voice of a named person: how it sounded in this meeting (with the voices that were merged into it) becomes
    /// a sample of the known voice of that name. Any other known voice loses what it had learned from it, because the person
    /// corrected the name; with no `name` (the voice is the person at this device) that is all.
    fn learn(&self, meeting: &str, voices: &Voices, voice: &str, name: Option<&str>) -> Result<(), Code> {
        let prints: Vec<Voiceprint> = self.vault.voiceprints(Some(meeting))?.into_iter().filter(|print| voices.resolve(&print.id) == voice).collect();
        let known = self.vault.voiceprints(None)?;
        let assigned = voices.assigned.get(voice);
        let mut matches = known.iter().filter(|print| match assigned {
            Some(id) => print.id == *id,
            None => name.is_some_and(|name| print.name.as_deref().is_some_and(|known| same_person(known, name))),
        });
        let person = matches.next();
        // Two people with this name and no choice between them: nobody learns it.
        let person = person.filter(|_| matches.next().is_none());
        let unclear = person.is_none() && known.iter().any(|print| name.is_some_and(|name| print.name.as_deref().is_some_and(|known| same_person(known, name))));
        let from_here = |sample: &VoiceSample| sample.meeting == meeting && prints.iter().any(|print| print.id == sample.voice);
        for other in known.iter().filter(|print| Some(&print.id) != person.map(|person| &person.id) && print.samples.iter().any(from_here)) {
            let left: Vec<VoiceSample> = other.samples.iter().filter(|sample| !from_here(sample)).cloned().collect();
            if left.is_empty() {
                self.vault.delete_known_voice(&other.id)?;
            } else {
                self.vault.put_voiceprint(None, &with_samples(other.clone(), left))?;
            }
        }
        let fresh: Vec<VoiceSample> = prints
            .iter()
            .filter(|print| print.speech_ms >= KNOWN_AFTER_MS)
            .filter_map(|print| Some(VoiceSample { meeting: meeting.to_owned(), voice: print.id.clone(), embedding: normalized(&print.embedding)? }))
            .collect();
        // A rename or deletion while recording must not get undone by final learning.
        let gone = assigned.is_some() && person.is_none();
        if let Some(name) = name.filter(|_| !fresh.is_empty() && !gone && !unclear) {
            let before = person.cloned().unwrap_or_else(|| Voiceprint { id: random_id(), name: Some(name.to_owned()), ..Voiceprint::default() });
            let mut samples: Vec<VoiceSample> = before.samples.iter().filter(|sample| !from_here(sample)).cloned().chain(fresh).collect();
            samples.drain(..samples.len().saturating_sub(MAX_SAMPLES));
            if samples != before.samples {
                self.vault.put_voiceprint(None, &with_samples(before, samples))?;
            }
        }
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

#[cfg(all(test, unix))]
mod real_tests;
#[cfg(test)]
mod tests;
