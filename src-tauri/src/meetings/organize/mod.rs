//! The organization of the library (stage 3 of the meetings round): the type of a meeting, its tags, its series, and the
//! folder it lands in. The app does it by itself after the final summary (`classify`, `place`), and the person can ask for a
//! new arrangement of the whole library (`reorganize`).
//!
//! - **Type** (`kinds`): exactly one for each meeting, a key of a list that starts with a base set and that the person edits.
//!   The app may suggest a new one; it never makes one by itself.
//! - **Tags** (`tags`): as many as fit, from a registry with an origin (the person or the app) and aliases. The classifier gets
//!   the tags that exist and reuses them first; a new tag needs real weight (two lines of the transcript, checked by code).
//! - **Series**: the meetings that share a call name with its dates and numbers taken away. The first type that the person
//!   confirms for a series is inherited by the rest without asking a model.
//! - **Folders** (`place`): code decides, by the learned folder of the series, then the rules of the folders (a folder says the
//!   types that land in it), then a folder that groups something real (two meetings of one type, or a series). Never more
//!   than two levels, never a meeting that the person placed by hand.
//!
//! Everything stored here is new in the last beta and written apart or with defaults (`Meta`, `Folder`, the `ORGANIZATION`
//! record), so the last stable release reads the library as before. Text that came from a meeting reaches no log.

pub mod classify;
pub mod kinds;
pub mod organizer;
pub mod place;
pub mod reorganize;
pub mod tags;

use super::export::Language;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use kinds::KindDef;
pub use organizer::Organizer;
pub use tags::{Origin, TagDef};

/// What the classification proposes for a meeting while the person has not said yes: shown as one-tap suggestions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Suggested {
    pub kind: Option<String>,
    pub tags: Vec<String>,
    pub folder: Option<FolderPick>,
}

impl Suggested {
    pub fn is_empty(&self) -> bool {
        self.kind.is_none() && self.tags.is_empty() && self.folder.is_none()
    }
}

/// A folder that a suggestion names: one that exists (`id`), or the names of the folders to make, from the top (at most two).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FolderPick {
    pub id: Option<String>,
    pub path: Vec<String>,
    /// The type that the made folder takes as its rule.
    pub kind: Option<String>,
}

/// What the classification did by itself to a meeting, with what it changed, so the closing card can say it and Undo can
/// take it back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Organized {
    /// Seconds since the Unix epoch.
    pub at: u64,
    pub kind: Option<String>,
    pub kind_before: Option<String>,
    /// The tags that it added, and the tags that the meeting had.
    pub tags: Vec<String>,
    pub tags_before: Vec<String>,
    pub folder: Option<String>,
    pub folder_before: Option<String>,
    /// The folders that it made for this meeting.
    pub created: Vec<String>,
}

/// What a series learned: the type that the person confirmed for it, and the folder that the person put its meetings in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Series {
    pub kind: Option<String>,
    pub folder: Option<String>,
}

/// How a meeting stood before the last reorganization.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Before {
    pub folder: Option<String>,
    pub kind: Option<String>,
    pub tags: Vec<String>,
    /// The person had placed the meeting by hand.
    pub placed: bool,
    /// An earlier reorganization had placed it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reorganized: bool,
}

impl Before {
    /// How a meeting stands now.
    pub fn of(meta: &crate::meetings::vault::Meta) -> Self {
        Self { folder: meta.folder.clone(), kind: meta.kind.clone(), tags: meta.tags.clone(), placed: meta.placed_by_hand, reorganized: meta.reorganized }
    }
}

/// What a reorganization taught a series: the series before and after, so Undo puts back only what is still as it left it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Learned {
    pub before: Option<Series>,
    pub after: Series,
}

/// The last reorganization, so one step takes it back. It keeps the library before and after, because Undo reverts only what
/// is still as the reorganization left it: whatever the person or a classification changed since stays.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Undo {
    /// The folders before, and the folders as the reorganization left them.
    pub folders: Vec<super::model::Folder>,
    pub applied_folders: Vec<super::model::Folder>,
    /// The tags that the merges took out of the registry.
    pub merged_tags: Vec<TagDef>,
    /// The meetings that changed, as they were and as they became.
    pub meetings: BTreeMap<String, Before>,
    pub applied: BTreeMap<String, Before>,
    pub series: BTreeMap<String, Learned>,
    /// The tags that the classification of the reorganization added to the registry: Undo takes them out when no meeting
    /// carries them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub created_tags: Vec<String>,
}

/// How the library is organized. One record in the library of the vault (`records::ORGANIZATION`); the newest wins.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Organization {
    /// The list of types once the person changed it; `None` is the base list.
    pub kinds: Option<Vec<KindDef>>,
    pub tags: Vec<TagDef>,
    /// Types that the app proposes and the person has not accepted.
    pub suggested_kinds: Vec<KindDef>,
    pub series: BTreeMap<String, Series>,
    pub undo: Option<Undo>,
}

/// Something that the person does to the registries or to the suggestions of a meeting.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Op {
    /// A new type. `name` is in the language of the app (`language`); the other language is filled in the background.
    AddKind { name: String, language: Language },
    RenameKind { key: String, name: String, language: Language },
    /// The type goes from the list; its meetings keep the type until they are classified again.
    RemoveKind { key: String },
    AcceptKind { key: String },
    DismissKind { key: String },
    RenameTag { from: String, to: String },
    MergeTags { from: String, into: String },
    RemoveTag { name: String },
    /// Takes what the classification proposed for a meeting: the type, the tags, the folder, or all of it.
    Accept { id: String, part: Part },
    Dismiss { id: String },
    /// Takes back what the classification did by itself.
    Undo { id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    Kind,
    Tags,
    Folder,
    All,
}

impl Op {
    /// Bounds on what the webview sends: names are one short line, ids are ids.
    pub fn validate(&self) -> Result<(), &'static str> {
        let line = |text: &str| !text.trim().is_empty() && text.len() <= 60 && !text.chars().any(char::is_control);
        let key = |text: &str| super::model::valid_id(text);
        let ok = match self {
            Self::AddKind { name, .. } => line(name),
            Self::RenameKind { key: id, name, .. } => key(id) && line(name),
            Self::RemoveKind { key: id } | Self::AcceptKind { key: id } | Self::DismissKind { key: id } => key(id),
            Self::RenameTag { from, to } => line(from) && line(to),
            Self::MergeTags { from, into } => line(from) && line(into),
            Self::RemoveTag { name } => line(name),
            Self::Accept { id, .. } | Self::Dismiss { id } | Self::Undo { id } => key(id),
        };
        if ok { Ok(()) } else { Err("badRequest") }
    }
}

/// What the webview reads of the organization: the types, the tags with how many meetings carry each, and what waits.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub kinds: Vec<KindDef>,
    pub suggested_kinds: Vec<KindDef>,
    pub tags: Vec<TagView>,
    /// A reorganization can be taken back.
    pub can_undo: bool,
    /// A newer release wrote the registry: this version shows it but cannot change it.
    pub read_only: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagView {
    pub name: String,
    pub origin: Origin,
    pub aliases: Vec<String>,
    pub count: u32,
}

// ---- words ---------------------------------------------------------------------------------------------------------------

/// A letter without its accent, lowercase.
fn fold(c: char) -> char {
    match c {
        'á' | 'à' | 'ä' | 'â' | 'Á' | 'À' | 'Ä' | 'Â' => 'a',
        'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'Ó' | 'Ò' | 'Ö' | 'Ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
        'ñ' | 'Ñ' => 'n',
        other => other.to_lowercase().next().unwrap_or(other),
    }
}

/// The words of a text, lowercase and without accents or punctuation.
fn plain_words(text: &str) -> Vec<String> {
    let flat: String = text.chars().map(|c| if c.is_alphanumeric() { fold(c) } else { ' ' }).collect();
    flat.split_whitespace().map(str::to_owned).collect()
}

/// A plural folded to its singular, for comparing two names.
fn singular(word: String) -> String {
    if word.len() > 3 && word.ends_with('s') && !word.ends_with("ss") { word[..word.len() - 1].to_owned() } else { word }
}

/// The words of a text for comparing two names: lowercase, no accents, no punctuation, a plural folded to its singular.
pub fn words(text: &str) -> Vec<String> {
    plain_words(text).into_iter().map(singular).collect()
}

/// Two names that read the same once normalized (`Presupuesto Q1`, `presupuesto-q1`).
pub fn normalize(text: &str) -> String {
    words(text).join(" ")
}

const MONTHS: &[&str] = &[
    "ene", "enero", "feb", "febrero", "mar", "marzo", "abr", "abril", "may", "mayo", "jun", "junio", "jul", "julio", "ago", "agosto", "sep", "sept", "septiembre", "set", "oct", "octubre",
    "nov", "noviembre", "dic", "diciembre", "jan", "january", "february", "march", "apr", "april", "june", "july", "aug", "august", "september", "october", "november", "dec", "december",
];
const WEEKDAYS: &[&str] = &[
    "lun", "lunes", "mar", "martes", "mie", "miercoles", "jue", "jueves", "vie", "viernes", "sab", "sabado", "dom", "domingo", "mon", "monday", "tue", "tuesday", "wed", "wednesday", "thu",
    "thursday", "fri", "friday", "sat", "saturday", "sun", "sunday",
];
/// Names that every call has: they say nothing of what the meeting is about.
const GENERIC: &[&str] = &[
    "reunion", "reunione", "meeting", "call", "llamada", "videollamada", "videoconferencia", "reunirse ahora", "reunion ahora", "meet now", "meet", "teams", "zoom", "webex", "google meet",
    "microsoft team", "reunion de team", "reunion de zoom", "team meeting", "zoom meeting", "reunion instantanea", "instant meeting", "huddle", "untitled", "sin titulo", "chat",
];

/// The name of a meeting's series: the name of its call window with the dates, the numbers and the day names taken away, so
/// "Daily Norte" and "Daily Norte 16 dic" are one series. A name that every call has ("Reunión", "Meeting") makes none.
pub fn series_key(window: &str) -> Option<String> {
    let kept: Vec<String> = plain_words(window)
        .into_iter()
        .filter(|word| !word.chars().any(|c| c.is_ascii_digit()) && !MONTHS.contains(&word.as_str()) && !WEEKDAYS.contains(&word.as_str()))
        .map(singular)
        .collect();
    let key = kept.join(" ");
    (key.chars().count() >= 3 && !GENERIC.contains(&key.as_str())).then_some(key)
}

/// The name of a series as the person reads it: the call name with the dates, the numbers and the day names taken away and its own
/// capitals kept ("Standup 16 dic" is "Standup"). It names the folder of a recurring series, so every meeting finds the same one.
pub fn series_name(window: &str) -> Option<String> {
    let dated = |word: &str| plain_words(word).iter().any(|plain| plain.chars().any(|c| c.is_ascii_digit()) || MONTHS.contains(&plain.as_str()) || WEEKDAYS.contains(&plain.as_str()));
    let kept: Vec<&str> = window.split_whitespace().filter(|word| !dated(word)).collect();
    one_line(kept.join(" ").trim_matches(|c: char| !c.is_alphanumeric()), 60).filter(|name| series_key(name).is_some())
}

/// A call name that says nothing of its content.
pub fn is_generic(window: &str) -> bool {
    series_key(window).is_none()
}

/// A date and a time written by code in the language of the app: `16 dic, 09:05`, `Dec 16, 09:05`. The time tells apart two
/// meetings of one series on one day.
pub fn short_moment(seconds: u64, language: Language) -> String {
    use chrono::{Datelike, TimeZone, Timelike};
    let Some(moment) = chrono::Local.timestamp_opt(i64::try_from(seconds).unwrap_or(0), 0).single() else { return String::new() };
    const ES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = moment.month0() as usize;
    let (hour, minute) = (moment.hour(), moment.minute());
    match language {
        Language::Es => format!("{} {}, {hour:02}:{minute:02}", moment.day(), ES[month]),
        Language::En => format!("{} {}, {hour:02}:{minute:02}", EN[month], moment.day()),
    }
}

/// One line of at most `max` characters: no control characters, words joined by one space.
pub fn one_line(text: &str, max: usize) -> Option<String> {
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(max).collect();
    let line = line.trim().to_owned();
    (!line.is_empty()).then_some(line)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod real_tests;
