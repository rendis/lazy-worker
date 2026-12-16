//! What the library of meetings sends to the webview and takes from it. These are the shapes that the stages after
//! the skeleton fill: the vault (S1) stores them, the library view (S6) shows them. A text in them came from a
//! meeting, so the webview shows it as text only, and no log, title or notification ever holds one: ids only.

use serde::{Deserialize, Serialize};

/// A bound on every id the webview names, so a request never carries a long line.
pub const ID_MAX: usize = 64;

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= ID_MAX && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// A pending item of a meeting, from its summary or written by the person. `sources` are ids of transcript segments.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Task {
    pub text: String,
    pub owner: Option<String>,
    /// The voice of the owner (`v3`, `you`) when it is a person of the meeting: the view shows a chip with its live name. The
    /// owner above is the name at the time, which the last stable release shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_voice: Option<String>,
    /// The date as the summary or the person wrote it, such as `10 ene`.
    pub due: Option<String>,
    pub done: bool,
    pub sources: Vec<u64>,
    pub unsourced: bool,
}

impl Task {
    /// Bounds on what the webview sends: one line of text, a few sources.
    fn valid(&self) -> bool {
        let line = |text: &str| text.len() <= 600 && !text.chars().any(char::is_control);
        !self.text.is_empty() && line(&self.text) && self.owner.as_deref().is_none_or(line) && self.owner_voice.as_deref().is_none_or(line) && self.due.as_deref().is_none_or(line) && self.sources.len() <= 12
    }
}

/// One meeting as a line of the library.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub favorite: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<bool>,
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
    /// How many voices with something to say have no name yet.
    pub unnamed: u32,
    /// The pending items of the meeting: the dashboard lists the open ones.
    pub tasks: Vec<Task>,
    /// A title that the summary made from the content, while the title is still the recorder's. It waits for a yes.
    pub suggested_title: Option<String>,
    /// The title is still the recorder's (program and time): the view names the meeting by its program instead.
    pub title_auto: bool,
    /// The type of the meeting: a key of the list of types (`organize::kinds`). Exactly one, or none yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The meetings that share a call name (`organize::series_key`) are one series; it is the key of this one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    /// What the classification proposes and the person has not accepted yet (the type, tags and folder).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested: Option<crate::meetings::organize::Suggested>,
    /// What the classification did by itself, so the closing card says it and Undo can take it back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organized: Option<crate::meetings::organize::Organized>,
}

/// A folder of the user's own tree. `parent` is the id of another folder, or none at the top.
///
/// `types` is the rule of the folder: the meetings of these types (keys of the list of types) land in it when the app
/// organizes by itself. `auto` says that the app made the folder. The last stable release ignores both fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
}

/// What the library column and the dashboard show: the meetings and the tree around them.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub meetings: Vec<Item>,
    pub folders: Vec<Folder>,
    pub tags: Vec<String>,
}

impl Folder {
    /// A tree that the webview sends: bounded, names of one line, parents that exist, and no cycle.
    pub fn validate_tree(folders: &[Folder]) -> Result<(), &'static str> {
        use std::collections::HashSet;
        let ids: HashSet<&str> = folders.iter().map(|folder| folder.id.as_str()).collect();
        let named = folders.iter().all(|folder| {
            valid_id(&folder.id)
                && !folder.name.trim().is_empty()
                && folder.name.len() <= 200
                && !folder.name.chars().any(char::is_control)
                && folder.types.len() <= 30
                && folder.types.iter().all(|kind| valid_id(kind))
        });
        let parents = folders.iter().all(|folder| folder.parent.as_deref().is_none_or(|parent| ids.contains(parent) && parent != folder.id));
        if folders.len() > 500 || ids.len() != folders.len() || !named || !parents {
            return Err("badRequest");
        }
        // Every folder reaches the top within as many steps as there are folders, or it is in a cycle.
        let up = |folder: &Folder| folder.parent.as_deref().and_then(|parent| folders.iter().find(|other| other.id == parent));
        for folder in folders {
            let (mut current, mut steps) = (folder, 0);
            while let Some(parent) = up(current) {
                steps += 1;
                if steps > folders.len() {
                    return Err("badRequest");
                }
                current = parent;
            }
        }
        Ok(())
    }
}

/// The filters behind the funnel icon. Every field narrows the list.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Filter {
    pub folder: Option<String>,
    pub tag: Option<String>,
    pub person: Option<String>,
    /// Seconds since the Unix epoch.
    pub from: Option<u64>,
    pub to: Option<u64>,
}

/// A change to the properties of a meeting. A field that is left out stays. An empty `folder` takes it out of its folder.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    pub favorite: Option<bool>,
    pub cover: Option<bool>,
    pub title: Option<String>,
    pub folder: Option<String>,
    pub tags: Option<Vec<String>>,
    pub people: Option<Vec<String>>,
    pub notes: Option<String>,
    /// Compare a live draft with its base inside the vault before replacing the notes.
    pub expected_notes: Option<String>,
    /// The summary as the person edited it: rich text (Tiptap JSON). The model never replaces it. Empty goes back to the
    /// model's summary.
    pub summary_doc: Option<String>,
    /// The pending items as the person edited them. The model's next summary leaves them as they are.
    pub tasks: Option<Vec<Task>>,
    /// The person asked for the summary again: the edits go, and the items come from the model's summary.
    pub reset_summary: bool,
    /// A line marked as important, or no longer: the summary covers every marked line.
    pub mark: Option<MarkLine>,
    /// The person dismissed the note about missing audio or text, or brought it back.
    pub losses_seen: Option<bool>,
    /// The type of the meeting, a key of the list of types. Empty takes the type away. The person's choice is final: the
    /// app's classification never replaces it, and the series inherits it.
    pub kind: Option<String>,
}

/// One line of the transcript, marked or not.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MarkLine {
    pub segment: u64,
    pub marked: bool,
}

impl Change {
    /// What the floating window of a recording may change: the title it proposes, or a marked line, and nothing else.
    pub fn is_live(&self) -> bool {
        let Self { title, favorite, cover, folder, tags, people, notes, expected_notes, summary_doc, tasks, reset_summary, mark, losses_seen, kind } = self;
        (title.is_some() || mark.is_some())
            && favorite.is_none()
            && cover.is_none()
            && folder.is_none()
            && tags.is_none()
            && people.is_none()
            && notes.is_none()
            && expected_notes.is_none()
            && summary_doc.is_none()
            && tasks.is_none()
            && !reset_summary
            && losses_seen.is_none()
            && kind.is_none()
    }

    /// Bounds on what the webview sends: names are one line, notes are a page of text.
    pub fn validate(&self) -> Result<(), &'static str> {
        let line = |text: &str| text.len() <= 500 && !text.chars().any(char::is_control);
        let ok = self.title.as_deref().is_none_or(line)
            && self.folder.as_deref().is_none_or(|folder| folder.is_empty() || valid_id(folder))
            && self.kind.as_deref().is_none_or(|kind| kind.is_empty() || valid_id(kind))
            && self.tags.as_ref().is_none_or(|tags| tags.len() <= 50 && tags.iter().all(|tag| !tag.is_empty() && line(tag)))
            && self.people.as_ref().is_none_or(|people| people.len() <= 50 && people.iter().all(|person| !person.is_empty() && line(person)))
            && self.notes.as_ref().is_none_or(|notes| notes.len() <= 1_000_000)
            && self.expected_notes.as_ref().is_none_or(|base| self.notes.is_some() && base.len() <= 1_000_000)
            && self.summary_doc.as_ref().is_none_or(|doc| doc.len() <= 1_000_000)
            && self.tasks.as_ref().is_none_or(|tasks| tasks.len() <= 200 && tasks.iter().all(Task::valid))
            && self.mark.is_none_or(|mark| mark.segment > 0);
        if ok { Ok(()) } else { Err("badRequest") }
    }
}

/// The size of the local engine, from the hash pinned in `poc/meetings/p1-models/models.lock`. The size of the
/// transcription models is in `models`, which downloads them.
pub const LOCAL_BYTES: u64 = 8_031_237_344;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelStatus {
    Missing,
    Downloading,
    /// Stopped by the person; the unfinished file stays, and Resume goes on from it.
    Paused,
    Ready,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ModelState {
    /// What the model is called, from the catalog (`models::name`): every row that shows the model says it.
    pub name: &'static str,
    pub status: ModelStatus,
    /// The size of the download.
    pub bytes: u64,
    /// How much of it has arrived, while it downloads.
    pub done: u64,
    /// What the files of the model take on this disk now, unfinished ones included.
    pub disk: u64,
    /// Why the last download failed, as a message key.
    pub error: Option<&'static str>,
    /// How the local model fits this device's memory; only the local model has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<Fit>,
}

/// How the local model fits a device's memory (`models::ModelStore::fit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Fit {
    /// The full model, on a device with room for it.
    Full,
    /// The compact model, which this device's memory gets.
    Compact,
    /// The compact model, on a device whose memory may still be too short during a meeting.
    Short,
}

/// Whether each model that Meetings uses is on this device.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Models {
    pub transcription: ModelState,
    pub cohere_nano: ModelState,
    pub voices: ModelState,
    pub local: ModelState,
    /// EmbeddingGemma: the meaning side of search.
    pub embedding: ModelState,
    /// Qwen3-VL and YuNet: the pictures of shared screens.
    pub screens: ModelState,
}

/// What a model download is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelKind {
    /// Whisper large-v3-turbo: the transcription, always on this device.
    Transcription,
    /// Cohere Transcribe 2.0 Nano: optional transcription on this device.
    CohereNano,
    /// The voice models: who speaks (segmentation and embedding) and when someone speaks (activity).
    Voices,
    /// Gemma 4 E4B: the engine on this device, or the fallback.
    Local,
    /// EmbeddingGemma 300M: finds meetings by meaning.
    Embedding,
    /// Qwen3-VL 4B and YuNet: read shared screens.
    Screens,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_one_bounded_word() {
        assert!(valid_id("m-2026_01"));
        assert!(!valid_id(""));
        assert!(!valid_id("../x"));
        assert!(!valid_id(&"a".repeat(ID_MAX + 1)));
    }
}
