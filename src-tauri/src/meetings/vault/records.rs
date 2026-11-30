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

/// What stays of a meeting when only its summary is kept.
/// The vectors of search go: some were made from the transcript, and search makes new ones from what stays.
pub const SUMMARY_KEEPS: &[u8] = &[META, SUMMARY, SUMMARY_DOC, NOTES];

/// The properties of a meeting: its line in the library.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Meta {
    pub title: String,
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
    /// The transcript, the pictures, and the voiceprints of this meeting are gone. Only the summary stays.
    pub summary_only: bool,
    /// The title is the one the recorder made (program and date). The summary replaces it with one made from the
    /// content, once, unless the person changed it first.
    pub title_auto: bool,
    /// The pending items. Until the person edits them they are the ones of the model's summary.
    pub tasks: Vec<Task>,
    pub tasks_edited: bool,
}

impl Meta {
    pub fn item(&self, id: String) -> Item {
        Item {
            id,
            title: self.title.clone(),
            started_at: self.started_at,
            seconds: self.seconds,
            app: self.app.clone(),
            folder: self.folder.clone(),
            tags: self.tags.clone(),
            people: self.people.clone(),
            waiting: self.waiting,
            tasks: self.tasks.clone(),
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
}

/// A picture of shared screen content. The bytes are in the record, never in `PictureInfo`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureInfo {
    pub id: u64,
    pub at_ms: u64,
    pub mime: String,
}

/// The voice of one person, as numbers. It never leaves the device, so no request returns it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Voiceprint {
    pub id: String,
    pub name: Option<String>,
    pub embedding: Vec<f32>,
}

/// A meeting as the webview reads it. The summary is whatever the summary stage wrote.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Meeting {
    #[serde(flatten)]
    pub item: Item,
    pub summary_only: bool,
    pub segments: Vec<Segment>,
    pub summary: Option<Value>,
    /// The summary as the person edited it (Tiptap JSON), when they did.
    pub summary_doc: Option<String>,
    /// The person edited the summary or its items, so "Rehacer el resumen" asks first.
    pub edited: bool,
    pub notes: String,
    pub pictures: Vec<PictureInfo>,
    /// The moments that the person marked, in milliseconds on the meeting clock.
    pub marks: Vec<u64>,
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
