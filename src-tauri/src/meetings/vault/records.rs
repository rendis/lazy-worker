//! What the vault stores for a meeting, and how each piece becomes a record. Later stages write and read through
//! `Vault` and these types: capture and transcription (S2, S3) append segments, the summary stage (S5) puts the
//! summary, the library (S6) edits the properties, and the voices (S7) put voiceprints.
//!
//! Every record kind has a sub kind byte, which the container seals in the record header. A piece that changes
//! (the properties, a segment, the summary, the notes) is written again as a new record, and the last one wins, so
//! the file only ever appends. Everything here is content: it never reaches a log, a title or a notification.

use crate::meetings::model::{Item, Library, Task};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const META: u8 = 1;
pub const SEGMENT: u8 = 2;
pub const SUMMARY: u8 = 3;
pub const NOTES: u8 = 4;
pub const PICTURE: u8 = 5;
pub const VOICEPRINT: u8 = 6;
pub const FOLDERS: u8 = 7;
pub const MARKS: u8 = 8;
/// The summary as the person edited it (rich text, S6). The model's summary stays in `SUMMARY`.
pub const SUMMARY_DOC: u8 = 9;
/// The passage vectors of the search index (S6), with the digest of the text they were made from.
pub const EMBEDDINGS: u8 = 10;
/// The names of the voices of a meeting, the ones that were said no to, the voices that became one, and what the
/// meeting window showed (S7). Goes with the transcript when only the summary is kept.
pub const VOICES: u8 = 11;

/// The text of a phrase after the live formatting (punctuation, capitals, joining). It is a mask over the phrase: the
/// `SEGMENT` record stays the real text, and the summary cites its id. A later record with the same id replaces the earlier.
pub const FORMATTED: u8 = 12;

/// The voiceprint of the person at this device ("Tu voz"), in the library. It is not a known voice: no name list, no
/// meeting ever reads it as one. Deleting it rewrites the library under a new key (`Vault::delete_owner_voice`).
pub const OWNER_VOICE: u8 = 13;
/// The words of the person's meetings ("Palabras de tus reuniones"), in the library: a list of short texts.
pub const GLOSSARY: u8 = 14;
/// The lines that the person marked as important, by segment id: the summary covers each of them. A newer record
/// replaces the older. (`MARKS` keeps the moments that the old "Marcar" button marked, which still count.)
pub const MARKED: u8 = 15;
/// What the calls of the meeting used (`engine::spend::Spent` lines), the sum so far: a newer record replaces the older.
/// The last stable release reads records only by the kinds it knows, so it ignores this one.
pub const USAGE: u8 = 16;
/// How the library is organized (`organize::Organization`): the list of types, the registry of tags, what the series learned,
/// and the last reorganization with its undo. In the library, newest wins. The last stable release does not know this kind
/// and ignores it.
pub const ORGANIZATION: u8 = 17;

/// The kinds whose newer record replaces the older ones. A rewrite keeps only the newest of each, so text that the
/// person edited away does not stay in the file under the meeting's key.
pub const REPLACED: &[u8] = &[META, SUMMARY, SUMMARY_DOC, NOTES, MARKS, MARKED, VOICES, EMBEDDINGS, FOLDERS, OWNER_VOICE, GLOSSARY, USAGE, ORGANIZATION];
/// What stays of a meeting when only its summary is kept.
/// The vectors of search go: some were made from the transcript, and search makes new ones from what stays.
pub const SUMMARY_KEEPS: &[u8] = &[META, SUMMARY, SUMMARY_DOC, NOTES, USAGE];

/// A time when the recording waited: the person paused it, or another call was answered. The meeting clock went on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pause {
    pub start_ms: u64,
    pub end_ms: u64,
}

/// The properties of a meeting: its line in the library.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Meta {
    pub title: String,
    /// A sidebar shortcut, kept behind the same lock as the meeting itself.
    pub favorite: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<bool>,
    /// Seconds since the Unix epoch.
    pub started_at: u64,
    pub seconds: u64,
    /// The program of the meeting, such as `zoom`.
    pub app: Option<String>,
    pub folder: Option<String>,
    pub tags: Vec<String>,
    pub people: Vec<String>,
    /// Something waits for the person, such as voices without a name.
    pub waiting: bool,
    /// A writer owns this meeting until it seals the last segments and loss ranges.
    pub transcribing: bool,
    /// The transcript, the pictures, and the voiceprints of this meeting are gone. Only the summary stays.
    pub summary_only: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub losses: Vec<crate::meetings::capture::losses::Loss>,
    /// The person dismissed the note about those losses. A release that does not know the field ignores it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub losses_seen: bool,
    /// The times when it waited. The last stable release ignores them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pauses: Vec<Pause>,
    /// Why no picture of a shared screen was kept (`screens::Trace::why`), while there is none. The last stable release ignores it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_pictures: Option<String>,
    /// The title is the one the recorder made (program and date). The summary only proposes one made from the content
    /// (`suggested_title`); the person accepts it or types another.
    pub title_auto: bool,
    /// The title that the summary made from the content. It only exists while `title_auto` is set: the person's own
    /// title is never offered a replacement. Accepting or typing a title takes it away.
    pub suggested_title: Option<String>,
    /// The name of the meeting that its call window showed (Teams, Meet). It is the proposal while `title_auto` is set,
    /// and a summary proposes no other one.
    pub window_title: Option<String>,
    /// The pending items. Until the person edits them they are the ones of the model's summary.
    pub tasks: Vec<Task>,
    pub tasks_edited: bool,
    /// How many voices with something to say have no name yet (S7). `waiting` follows it.
    pub unnamed: u32,
    /// The type: a key of the list of types, exactly one. The fields from here on are new in this release; the last stable
    /// one ignores them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The person chose the type: the classification never changes it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub kind_by_hand: bool,
    /// The series of the meeting: its call name with no dates or numbers (`organize::series_key`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    /// The person put the meeting in its folder (or took it out): the classification never moves it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub placed_by_hand: bool,
    /// A reorganization that the person approved put the meeting in its folder: the classification never moves it, and a
    /// later reorganization may (only `placed_by_hand` holds against one).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reorganized: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested: Option<crate::meetings::organize::Suggested>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organized: Option<crate::meetings::organize::Organized>,
    /// The end-of-meeting pass reads the meeting again now ("Improving the transcript…"). Absent when false, so the last
    /// stable release reads and writes the record as before.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub improving: bool,
    /// The end-of-meeting pass could not run or failed: the transcript is the live text. Absent when false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub improve_failed: bool,
    /// The final summary and the classification of the recording are still to come: set when the recording starts, cleared
    /// when they are over (written or failed). A process that stopped before then leaves it, and the next one writes them
    /// from the text that stands (`Summaries::resume`). Absent when false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub final_pending: bool,
    /// The formatting of the recording at its end is still to come, as `final_pending`. Absent when false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub format_pending: bool,
}

impl Meta {
    pub fn item(&self, id: String) -> Item {
        Item {
            id,
            favorite: self.favorite,
            cover: self.cover,
            title: self.title.clone(),
            started_at: self.started_at,
            seconds: self.seconds,
            app: self.app.clone(),
            folder: self.folder.clone(),
            tags: self.tags.clone(),
            people: self.people.clone(),
            waiting: self.waiting,
            unnamed: self.unnamed,
            tasks: self.tasks.clone(),
            suggested_title: self.suggested_title.clone().filter(|_| self.title_auto),
            title_auto: self.title_auto,
            kind: self.kind.clone(),
            series: self.series.clone(),
            suggested: self.suggested.clone(),
            organized: self.organized.clone(),
        }
    }
}

/// One phrase of the transcript. The id is stable: a later record with the same id replaces the text or the
/// speaker, and the summary cites the id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub id: u64,
    /// Milliseconds on the meeting clock.
    pub start_ms: u64,
    pub end_ms: u64,
    /// The id of a voice, or none while nobody is named.
    pub speaker: Option<String>,
    pub text: String,
    /// The speaker is a first guess (a weak match or a new voice) that the next diarization may change. Absent when
    /// false, so a stable release reads and writes the record as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tentative: bool,
    /// The speech model that wrote the line (`TranscriptionEngine::id`), so a meeting that changed model shows where.
    /// Absent when unknown (a meeting from an earlier release), so a stable release reads and writes the record as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// A phrase as the formatting wrote it. The id is the one of the `Segment` it masks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Formatted {
    pub id: u64,
    pub text: String,
}

/// A picture of shared screen content. The bytes are in the record, never in `PictureInfo`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureInfo {
    pub id: u64,
    pub at_ms: u64,
    pub mime: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
}

/// The name that the meeting window showed for a voice: how often, out of how many sightings of a name while it spoke.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub name: String,
    pub votes: u32,
    pub of: u32,
    /// The program whose window showed the name: `zoom` or `meet`.
    #[serde(default)]
    pub program: String,
}

/// What the person and the app know about the voices of one meeting. Voice ids are `v1`, `v2`, ... (the book of
/// `transcribe::voices`). The text of a name is content: it reaches no log, title or notification.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Voices {
    /// The name of a voice: one that the person gave, or one that a known voice of an earlier meeting gave.
    pub names: BTreeMap<String, String>,
    /// The voices whose name came from a known voice, not from a yes of the person. The view says so.
    pub known: BTreeMap<String, String>,
    /// A library identity deliberately chosen by the person. Only the vault keeps this link.
    pub assigned: BTreeMap<String, String>,
    /// Names (as vote keys) that the person said no to for a voice.
    pub rejected: BTreeMap<String, Vec<String>>,
    /// A voice that the person made one with another: it speaks as the other from then on.
    pub merged: BTreeMap<String, String>,
    pub proposals: BTreeMap<String, Proposal>,
}

impl Voices {
    /// Only names accepted or typed here constrain the models. A cross-meeting match is provisional.
    pub fn confirmed(&self, voice: &str) -> bool {
        let voice = self.resolve(voice);
        voice == crate::meetings::transcribe::YOU || (self.names.contains_key(voice) && !self.known.contains_key(voice))
    }

    /// The voice that `voice` speaks as: itself, or the one it was merged into.
    pub fn resolve<'a>(&'a self, voice: &'a str) -> &'a str {
        let mut at = voice;
        // A chain never loops, because a merge goes into a voice that was not merged. The bound is a seatbelt.
        for _ in 0..32 {
            match self.merged.get(at) {
                Some(next) => at = next,
                None => break,
            }
        }
        at
    }
}

/// What the webview reads of the voices of a meeting: names, and the proposals that still wait for a yes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoicesView {
    pub names: BTreeMap<String, String>,
    pub known: Vec<String>,
    /// Meeting-local aliases let an open transcript update the lines it already has.
    pub merged: BTreeMap<String, String>,
    pub proposals: BTreeMap<String, Proposal>,
}

impl Voices {
    pub fn view(&self) -> VoicesView {
        VoicesView {
            names: self.names.clone(),
            known: self.known.keys().cloned().collect(),
            merged: self.merged.clone(),
            proposals: self.proposals.iter().filter(|(voice, _)| !self.confirmed(voice) && !self.merged.contains_key(*voice)).map(|(voice, proposal)| (voice.clone(), proposal.clone())).collect(),
        }
    }
}

/// The voice of one person, as numbers. It never leaves the device, so no request returns it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Voiceprint {
    pub id: String,
    pub name: Option<String>,
    /// How the voice sounds, as a unit vector. Of a known person, the mean of `samples`.
    pub embedding: Vec<f32>,
    /// The hash of the model that measured it, which the vault writes. Numbers of two models say nothing of each other, so a
    /// print of any other model is never read (`Vault::voiceprints`). The fields from here on are new in this release; the
    /// last stable one ignores them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// How long the voice of a meeting spoke, in milliseconds.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub speech_ms: u64,
    /// The meetings that a known person was heard in, the newest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<VoiceSample>,
}

/// One voice of one meeting that the person said is a known person, so a correction can take it back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSample {
    pub meeting: String,
    pub voice: String,
    pub embedding: Vec<f32>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A meeting as the webview reads it. The summary is whatever the summary stage wrote.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Meeting {
    #[serde(flatten)]
    pub item: Item,
    pub transcribing: bool,
    /// The end-of-meeting pass runs (`Meta::improving`).
    pub improving: bool,
    /// The transcript is the live text: the end pass could not improve it (`Meta::improve_failed`).
    pub improve_failed: bool,
    pub summary_only: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub losses: Vec<crate::meetings::capture::losses::Loss>,
    pub losses_seen: bool,
    /// The losses are worth the note (`losses::worth_note`): the webview shows it by this, and the export says it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub loss_note: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pauses: Vec<Pause>,
    pub segments: Vec<Segment>,
    /// The formatted text of phrases, by segment id, in the order of the ids. A view shows it in place of the real text
    /// and keeps the real text for the sources of the summary.
    pub formatted: Vec<Formatted>,
    pub summary: Option<Value>,
    /// The summary as the person edited it (Tiptap JSON), when they did.
    pub summary_doc: Option<String>,
    /// The person edited the summary or its items, so "Rehacer el resumen" asks first.
    pub edited: bool,
    pub notes: String,
    pub pictures: Vec<PictureInfo>,
    /// Why there is none (`Meta::no_pictures`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_pictures: Option<String>,
    /// The moments that the person marked, in milliseconds on the meeting clock (the old "Marcar" button).
    pub marks: Vec<u64>,
    /// The lines that the person marked, by segment id.
    pub marked: Vec<u64>,
    /// The names of the voices, and the proposals that wait for the person (S7).
    pub voices: VoicesView,
    /// What the calls of the meeting used, for each job, engine and model. Empty for a meeting that made no call.
    pub usage: Vec<crate::meetings::engine::Spent>,
}

pub fn encode<T: Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_vec(value).expect("a record type serializes")
}

pub fn decode<T: for<'a> Deserialize<'a>>(data: &[u8]) -> Option<T> {
    serde_json::from_slice(data).ok()
}

/// A picture record: the length of the info, the info, then the bytes.
pub fn encode_picture(info: &PictureInfo, bytes: &[u8]) -> Vec<u8> {
    let info = encode(info);
    let mut data = Vec::with_capacity(4 + info.len() + bytes.len());
    data.extend_from_slice(&(info.len() as u32).to_le_bytes());
    data.extend_from_slice(&info);
    data.extend_from_slice(bytes);
    data
}

pub fn decode_picture(data: &[u8]) -> Option<(PictureInfo, &[u8])> {
    let length = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
    let info = decode(data.get(4..4 + length)?)?;
    Some((info, data.get(4 + length..)?))
}

pub fn library(items: Vec<Item>, folders: Vec<crate::meetings::model::Folder>) -> Library {
    let mut tags: Vec<String> = items.iter().flat_map(|item| item.tags.iter().cloned()).collect();
    tags.sort();
    tags.dedup();
    Library { meetings: items, folders, tags }
}
