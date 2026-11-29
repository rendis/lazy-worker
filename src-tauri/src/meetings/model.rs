//! What the library of meetings sends to the webview and takes from it. These are the shapes that the stages after
//! the skeleton fill: the vault (S1) stores them, the library view (S6) shows them. A text in them came from a
//! meeting, so the webview shows it as text only, and no log, title or notification ever holds one: ids only.

use serde::{Deserialize, Serialize};

/// A bound on every id the webview names, so a request never carries a long line.
pub const ID_MAX: usize = 64;

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= ID_MAX && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// One meeting as a line of the library.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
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
}

/// A folder of the user's own tree. `parent` is the id of another folder, or none at the top.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
}

/// What the library column and the dashboard show: the meetings and the tree around them.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub meetings: Vec<Item>,
    pub folders: Vec<Folder>,
    pub tags: Vec<String>,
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
    pub title: Option<String>,
    pub folder: Option<String>,
    pub tags: Option<Vec<String>>,
    pub notes: Option<String>,
}

impl Change {
    /// Bounds on what the webview sends: names are one line, notes are a page of text.
    pub fn validate(&self) -> Result<(), &'static str> {
        let line = |text: &str| text.len() <= 500 && !text.chars().any(char::is_control);
        let ok = self.title.as_deref().is_none_or(line)
            && self.folder.as_deref().is_none_or(|folder| folder.is_empty() || valid_id(folder))
            && self.tags.as_ref().is_none_or(|tags| tags.len() <= 50 && tags.iter().all(|tag| !tag.is_empty() && line(tag)))
            && self.notes.as_ref().is_none_or(|notes| notes.len() <= 1_000_000);
        if ok { Ok(()) } else { Err("badRequest") }
    }
}

/// The size of each model download, from the hashes pinned in `poc/meetings/p1-models/models.lock`. The webview shows
/// them next to its download button, and the stage that downloads the model checks the file against its hash.
pub const TRANSCRIPTION_BYTES: u64 = 1_624_555_275;
pub const LOCAL_BYTES: u64 = 8_031_237_344;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
// The download stages (S3 and S5) set the other two.
#[allow(dead_code)]
pub enum ModelStatus {
    Missing,
    Downloading,
    Ready,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ModelState {
    pub status: ModelStatus,
    pub bytes: u64,
}

/// Whether each model that Meetings uses is on this device.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Models {
    pub transcription: ModelState,
    pub local: ModelState,
}

impl Default for Models {
    fn default() -> Self {
        Self {
            transcription: ModelState { status: ModelStatus::Missing, bytes: TRANSCRIPTION_BYTES },
            local: ModelState { status: ModelStatus::Missing, bytes: LOCAL_BYTES },
        }
    }
}

/// What a model download is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelKind {
    /// Whisper large-v3-turbo: the transcription, always on this device.
    Transcription,
    /// Gemma 4 E4B: the engine on this device, or the fallback.
    Local,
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
