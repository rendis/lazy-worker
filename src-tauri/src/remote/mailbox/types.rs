//! Data types, view models, Host trait, and pure sanitization helpers for the mailbox.

use super::{MAX_NAME, MAX_TEXT};
use crate::remote::{now, transfers::{Finish, State as JobState}};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
    time::Instant,
};
use zeroize::Zeroizing;

/// The other side of a conversation.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Party {
    /// A device that this one controls.
    Device(String),
    /// A paired device that controls this one.
    Peer(String),
}

impl Party {
    pub fn id(&self) -> &str {
        match self {
            Self::Device(id) | Self::Peer(id) => id,
        }
    }

    pub fn valid(&self) -> bool {
        is_id(self.id())
    }

    pub(super) fn file_name(&self) -> String {
        match self {
            Self::Device(id) => format!("device-{id}.json"),
            Self::Peer(id) => format!("peer-{id}.json"),
        }
    }

    pub(super) fn from_file_name(name: &str) -> Option<Self> {
        let stem = name.strip_suffix(".json")?;
        let party = if let Some(id) = stem.strip_prefix("device-") {
            Self::Device(id.to_owned())
        } else {
            Self::Peer(stem.strip_prefix("peer-")?.to_owned())
        };
        party.valid().then_some(party)
    }

    /// The place in the panel that a notification of this conversation opens.
    pub fn route(&self) -> String {
        match self {
            Self::Device(id) => format!("mailbox:device:{id}"),
            Self::Peer(id) => format!("mailbox:peer:{id}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// A folder becomes a zip before it goes.
    Compressing,
    /// Waits for the transfer queue.
    Queued,
    Sending,
    Delivered,
    /// In the outbox, until the controller picks it up.
    Waiting,
    /// The controller is reading it from the outbox.
    PickingUp,
    /// A file that is coming in.
    Arriving,
    /// A file that came in and lies in the receive folder.
    Saved,
    /// A text that came in.
    Received,
    Expired,
    Failed,
    Stopped,
}

impl Status {
    pub(super) fn active(self) -> bool {
        matches!(self, Self::Compressing | Self::Queued | Self::Sending | Self::Arriving | Self::PickingUp)
    }
}

/// One message, kept on disk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    /// The id that the other device gave it, for an item that came from there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    pub at: u64,
    pub mine: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub size: u64,
    /// The file is a zip of a folder.
    #[serde(default)]
    pub folder: bool,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub read: bool,
    /// The file on this device: what was sent, the outbox copy, or where an arrived file was saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// True when this app made `path` (an outbox copy or a zip) and removes it.
    #[serde(default)]
    pub owned: bool,
    /// A secret: its text is in `Inner::secrets` only, never in `text`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub secret: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

impl Item {
    pub(super) fn new(mine: bool, status: Status) -> Self {
        Self {
            id: new_id(),
            remote: None,
            at: now(),
            mine,
            text: None,
            name: None,
            size: 0,
            folder: false,
            status,
            error: None,
            read: mine,
            path: None,
            owned: false,
            secret: false,
        }
    }
}

/// One message as the webview reads it. No path of this device leaves except the folder it lies in.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemView {
    pub id: String,
    pub at: u64,
    pub mine: bool,
    pub text: Option<String>,
    pub name: Option<String>,
    pub size: u64,
    pub folder: bool,
    pub status: Status,
    pub error: Option<String>,
    pub read: bool,
    pub done: u64,
    /// A saved file that is not where it was saved any more.
    pub missing: bool,
    /// The folder that a saved file lies in, with `~` for the home folder.
    pub place: Option<String>,
    /// A secret. Its text never reaches the webview: `text` is empty.
    pub secret: bool,
    /// When a secret that is still here expires, in seconds since the Unix epoch.
    pub expires_at: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub items: Vec<ItemView>,
    /// Where files from this device are saved, with `~` for the home folder.
    pub folder: String,
    /// For a device that this one controls: whether it allows the mailbox, as its last clear answer said.
    pub granted: Option<bool>,
    /// For a device that this one controls: the last time this device asked it, and what came back.
    pub check: Option<Check>,
}

/// What the last mailbox check of a device found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// The device answered and allows the mailbox.
    Allowed,
    /// The device answered and refused: its mailbox is off for this device.
    Off,
    /// The device did not answer. `reason` says why, as an error word.
    Unreachable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub at: u64,
    pub outcome: Outcome,
    pub reason: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub party: Party,
    pub unread: usize,
    /// What turning the mailbox off would delete: items that wait for the device or are on their way.
    pub pending: usize,
    pub granted: Option<bool>,
    pub check: Option<Check>,
}

/// What the mailbox needs from the app. A test gives its own.
pub trait Host: Send + Sync + 'static {
    /// Calls a device that this one controls, and returns its answer.
    fn call(&self, device: &str, request: &Value) -> Result<Value, &'static str>;
    fn send_file(&self, device: &str, item: &str, name: &str, local: PathBuf, finish: Finish) -> Option<u64>;
    fn fetch_file(&self, device: &str, item: &str, name: &str, size: u64, part: PathBuf, finish: Finish) -> Option<u64>;
    fn stop_job(&self, job: u64);
    fn job(&self, job: u64) -> Option<(u64, u64, JobState)>;
    /// A conversation changed.
    fn changed(&self, party: &Party);
    /// A text or a whole file arrived.
    fn arrived(&self, party: &Party, item: &Item);
    /// The name of the other side, for the folder of its files.
    fn name_of(&self, party: &Party) -> Option<String>;
    /// Whether this device may write to the other side now: a device it controls, or a peer that has the mailbox.
    fn allowed(&self, party: &Party) -> bool;
    /// Whether a device that this one controls answered lately, when that is known.
    fn online(&self, _party: &Party) -> Option<bool> {
        None
    }
    /// A send to a device failed. The item says why.
    fn failed(&self, _party: &Party, _item: &Item) {}
    /// Items were deleted: the one named, or the whole conversation with `None`. What the bell keeps of them goes too.
    fn removed(&self, _party: &Party, _id: Option<&str>) {}
    /// Runs work off the caller's thread.
    fn spawn(&self, work: Box<dyn FnOnce() + Send>) {
        let _ = std::thread::Builder::new().name("mailbox".into()).spawn(work);
    }
}

/// The text of a secret, in memory only. It is wiped when it is dropped.
pub(super) struct Secret {
    pub(super) text: Zeroizing<String>,
    pub(super) until: u64,
}

/// A file that a device is sending here.
pub(super) struct Incoming {
    pub(super) peer: String,
    pub(super) item: String,
    pub(super) part: PathBuf,
    pub(super) file: File,
    pub(super) size: u64,
    pub(super) written: u64,
    pub(super) last: Instant,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) folder: Option<PathBuf>,
}

#[derive(Default)]
pub(super) struct Inner {
    pub(super) conversations: HashMap<Party, Vec<Item>>,
    pub(super) settings: Settings,
    /// Bytes done of an item that moves, by item id.
    pub(super) done: HashMap<String, u64>,
    /// The transfer job of an item, by item id.
    pub(super) jobs: HashMap<String, u64>,
    /// Items whose folder is being compressed and that were stopped meanwhile.
    pub(super) cancelled: HashSet<String>,
    pub(super) incoming: HashMap<String, Incoming>,
    pub(super) granted: HashMap<String, bool>,
    /// The last mailbox check of each device that this one controls.
    pub(super) checks: HashMap<String, Check>,
    /// When each party brought its last new items, for `MAX_PER_WINDOW`.
    pub(super) arrivals: HashMap<Party, std::collections::VecDeque<Instant>>,
    /// The texts of secrets, by item id. Nothing of them is ever written.
    pub(super) secrets: HashMap<String, Secret>,
}


pub(super) fn new_id() -> String {
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 32 lowercase hexadecimal characters.
pub fn is_id(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The text of a message: not empty, at most `MAX_TEXT` bytes, and with no control or invisible
/// characters other than line breaks and tabs.
pub fn clean_text(text: &str) -> Result<String, &'static str> {
    if text.len() > MAX_TEXT {
        return Err("mailboxTextTooLong");
    }
    let kept: String = text
        .chars()
        .filter(|c| matches!(c, '\n' | '\t') || (!c.is_control() && !crate::remote::peers::is_format(*c)))
        .collect();
    let kept = kept.trim().to_owned();
    if kept.is_empty() {
        return Err("mailboxTextEmpty");
    }
    Ok(kept)
}

/// The name that a pasted picture gets, as a screenshot of macOS is named: the local time it was pasted.
pub fn picture_name(at: chrono::NaiveDateTime) -> String {
    format!("Image {}.png", at.format("%Y-%m-%d %H.%M.%S"))
}

/// A file name from anywhere: one name, with no control or invisible characters, at most 255
/// bytes, and never `.` or `..`. Nothing usable becomes `file`.
pub fn clean_file_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| !c.is_control() && !crate::remote::peers::is_format(*c))
        .map(|c| if matches!(c, '/' | ':') { '-' } else { c })
        .collect();
    let kept = kept.trim();
    let mut out = String::new();
    for c in kept.chars() {
        if out.len() + c.len_utf8() > MAX_NAME {
            break;
        }
        out.push(c);
    }
    let out = out.trim().to_owned();
    if out.is_empty() || out == "." || out == ".." {
        "file".to_owned()
    } else {
        out
    }
}

/// The name a file from another device is saved under: never hidden, as browsers do. A name such as
/// `.zprofile` would otherwise configure a shell when the receive folder is the home folder.
pub(super) fn visible_name(name: &str) -> String {
    match name.strip_prefix('.') {
        Some(rest) => format!("_{rest}"),
        None => name.to_owned(),
    }
}

/// Overwrites every text of a JSON value that held a secret, before it is dropped.
pub(super) fn wipe(value: &mut Value) {
    use zeroize::Zeroize;
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(list) => list.iter_mut().for_each(wipe),
        Value::Object(map) => map.values_mut().for_each(wipe),
        _ => {}
    }
}

/// The reason that a failed send shows: the mailbox is off there, the device is away, or the code itself.
pub(super) fn failure_reason(code: &'static str) -> &'static str {
    match code {
        "notPermitted" => "mailboxOffThere",
        "sshUnreachable" | "sshRefused" | "sshDenied" | "sshTimeout" | "sshFailed" | "sshHostKeyChanged" | "sshHostKeyUnknown"
        | "appNotRunning" | "remoteUnavailable" | "notPaired" | "busy" | "remoteFailed" | "remoteTimeout" => "mailboxOffline",
        code => code,
    }
}

/// A device name as a folder name.
pub(super) fn folder_name(name: &str) -> String {
    let name = crate::remote::peers::clean_name(name).replace(['/', ':'], "-");
    let name = name.trim_start_matches('.').trim();
    if name.is_empty() { "Device".to_owned() } else { name.to_owned() }
}

/// A name that is free in a folder: `name`, then `name 2`, `name 3`, and so on before the extension.
pub fn free_name(folder: &Path, name: &str) -> PathBuf {
    crate::remote::transfers::unique(folder, name)
}


/// Moves a file into place, also across volumes.
pub(super) fn move_file(from: &Path, to: &Path) -> Result<(), &'static str> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::copy(from, to).map_err(|_| "filesDiskFull")?;
    let _ = fs::remove_file(from);
    Ok(())
}

