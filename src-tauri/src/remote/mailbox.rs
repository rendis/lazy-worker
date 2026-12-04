//! The mailbox between this device and another one: texts and files, in both directions.
//!
//! The device that controls (A) reaches the controlled device (B) over its session, and B never
//! connects out. A delivers to B at once. B keeps what it sends to A in an outbox, and A asks for
//! it every minute. A conversation is a `Party`: a device that this one controls, or a peer that
//! controls this one. Each one keeps texts and file metadata only: the app keeps no copy of a file
//! that arrived, and an outbox copy goes once A has it.
//!
//! Text and names from the other device are kept as text. File data moves in chunks through the
//! transfer queue and never reaches the webview.
//!
//! A secret, such as a key, is a text that lives in memory only (`Inner::secrets`), on both sides,
//! and is wiped when it is delivered, acknowledged, removed, or `SECRET_SECONDS` old. Its item on
//! disk holds no text, and no log, notification, or webview answer holds it: the person here copies
//! it to the pasteboard natively. It travels only through `mailboxPutSecret` and
//! `mailboxPollSecrets`, which an older version refuses or never sends, so it never lands in an
//! older version's files.

use super::{ensure_private_dir, files::{CHUNK, MAX_FILE_SIZE}, now, transfers::{Finish, State as JobState}};
use base64::Engine;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroizing;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// The longest text of one message, in bytes.
pub const MAX_TEXT: usize = 8 * 1024;
/// The items that a conversation keeps, and for how long.
pub const KEEP_ITEMS: usize = 200;
pub const KEEP_SECONDS: u64 = 30 * 24 * 60 * 60;
/// The items that may wait in the outbox for one device.
pub const MAX_PENDING: usize = 20;
/// How long an item waits in the outbox before it expires.
pub const OUTBOX_SECONDS: u64 = 7 * 24 * 60 * 60;
/// How often the controller asks a device for its outbox.
pub const POLL_EVERY: Duration = Duration::from_secs(60);
/// The longest file name, in bytes, as macOS allows.
const MAX_NAME: usize = 255;
/// The files or folders of one send.
pub const MAX_PATHS: usize = 20;
/// The files that one device may be sending here at once.
const MAX_INCOMING_PER_PEER: usize = 4;
/// An incoming file that receives nothing for this long ends.
const INCOMING_IDLE: Duration = Duration::from_secs(120);
/// The items that one poll may bring.
const MAX_POLL: usize = 50;
/// How long a secret lives, on the side that sends it and on the side that receives it.
pub const SECRET_SECONDS: u64 = 10 * 60;
/// The new items that one device may bring here in `RATE_WINDOW`: texts and files, sent or picked up.
/// Each one sounds and shows a banner, so a device cannot flood the person with them.
pub const MAX_PER_WINDOW: usize = 30;
const RATE_WINDOW: Duration = Duration::from_secs(60);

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

    fn file_name(&self) -> String {
        match self {
            Self::Device(id) => format!("device-{id}.json"),
            Self::Peer(id) => format!("peer-{id}.json"),
        }
    }

    fn from_file_name(name: &str) -> Option<Self> {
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
    fn active(self) -> bool {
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
    fn new(mine: bool, status: Status) -> Self {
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
struct Secret {
    text: Zeroizing<String>,
    until: u64,
}

/// A file that a device is sending here.
struct Incoming {
    peer: String,
    item: String,
    part: PathBuf,
    file: File,
    size: u64,
    written: u64,
    last: Instant,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<PathBuf>,
}

#[derive(Default)]
struct Inner {
    conversations: HashMap<Party, Vec<Item>>,
    settings: Settings,
    /// Bytes done of an item that moves, by item id.
    done: HashMap<String, u64>,
    /// The transfer job of an item, by item id.
    jobs: HashMap<String, u64>,
    /// Items whose folder is being compressed and that were stopped meanwhile.
    cancelled: HashSet<String>,
    incoming: HashMap<String, Incoming>,
    granted: HashMap<String, bool>,
    /// The last mailbox check of each device that this one controls.
    checks: HashMap<String, Check>,
    /// When each party brought its last new items, for `MAX_PER_WINDOW`.
    arrivals: HashMap<Party, std::collections::VecDeque<Instant>>,
    /// The texts of secrets, by item id. Nothing of them is ever written.
    secrets: HashMap<String, Secret>,
}

pub struct Mailbox {
    dir: PathBuf,
    home: Option<PathBuf>,
    downloads: Option<PathBuf>,
    host: Box<dyn Host>,
    inner: Mutex<Inner>,
}

fn new_id() -> String {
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
        .filter(|c| matches!(c, '\n' | '\t') || (!c.is_control() && !super::peers::is_format(*c)))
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
        .filter(|c| !c.is_control() && !super::peers::is_format(*c))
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
fn visible_name(name: &str) -> String {
    match name.strip_prefix('.') {
        Some(rest) => format!("_{rest}"),
        None => name.to_owned(),
    }
}

/// Overwrites every text of a JSON value that held a secret, before it is dropped.
fn wipe(value: &mut Value) {
    use zeroize::Zeroize;
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(list) => list.iter_mut().for_each(wipe),
        Value::Object(map) => map.values_mut().for_each(wipe),
        _ => {}
    }
}

/// The reason that a failed send shows: the mailbox is off there, the device is away, or the code itself.
fn failure_reason(code: &'static str) -> &'static str {
    match code {
        "notPermitted" => "mailboxOffThere",
        "sshUnreachable" | "sshRefused" | "sshDenied" | "sshTimeout" | "sshFailed" | "sshHostKeyChanged" | "sshHostKeyUnknown"
        | "appNotRunning" | "remoteUnavailable" | "notPaired" | "busy" | "remoteFailed" | "remoteTimeout" => "mailboxOffline",
        code => code,
    }
}

/// A device name as a folder name.
fn folder_name(name: &str) -> String {
    let name = super::peers::clean_name(name).replace(['/', ':'], "-");
    let name = name.trim_start_matches('.').trim();
    if name.is_empty() { "Device".to_owned() } else { name.to_owned() }
}

/// A name that is free in a folder: `name`, then `name 2`, `name 3`, and so on before the extension.
pub fn free_name(folder: &Path, name: &str) -> PathBuf {
    super::transfers::unique(folder, name)
}

/// Marks a file that came from another device, so macOS checks it when it opens.
fn quarantine(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return };
        let value = format!("0081;{:08x};Lazy Worker;", now());
        let name = c"com.apple.quarantine";
        // SAFETY: both strings end with NUL and live for the call, and the value is `len` bytes.
        unsafe {
            libc::setxattr(path.as_ptr(), name.as_ptr(), value.as_ptr().cast(), value.len(), 0, 0);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = path;
}

/// A copy that shares the blocks of the original on APFS, or a plain copy elsewhere.
fn snapshot(from: &Path, to: &Path) -> Result<(), &'static str> {
    let cloned = crate::spawn::command("/bin/cp")
        .arg("-c")
        .arg(from)
        .arg(to)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if cloned {
        return Ok(());
    }
    let _ = fs::remove_file(to);
    fs::copy(from, to).map(|_| ()).map_err(|_| "mailboxCopyFailed")
}

/// Compresses a folder into `zip`, keeping the folder itself, as Finder does.
fn compress(folder: &Path, zip: &Path) -> Result<(), &'static str> {
    let done = crate::spawn::command("/usr/bin/ditto")
        .args(["-c", "-k", "--keepParent"])
        .arg(folder)
        .arg(zip)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if done { Ok(()) } else { Err("mailboxCompressFailed") }
}

/// Moves a file into place, also across volumes.
fn move_file(from: &Path, to: &Path) -> Result<(), &'static str> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::copy(from, to).map_err(|_| "filesDiskFull")?;
    let _ = fs::remove_file(from);
    Ok(())
}

impl Mailbox {
    /// Opens the mailbox in `dir` and reads every conversation. Work that a restart cut short ends as failed.
    pub fn open(dir: PathBuf, home: Option<PathBuf>, downloads: Option<PathBuf>, host: impl Host) -> Result<Arc<Self>, &'static str> {
        ensure_private_dir(&dir)?;
        let mut inner = Inner::default();
        if let Ok(data) = fs::read(dir.join("settings.json")) {
            inner.settings = serde_json::from_slice(&data).unwrap_or_default();
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(party) = name.to_str().and_then(Party::from_file_name) else { continue };
                let Ok(data) = fs::read(entry.path()) else { continue };
                let Ok(mut items) = serde_json::from_slice::<Vec<Item>>(&data) else { continue };
                for item in &mut items {
                    // The text of a secret lived in the memory of the run that ended.
                    if item.secret {
                        item.text = None;
                        if !matches!(item.status, Status::Delivered | Status::Expired | Status::Stopped) {
                            item.status = Status::Expired;
                            item.error = None;
                        }
                        continue;
                    }
                    match item.status {
                        Status::PickingUp => item.status = Status::Waiting,
                        status if status.active() => {
                            item.status = Status::Failed;
                            item.error = Some("mailboxInterrupted".into());
                        }
                        _ => {}
                    }
                }
                inner.conversations.insert(party, items);
            }
        }
        // Partial files of a run that ended go.
        let _ = fs::remove_dir_all(dir.join("incoming"));
        let _ = fs::remove_dir_all(dir.join("zips"));
        Ok(Arc::new(Self { dir, home, downloads, host: Box::new(host), inner: Mutex::new(inner) }))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn save(&self, inner: &Inner, party: &Party) {
        let path = self.dir.join(party.file_name());
        let Some(items) = inner.conversations.get(party) else {
            let _ = fs::remove_file(path);
            return;
        };
        let Ok(data) = serde_json::to_vec(items) else { return };
        let temp = self.dir.join(format!(".{}.tmp", party.file_name()));
        let written = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temp)
            .and_then(|mut file| file.write_all(&data).and_then(|()| file.sync_all()));
        if written.is_ok() {
            let _ = fs::rename(&temp, &path);
        } else {
            let _ = fs::remove_file(&temp);
        }
    }

    /// Keeps the last `KEEP_ITEMS` items of the last `KEEP_SECONDS`. Work in progress and the outbox stay.
    fn trim(items: &mut Vec<Item>, at: u64) {
        let keep = |item: &Item| item.status.active() || item.status == Status::Waiting;
        items.retain(|item| keep(item) || at.saturating_sub(item.at) <= KEEP_SECONDS);
        while items.len() > KEEP_ITEMS {
            let Some(index) = items.iter().position(|item| !keep(item)) else { break };
            let gone = items.remove(index);
            Self::drop_owned(&gone);
        }
    }

    fn drop_owned(item: &Item) {
        if item.owned {
            if let Some(path) = &item.path {
                let _ = fs::remove_file(path);
                if let Some(parent) = path.parent() {
                    let _ = fs::remove_dir(parent);
                }
            }
        }
    }

    /// Changes an item and saves the conversation. Returns the item as it is now.
    fn change(&self, party: &Party, id: &str, edit: impl FnOnce(&mut Item)) -> Option<Item> {
        let mut inner = self.lock();
        let item = inner.conversations.get_mut(party)?.iter_mut().find(|item| item.id == id)?;
        edit(item);
        let item = item.clone();
        self.save(&inner, party);
        drop(inner);
        self.host.changed(party);
        Some(item)
    }

    fn add(&self, party: &Party, item: Item) {
        let mut inner = self.lock();
        let items = inner.conversations.entry(party.clone()).or_default();
        items.push(item);
        Self::trim(items, now());
        self.save(&inner, party);
        drop(inner);
        self.host.changed(party);
    }

    /// Where files from a device are saved.
    fn receive_folder(&self, inner: &Inner, party: &Party) -> Option<PathBuf> {
        if let Some(folder) = &inner.settings.folder {
            return Some(folder.clone());
        }
        let name = self.host.name_of(party).unwrap_or_default();
        Some(self.downloads.as_ref()?.join("Lazy Worker").join(folder_name(&name)))
    }

    fn shown(&self, path: &Path) -> String {
        match &self.home {
            Some(home) => match path.strip_prefix(home) {
                Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
                Ok(rest) => format!("~/{}", rest.display()),
                Err(_) => path.display().to_string(),
            },
            None => path.display().to_string(),
        }
    }

    // ----- What the webview asks -----

    pub fn conversation(&self, party: &Party) -> Conversation {
        self.expire_secrets(now());
        let inner = self.lock();
        let items = inner.conversations.get(party).map(Vec::as_slice).unwrap_or_default();
        let views = items
            .iter()
            .map(|item| {
                let job = inner.jobs.get(&item.id).and_then(|job| self.host.job(*job));
                let done = job.map(|(done, _, _)| done).or_else(|| inner.done.get(&item.id).copied()).unwrap_or(0);
                // A send that waits for the queue says so.
                let status = match (item.status, job) {
                    (Status::Sending, Some((_, _, JobState::Queued))) => Status::Queued,
                    (status, _) => status,
                };
                let saved = item.status == Status::Saved;
                let missing = saved && item.path.as_ref().is_none_or(|path| fs::symlink_metadata(path).is_err());
                let place = if saved { item.path.as_ref().and_then(|path| path.parent()).map(|parent| self.shown(parent)) } else { None };
                ItemView {
                    id: item.id.clone(),
                    at: item.at,
                    mine: item.mine,
                    text: if item.secret { None } else { item.text.clone() },
                    name: item.name.clone(),
                    size: item.size,
                    folder: item.folder,
                    status,
                    error: item.error.clone(),
                    read: item.read,
                    done,
                    missing,
                    place,
                    secret: item.secret,
                    expires_at: if item.secret { inner.secrets.get(&item.id).map(|secret| secret.until) } else { None },
                }
            })
            .collect();
        let folder = self.receive_folder(&inner, party).map(|folder| self.shown(&folder)).unwrap_or_default();
        let check = match party {
            Party::Device(id) => inner.checks.get(id).copied(),
            Party::Peer(_) => None,
        };
        let granted = match party {
            Party::Device(id) => inner.granted.get(id).copied(),
            Party::Peer(_) => None,
        };
        Conversation { items: views, folder, granted, check }
    }

    pub fn summary(&self) -> Vec<Summary> {
        let inner = self.lock();
        let mut parties: Vec<Party> = inner.conversations.keys().cloned().collect();
        for id in inner.granted.keys().chain(inner.checks.keys()) {
            let party = Party::Device(id.clone());
            if !parties.contains(&party) {
                parties.push(party);
            }
        }
        parties
            .into_iter()
            .map(|party| Summary {
                unread: inner.conversations.get(&party).map_or(0, |items| items.iter().filter(|item| !item.read).count()),
                pending: inner.conversations.get(&party).map_or(0, |items| {
                    items.iter().filter(|item| item.status == Status::Waiting || item.status.active()).count()
                }),
                granted: match &party {
                    Party::Device(id) => inner.granted.get(id).copied(),
                    Party::Peer(_) => None,
                },
                check: match &party {
                    Party::Device(id) => inner.checks.get(id).copied(),
                    Party::Peer(_) => None,
                },
                party,
            })
            .collect()
    }

    pub fn mark_read(&self, party: &Party) {
        let mut inner = self.lock();
        let Some(items) = inner.conversations.get_mut(party) else { return };
        let mut changed = false;
        for item in items.iter_mut().filter(|item| !item.read) {
            item.read = true;
            changed = true;
        }
        if changed {
            self.save(&inner, party);
            drop(inner);
            self.host.changed(party);
        }
    }

    pub fn set_folder(&self, folder: Option<String>) -> Result<(), &'static str> {
        let folder = match folder {
            Some(text) => {
                let path = PathBuf::from(&text);
                if !path.is_absolute() || text.contains('\0') || !path.is_dir() {
                    return Err("filesNotFolder");
                }
                Some(path)
            }
            None => None,
        };
        let mut inner = self.lock();
        inner.settings.folder = folder;
        let data = serde_json::to_vec(&inner.settings).map_err(|_| "saveFailed")?;
        let path = self.dir.join("settings.json");
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .and_then(|mut file| file.write_all(&data))
            .map_err(|_| "saveFailed")?;
        let parties: Vec<Party> = inner.conversations.keys().cloned().collect();
        drop(inner);
        for party in &parties {
            self.host.changed(party);
        }
        Ok(())
    }

    /// The file of an item, for open and reveal: a saved file that is still there.
    pub fn file_of(&self, party: &Party, id: &str) -> Result<PathBuf, &'static str> {
        let inner = self.lock();
        let item = inner.conversations.get(party).and_then(|items| items.iter().find(|item| item.id == id)).ok_or("mailboxUnknown")?;
        let path = item.path.clone().filter(|_| item.status == Status::Saved).ok_or("mailboxUnknown")?;
        if !path.is_absolute() || fs::symlink_metadata(&path).is_err() {
            return Err("mailboxMissing");
        }
        Ok(path)
    }

    /// Why a send to a device would fail now, from what this device last heard: the mailbox is off there, or the device is away.
    fn blocked(&self, party: &Party) -> Option<&'static str> {
        let Party::Device(device) = party else { return None };
        if self.lock().granted.get(device) == Some(&false) {
            return Some("notPermitted");
        }
        (self.host.online(party) == Some(false)).then_some("sshUnreachable")
    }

    /// Notes what a device said about its mailbox, and tells the window when it changed.
    fn set_granted(&self, device: &str, granted: bool) {
        self.note_check(device, if granted { Outcome::Allowed } else { Outcome::Off }, None);
    }

    /// Keeps the last check of a device. Only a clear answer (allowed or off) changes whether it allows the
    /// mailbox: a device that did not answer keeps what it said last, and the check says it was not reached.
    fn note_check(&self, device: &str, outcome: Outcome, reason: Option<&'static str>) {
        {
            let mut inner = self.lock();
            match outcome {
                Outcome::Allowed => {
                    inner.granted.insert(device.to_owned(), true);
                }
                Outcome::Off => {
                    inner.granted.insert(device.to_owned(), false);
                }
                Outcome::Unreachable => {}
            }
            inner.checks.insert(device.to_owned(), Check { at: now(), outcome, reason });
        }
        // The time of the check moves on too, so the window and the row read it again.
        self.host.changed(&Party::Device(device.to_owned()));
    }

    /// A send to a device ended badly. A refusal means the mailbox is off there; a link error means the device is away.
    fn failed(&self, party: &Party, id: &str, code: &'static str) {
        let reason = failure_reason(code);
        if let Party::Device(device) = party {
            match reason {
                "mailboxOffThere" => self.set_granted(device, false),
                "mailboxOffline" => self.note_check(device, Outcome::Unreachable, Some(code)),
                _ => {}
            }
        }
        if let Some(item) = self.change(party, id, |item| {
            item.status = Status::Failed;
            item.error = Some(reason.to_owned());
        }) {
            self.host.failed(party, &item);
        }
    }

    pub fn send_text(self: &Arc<Self>, party: &Party, text: &str) -> Result<(), &'static str> {
        self.send(party, text, false)
    }

    /// Sends a secret: its text stays in memory only, and expires after `SECRET_SECONDS`.
    pub fn send_secret(self: &Arc<Self>, party: &Party, text: &str) -> Result<(), &'static str> {
        self.send(party, text, true)
    }

    /// Makes an item hold a text, or a secret whose text goes to memory only.
    fn hold(&self, item: &mut Item, text: String, secret: bool) {
        if secret {
            item.secret = true;
            let until = now() + SECRET_SECONDS;
            self.lock().secrets.insert(item.id.clone(), Secret { text: Zeroizing::new(text), until });
        } else {
            item.text = Some(text);
        }
    }

    fn send(self: &Arc<Self>, party: &Party, text: &str, secret: bool) -> Result<(), &'static str> {
        if !self.host.allowed(party) {
            return Err("notPermitted");
        }
        let text = clean_text(text)?;
        match party {
            Party::Device(device) => {
                let mut item = Item::new(true, Status::Sending);
                self.hold(&mut item, text, secret);
                let id = item.id.clone();
                self.add(party, item);
                // What this device knows already decides at once, so the item never looks pending for nothing.
                match self.blocked(party) {
                    Some(code) => self.failed(party, &id, code),
                    None => self.deliver_text(device.clone(), id),
                }
            }
            Party::Peer(_) => {
                self.check_room(party)?;
                let mut item = Item::new(true, Status::Waiting);
                self.hold(&mut item, text, secret);
                self.add(party, item);
            }
        }
        Ok(())
    }

    fn deliver_text(self: &Arc<Self>, device: String, id: String) {
        let this = self.clone();
        self.host.spawn(Box::new(move || {
            let party = Party::Device(device.clone());
            let item = this.lock().conversations.get(&party).and_then(|items| items.iter().find(|item| item.id == id)).cloned();
            let Some(item) = item else { return };
            let request = if item.secret {
                let text = this.lock().secrets.get(&id).map(|secret| secret.text.clone());
                let Some(text) = text else {
                    this.failed(&party, &id, "mailboxSecretGone");
                    return;
                };
                json!({ "command": "mailboxPutSecret", "args": { "id": id, "text": text.as_str() } })
            } else {
                let Some(text) = item.text else { return };
                json!({ "command": "mailboxPut", "args": { "id": id, "text": text } })
            };
            let mut request = request;
            let outcome = this.host.call(&device, &request);
            wipe(&mut request);
            match outcome {
                Ok(_) | Err("mailboxDuplicate") => {
                    this.set_granted(&device, true);
                    this.change(&party, &id, |item| {
                        item.status = Status::Delivered;
                        item.error = None;
                    });
                    // The other device has it now, so this one keeps nothing of it.
                    this.lock().secrets.remove(&id);
                }
                // An older version does not know the request, and never gets the secret.
                Err("badRequest") if item.secret => this.failed(&party, &id, "mailboxSecretUnsupported"),
                Err(code) => this.failed(&party, &id, code),
            }
        }));
    }

    fn check_room(&self, party: &Party) -> Result<(), &'static str> {
        let inner = self.lock();
        let pending = inner
            .conversations
            .get(party)
            .map_or(0, |items| items.iter().filter(|item| item.mine && (item.status == Status::Waiting || item.status.active())).count());
        if pending >= MAX_PENDING { Err("mailboxFull") } else { Ok(()) }
    }

    /// Sends files and folders that the person chose here. A folder is compressed first.
    pub fn send_paths(self: &Arc<Self>, party: &Party, paths: &[String]) -> Result<(), &'static str> {
        if !self.host.allowed(party) {
            return Err("notPermitted");
        }
        if paths.is_empty() || paths.len() > MAX_PATHS {
            return Err("filesTooMany");
        }
        let mut chosen = Vec::new();
        for text in paths {
            let path = PathBuf::from(text);
            if !path.is_absolute() || text.contains('\0') {
                return Err("filesPathInvalid");
            }
            let meta = fs::metadata(&path).map_err(|_| "filesNotFound")?;
            if meta.is_file() && meta.len() > MAX_FILE_SIZE {
                return Err("filesTooLarge");
            }
            if !meta.is_file() && !meta.is_dir() {
                return Err("filesNotRegular");
            }
            chosen.push((path, meta));
        }
        if let Party::Peer(_) = party {
            let inner = self.lock();
            let pending = inner
                .conversations
                .get(party)
                .map_or(0, |items| items.iter().filter(|item| item.mine && (item.status == Status::Waiting || item.status.active())).count());
            if pending + chosen.len() > MAX_PENDING {
                return Err("mailboxFull");
            }
        }
        let blocked = self.blocked(party);
        for (path, meta) in chosen {
            let base = path.file_name().map(|name| clean_file_name(&name.to_string_lossy())).unwrap_or_else(|| "file".into());
            let mut item = Item::new(true, Status::Queued);
            if let Some(code) = blocked {
                // Nothing goes, and nothing is compressed for nothing. Try again starts from the chosen file or folder.
                item.folder = meta.is_dir();
                item.name = Some(if meta.is_dir() { clean_file_name(&format!("{base}.zip")) } else { base });
                item.size = if meta.is_dir() { 0 } else { meta.len() };
                item.path = Some(path);
                let id = item.id.clone();
                self.add(party, item);
                self.failed(party, &id, code);
                continue;
            }
            if meta.is_dir() {
                item.folder = true;
                item.status = Status::Compressing;
                item.name = Some(clean_file_name(&format!("{base}.zip")));
                let id = item.id.clone();
                self.add(party, item);
                self.compress_then(party.clone(), id, path);
            } else {
                item.name = Some(base);
                item.size = meta.len();
                let id = item.id.clone();
                self.add(party, item);
                self.ready(party.clone(), id, path, false);
            }
        }
        Ok(())
    }

    /// Sends what the person pasted here, read from the clipboard and never from the webview:
    /// the files and folders copied, as `send_paths` sends them, or else a picture as a PNG file.
    /// It answers what went, so a paste of text alone can go into the field.
    pub fn paste(self: &Arc<Self>, party: &Party, clipboard: &dyn crate::platform::Clipboard, at: chrono::NaiveDateTime) -> Result<Value, &'static str> {
        if !self.host.allowed(party) {
            return Err("notPermitted");
        }
        let files = clipboard.pasted_files();
        if !files.is_empty() {
            let paths: Vec<String> = files.iter().map(|path| path.to_str().map(str::to_owned).ok_or("filesPathInvalid")).collect::<Result<_, _>>()?;
            self.send_paths(party, &paths)?;
            return Ok(json!({ "sent": "files", "count": paths.len() }));
        }
        match clipboard.pasted_image_png() {
            Some(png) => {
                self.send_picture(party, &picture_name(at), &png)?;
                Ok(json!({ "sent": "image", "count": 1 }))
            }
            None => Ok(json!({ "sent": "none", "count": 0 })),
        }
    }

    /// Sends a pasted picture. Its file is the mailbox's own, as a zip is: it goes when the item
    /// is delivered, removed, or cleared, and with the `zips` folder at launch.
    fn send_picture(self: &Arc<Self>, party: &Party, name: &str, png: &[u8]) -> Result<(), &'static str> {
        if png.len() as u64 > MAX_FILE_SIZE {
            return Err("filesTooLarge");
        }
        if let Party::Peer(_) = party {
            self.check_room(party)?;
        }
        let mut item = Item::new(true, Status::Queued);
        let zips = self.dir.join("zips");
        let dir = zips.join(&item.id);
        ensure_private_dir(&zips)?;
        ensure_private_dir(&dir)?;
        let path = dir.join(name);
        let written = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .and_then(|mut file| file.write_all(png));
        if written.is_err() {
            let _ = fs::remove_dir_all(&dir);
            return Err("mailboxCopyFailed");
        }
        item.name = Some(name.to_owned());
        item.size = png.len() as u64;
        let id = item.id.clone();
        if let Some(code) = self.blocked(party) {
            item.path = Some(path);
            item.owned = true;
            self.add(party, item);
            self.failed(party, &id, code);
            return Ok(());
        }
        self.add(party, item);
        self.ready(party.clone(), id, path, true);
        Ok(())
    }

    fn compress_then(self: &Arc<Self>, party: Party, id: String, folder: PathBuf) {
        let this = self.clone();
        self.host.spawn(Box::new(move || {
            let outcome = (|| {
                let dir = this.dir.join("zips").join(&id);
                ensure_private_dir(&this.dir.join("zips"))?;
                ensure_private_dir(&dir)?;
                let name = this.lock().conversations.get(&party).and_then(|items| items.iter().find(|item| item.id == id)).and_then(|item| item.name.clone()).unwrap_or_else(|| "folder.zip".into());
                let zip = dir.join(&name);
                compress(&folder, &zip)?;
                let size = fs::metadata(&zip).map_err(|_| "mailboxCompressFailed")?.len();
                if size > MAX_FILE_SIZE {
                    let _ = fs::remove_dir_all(&dir);
                    return Err("filesTooLarge");
                }
                Ok((zip, size))
            })();
            let stopped = this.lock().cancelled.remove(&id);
            match outcome {
                Ok((zip, _)) if stopped => {
                    if let Some(parent) = zip.parent() {
                        let _ = fs::remove_dir_all(parent);
                    }
                }
                Ok((zip, size)) => {
                    this.change(&party, &id, |item| item.size = size);
                    this.ready(party, id, zip, true);
                }
                Err(code) => {
                    this.change(&party, &id, |item| {
                        item.status = Status::Failed;
                        item.error = Some(code.to_owned());
                    });
                }
            }
        }));
    }

    /// A file is ready to go: to the transfer queue for a device, or into the outbox for a peer.
    fn ready(self: &Arc<Self>, party: Party, id: String, path: PathBuf, owned: bool) {
        match &party {
            Party::Device(device) => {
                // The status is set before the job is queued, so a job that ends at once is not overwritten.
                self.change(&party, &id, |item| {
                    item.path = Some(path.clone());
                    item.owned = owned;
                    item.status = Status::Sending;
                    item.error = None;
                });
                let name = self.lock().conversations.get(&party).and_then(|items| items.iter().find(|item| item.id == id)).and_then(|item| item.name.clone()).unwrap_or_default();
                let this = self.clone();
                let (finish_party, finish_id) = (party.clone(), id.clone());
                let finish: Finish = Box::new(move |outcome| this.sent(&finish_party, &finish_id, outcome));
                match self.host.send_file(device, &id, &name, path, finish) {
                    Some(job) => {
                        let mut inner = self.lock();
                        // A job that ended already left nothing to follow.
                        let moving = inner.conversations.get(&party).and_then(|items| items.iter().find(|item| item.id == id)).is_some_and(|item| item.status == Status::Sending);
                        if moving {
                            inner.jobs.insert(id.clone(), job);
                        }
                    }
                    None => {
                        self.change(&party, &id, |item| {
                            item.status = Status::Failed;
                            item.error = Some("workerUnavailable".into());
                        });
                    }
                }
            }
            Party::Peer(peer) => {
                let outcome = (|| -> Result<(PathBuf, u64), &'static str> {
                    let outbox = self.dir.join("outbox");
                    ensure_private_dir(&outbox)?;
                    ensure_private_dir(&outbox.join(peer))?;
                    let folder = outbox.join(peer).join(&id);
                    ensure_private_dir(&folder)?;
                    let name = path.file_name().map(|name| clean_file_name(&name.to_string_lossy())).unwrap_or_else(|| "file".into());
                    let copy = folder.join(name);
                    if owned {
                        move_file(&path, &copy)?;
                        if let Some(parent) = path.parent() {
                            let _ = fs::remove_dir(parent);
                        }
                    } else {
                        snapshot(&path, &copy)?;
                    }
                    let _ = fs::set_permissions(&copy, fs::Permissions::from_mode(0o600));
                    let size = fs::metadata(&copy).map_err(|_| "mailboxCopyFailed")?.len();
                    Ok((copy, size))
                })();
                self.change(&party, &id, |item| match outcome {
                    Ok((copy, size)) => {
                        item.path = Some(copy);
                        item.owned = true;
                        item.size = size;
                        item.status = Status::Waiting;
                        item.at = now();
                    }
                    Err(code) => {
                        item.status = Status::Failed;
                        item.error = Some(code.to_owned());
                    }
                });
            }
        }
    }

    /// A send to a device ended.
    fn sent(self: &Arc<Self>, party: &Party, id: &str, outcome: Result<(), &'static str>) {
        self.lock().jobs.remove(id);
        let delivered = matches!(outcome, Ok(()) | Err("mailboxDuplicate"));
        // A zip that went is not needed here any more. It goes before the item says delivered.
        if delivered {
            let owned = self.lock().conversations.get(party).and_then(|items| items.iter().find(|item| item.id == id)).filter(|item| item.owned).cloned();
            if let Some(item) = owned {
                Self::drop_owned(&item);
            }
        }
        match outcome {
            Ok(()) | Err("mailboxDuplicate") => {
                if let Party::Device(device) = party {
                    self.set_granted(device, true);
                }
                self.change(party, id, |item| {
                    item.status = Status::Delivered;
                    item.error = None;
                    if item.owned {
                        item.path = None;
                        item.owned = false;
                    }
                });
            }
            Err("stopped") => {
                self.change(party, id, |item| item.status = Status::Stopped);
            }
            Err(code) => self.failed(party, id, code),
        }
    }

    /// Stops an item that moves, or takes one back from the outbox.
    pub fn cancel(&self, party: &Party, id: &str) -> Result<(), &'static str> {
        let (status, job) = {
            let inner = self.lock();
            let item = inner.conversations.get(party).and_then(|items| items.iter().find(|item| item.id == id)).ok_or("mailboxUnknown")?;
            (item.status, inner.jobs.get(id).copied())
        };
        match status {
            Status::Compressing => {
                self.lock().cancelled.insert(id.to_owned());
                self.change(party, id, |item| item.status = Status::Stopped);
            }
            Status::Waiting | Status::PickingUp => {
                let item = self.change(party, id, |item| item.status = Status::Stopped);
                if let Some(item) = item {
                    Self::drop_owned(&item);
                }
            }
            Status::Arriving if matches!(party, Party::Peer(_)) => {
                let taken: Vec<Incoming> = {
                    let mut inner = self.lock();
                    let ids: Vec<String> = inner.incoming.iter().filter(|(_, up)| up.item == id).map(|(key, _)| key.clone()).collect();
                    ids.iter().filter_map(|key| inner.incoming.remove(key)).collect()
                };
                for upload in taken {
                    let _ = fs::remove_file(&upload.part);
                }
                self.change(party, id, |item| item.status = Status::Stopped);
            }
            _ => match job {
                Some(job) => self.host.stop_job(job),
                None if status.active() => {
                    self.change(party, id, |item| item.status = Status::Stopped);
                }
                None => {}
            },
        }
        Ok(())
    }

    /// Tries an item again: a text or file of mine that did not go, or a file that did not arrive.
    pub fn retry(self: &Arc<Self>, party: &Party, id: &str) -> Result<(), &'static str> {
        let item = {
            let inner = self.lock();
            inner.conversations.get(party).and_then(|items| items.iter().find(|item| item.id == id)).cloned().ok_or("mailboxUnknown")?
        };
        if !matches!(item.status, Status::Failed | Status::Stopped) {
            return Err("mailboxBusy");
        }
        let Party::Device(device) = party else {
            return Err("mailboxBusy");
        };
        if item.mine {
            if item.text.is_some() || item.secret {
                self.change(party, id, |item| {
                    item.status = Status::Sending;
                    item.error = None;
                });
                self.deliver_text(device.clone(), id.to_owned());
                return Ok(());
            }
            let path = item.path.clone().filter(|path| path.exists()).ok_or("filesNotFound")?;
            // A folder that never went was never compressed.
            if path.is_dir() {
                self.change(party, id, |item| {
                    item.status = Status::Compressing;
                    item.error = None;
                });
                self.compress_then(party.clone(), id.to_owned(), path);
            } else {
                self.ready(party.clone(), id.to_owned(), path, item.owned);
            }
            Ok(())
        } else {
            let remote = item.remote.clone().ok_or("mailboxUnknown")?;
            self.fetch(device, &item.id, &remote, item.name.as_deref().unwrap_or("file"), item.size)
        }
    }

    pub fn remove(&self, party: &Party, id: &str) -> Result<(), &'static str> {
        let _ = self.cancel(party, id);
        let mut inner = self.lock();
        let items = inner.conversations.get_mut(party).ok_or("mailboxUnknown")?;
        let index = items.iter().position(|item| item.id == id).ok_or("mailboxUnknown")?;
        let gone = items.remove(index);
        Self::drop_owned(&gone);
        inner.secrets.remove(&gone.id);
        self.save(&inner, party);
        drop(inner);
        self.host.removed(party, Some(id));
        self.host.changed(party);
        Ok(())
    }

    /// Empties a conversation. Work in progress stops, and the outbox copies go.
    pub fn clear(&self, party: &Party) {
        let ids: Vec<String> = self.lock().conversations.get(party).map(|items| items.iter().map(|item| item.id.clone()).collect()).unwrap_or_default();
        for id in &ids {
            let _ = self.cancel(party, id);
        }
        let mut inner = self.lock();
        if let Some(items) = inner.conversations.remove(party) {
            for item in &items {
                Self::drop_owned(item);
                inner.secrets.remove(&item.id);
            }
        }
        self.save(&inner, party);
        drop(inner);
        self.host.removed(party, None);
        self.host.changed(party);
    }

    /// A peer lost the mailbox: what waits for it, and what it is sending here, goes.
    pub fn revoke_peer(&self, peer: &str) {
        let party = Party::Peer(peer.to_owned());
        let taken: Vec<Incoming> = {
            let mut inner = self.lock();
            let ids: Vec<String> = inner.incoming.iter().filter(|(_, up)| up.peer == peer).map(|(key, _)| key.clone()).collect();
            ids.iter().filter_map(|key| inner.incoming.remove(key)).collect()
        };
        for upload in &taken {
            let _ = fs::remove_file(&upload.part);
        }
        let mut inner = self.lock();
        if let Some(items) = inner.conversations.get_mut(&party) {
            items.retain(|item| {
                let pending = item.mine && (item.status == Status::Waiting || item.status == Status::PickingUp || item.status.active());
                if pending {
                    Self::drop_owned(item);
                }
                !pending
            });
            for item in items.iter_mut().filter(|item| item.status == Status::Arriving) {
                item.status = Status::Failed;
                item.error = Some("notPermitted".into());
            }
        }
        Self::collect_secrets(&mut inner);
        self.save(&inner, &party);
        drop(inner);
        let _ = fs::remove_dir_all(self.dir.join("outbox").join(peer));
        self.host.changed(&party);
    }

    /// A conversation ends with its device: everything of it goes.
    pub fn forget(&self, party: &Party) {
        if let Party::Peer(peer) = party {
            self.revoke_peer(peer);
        }
        let jobs: Vec<u64> = {
            let inner = self.lock();
            inner.conversations.get(party).map(|items| items.iter().filter_map(|item| inner.jobs.get(&item.id).copied()).collect()).unwrap_or_default()
        };
        for job in jobs {
            self.host.stop_job(job);
        }
        self.clear(party);
        if let Party::Device(id) = party {
            let mut inner = self.lock();
            inner.granted.remove(id);
            inner.checks.remove(id);
        }
    }

    /// Counts a new item from a party, or refuses it when the party brought `MAX_PER_WINDOW` in the last `RATE_WINDOW`.
    fn admit(&self, party: &Party) -> Result<(), &'static str> {
        let mut inner = self.lock();
        let at = Instant::now();
        let times = inner.arrivals.entry(party.clone()).or_default();
        while times.front().is_some_and(|first| at.duration_since(*first) >= RATE_WINDOW) {
            times.pop_front();
        }
        if times.len() >= MAX_PER_WINDOW {
            return Err("mailboxTooMany");
        }
        times.push_back(at);
        Ok(())
    }

    // ----- What a device that controls this one asks -----

    /// A text from a peer.
    pub fn put(&self, peer: &str, id: &str, text: &str) -> Result<Value, &'static str> {
        self.put_item(peer, id, text, false)
    }

    /// A secret from a peer. It stays in memory only.
    pub fn put_secret(&self, peer: &str, id: &str, text: &str) -> Result<Value, &'static str> {
        self.put_item(peer, id, text, true)
    }

    fn put_item(&self, peer: &str, id: &str, text: &str, secret: bool) -> Result<Value, &'static str> {
        if !is_id(id) {
            return Err("badRequest");
        }
        let text = clean_text(text)?;
        let party = Party::Peer(peer.to_owned());
        if self.known(&party, id) {
            return Err("mailboxDuplicate");
        }
        self.admit(&party)?;
        let mut item = Item::new(false, Status::Received);
        item.remote = Some(id.to_owned());
        self.hold(&mut item, text, secret);
        self.add(&party, item.clone());
        self.host.arrived(&party, &item);
        Ok(Value::Null)
    }

    /// True when an item from the other side with this id is here already.
    fn known(&self, party: &Party, remote: &str) -> bool {
        self.lock().conversations.get(party).is_some_and(|items| {
            items.iter().any(|item| item.remote.as_deref() == Some(remote) && matches!(item.status, Status::Saved | Status::Received))
        })
    }

    /// A peer begins to send a file.
    pub fn begin(&self, peer: &str, id: &str, name: &str, size: u64) -> Result<Value, &'static str> {
        if !is_id(id) || name.len() > 4 * MAX_NAME {
            return Err("badRequest");
        }
        if size > MAX_FILE_SIZE {
            return Err("filesTooLarge");
        }
        let party = Party::Peer(peer.to_owned());
        if self.known(&party, id) {
            return Err("mailboxDuplicate");
        }
        let incoming = self.dir.join("incoming");
        ensure_private_dir(&incoming)?;
        let upload = new_id();
        let part = incoming.join(format!("{upload}.part"));
        {
            let inner = self.lock();
            if inner.incoming.values().filter(|up| up.peer == peer).count() >= MAX_INCOMING_PER_PEER {
                return Err("mailboxBusy");
            }
        }
        self.admit(&party)?;
        let file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&part).map_err(|_| "filesDenied")?;
        // A send that broke and begins again replaces its old partial file.
        let stale: Vec<Incoming> = {
            let mut inner = self.lock();
            let items = inner.conversations.get(&party).map(|items| items.iter().filter(|item| item.remote.as_deref() == Some(id)).map(|item| item.id.clone()).collect::<Vec<_>>()).unwrap_or_default();
            let keys: Vec<String> = inner.incoming.iter().filter(|(_, up)| up.peer == peer && items.contains(&up.item)).map(|(key, _)| key.clone()).collect();
            keys.iter().filter_map(|key| inner.incoming.remove(key)).collect()
        };
        for upload in stale {
            let _ = fs::remove_file(&upload.part);
        }
        // An item that failed before comes back as the same item.
        let existing = self.lock().conversations.get(&party).and_then(|items| items.iter().find(|item| item.remote.as_deref() == Some(id)).map(|item| item.id.clone()));
        let item_id = match existing {
            Some(item_id) => {
                self.change(&party, &item_id, |item| {
                    item.status = Status::Arriving;
                    item.error = None;
                    item.size = size;
                });
                item_id
            }
            None => {
                let mut item = Item::new(false, Status::Arriving);
                item.remote = Some(id.to_owned());
                item.name = Some(clean_file_name(name));
                item.size = size;
                let item_id = item.id.clone();
                self.add(&party, item);
                item_id
            }
        };
        let mut inner = self.lock();
        inner.done.insert(item_id.clone(), 0);
        inner.incoming.insert(upload.clone(), Incoming { peer: peer.to_owned(), item: item_id, part, file, size, written: 0, last: Instant::now() });
        Ok(json!({ "uploadId": upload }))
    }

    pub fn write(&self, peer: &str, upload: &str, offset: u64, data: &str) -> Result<Value, &'static str> {
        if data.len() > 4 * CHUNK / 3 + 8 {
            return Err("badRequest");
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "badRequest")?;
        let mut inner = self.lock();
        let incoming = inner.incoming.get_mut(upload).filter(|up| up.peer == peer).ok_or("mailboxUnknown")?;
        if offset != incoming.written || bytes.len() > CHUNK || incoming.written + bytes.len() as u64 > incoming.size {
            return Err("badRequest");
        }
        incoming.file.write_all(&bytes).map_err(|_| "filesDiskFull")?;
        incoming.written += bytes.len() as u64;
        incoming.last = Instant::now();
        let (item, written) = (incoming.item.clone(), incoming.written);
        inner.done.insert(item, written);
        Ok(Value::Null)
    }

    pub fn finish(&self, peer: &str, upload: &str) -> Result<Value, &'static str> {
        let incoming = {
            let mut inner = self.lock();
            match inner.incoming.get(upload) {
                Some(up) if up.peer == peer => inner.incoming.remove(upload),
                _ => None,
            }
        }
        .ok_or("mailboxUnknown")?;
        let party = Party::Peer(peer.to_owned());
        if incoming.written != incoming.size {
            let _ = fs::remove_file(&incoming.part);
            self.change(&party, &incoming.item, |item| {
                item.status = Status::Failed;
                item.error = Some("filesChanged".into());
            });
            return Err("badRequest");
        }
        let _ = incoming.file.sync_all();
        self.store_arrived(&party, &incoming.item, &incoming.part)?;
        Ok(Value::Null)
    }

    /// Moves a whole file into the receive folder and says that it arrived.
    fn store_arrived(&self, party: &Party, id: &str, part: &Path) -> Result<(), &'static str> {
        let (folder, name) = {
            let inner = self.lock();
            let name = inner.conversations.get(party).and_then(|items| items.iter().find(|item| item.id == id)).and_then(|item| item.name.clone()).unwrap_or_else(|| "file".into());
            (self.receive_folder(&inner, party), name)
        };
        let outcome = (|| -> Result<PathBuf, &'static str> {
            let folder = folder.ok_or("filesDenied")?;
            fs::DirBuilder::new().recursive(true).mode(0o755).create(&folder).map_err(|_| "filesDenied")?;
            let target = free_name(&folder, &visible_name(&name));
            move_file(part, &target)?;
            quarantine(&target);
            Ok(target)
        })();
        self.lock().done.remove(id);
        match outcome {
            Ok(target) => {
                if let Some(item) = self.change(party, id, |item| {
                    item.status = Status::Saved;
                    item.error = None;
                    item.read = false;
                    item.path = Some(target);
                    item.at = now();
                }) {
                    self.host.arrived(party, &item);
                }
                Ok(())
            }
            Err(code) => {
                let _ = fs::remove_file(part);
                self.change(party, id, |item| {
                    item.status = Status::Failed;
                    item.error = Some(code.to_owned());
                });
                Err(code)
            }
        }
    }

    pub fn abort(&self, peer: &str, upload: &str) -> Result<Value, &'static str> {
        let incoming = {
            let mut inner = self.lock();
            match inner.incoming.get(upload) {
                Some(up) if up.peer == peer => inner.incoming.remove(upload),
                _ => None,
            }
        };
        if let Some(incoming) = incoming {
            let _ = fs::remove_file(&incoming.part);
            self.lock().done.remove(&incoming.item);
            self.change(&Party::Peer(peer.to_owned()), &incoming.item, |item| item.status = Status::Stopped);
        }
        Ok(Value::Null)
    }

    /// What waits in the outbox for a peer.
    pub fn outbox(&self, peer: &str) -> Value {
        self.expire(now());
        let inner = self.lock();
        let items = inner.conversations.get(&Party::Peer(peer.to_owned())).map(Vec::as_slice).unwrap_or_default();
        let list: Vec<Value> = items
            .iter()
            .filter(|item| item.mine && !item.secret && matches!(item.status, Status::Waiting | Status::PickingUp))
            .take(MAX_POLL)
            .map(|item| match &item.text {
                Some(text) => json!({ "id": item.id, "at": item.at, "text": text }),
                None => json!({ "id": item.id, "at": item.at, "name": item.name, "size": item.size, "folder": item.folder }),
            })
            .collect();
        Value::Array(list)
    }

    /// The secrets that wait in the outbox for a peer, with their text. Only that peer asks for them.
    pub fn outbox_secrets(&self, peer: &str) -> Value {
        self.expire_secrets(now());
        let inner = self.lock();
        let items = inner.conversations.get(&Party::Peer(peer.to_owned())).map(Vec::as_slice).unwrap_or_default();
        let list: Vec<Value> = items
            .iter()
            .filter(|item| item.mine && item.secret && item.status == Status::Waiting)
            .filter_map(|item| inner.secrets.get(&item.id).map(|secret| json!({ "id": item.id, "at": item.at, "text": secret.text.as_str() })))
            .take(MAX_POLL)
            .collect();
        Value::Array(list)
    }

    /// A chunk of a file of the outbox.
    pub fn read(&self, peer: &str, id: &str, offset: u64) -> Result<Value, &'static str> {
        if !is_id(id) {
            return Err("badRequest");
        }
        let party = Party::Peer(peer.to_owned());
        let (path, status) = {
            let inner = self.lock();
            let item = inner.conversations.get(&party).and_then(|items| items.iter().find(|item| item.id == id && item.mine)).ok_or("mailboxUnknown")?;
            (item.path.clone().filter(|_| item.owned).ok_or("mailboxUnknown")?, item.status)
        };
        if !matches!(status, Status::Waiting | Status::PickingUp) {
            return Err("mailboxUnknown");
        }
        // Only a copy that this app made in the outbox of this peer is read.
        if !path.starts_with(self.dir.join("outbox").join(peer)) {
            return Err("mailboxUnknown");
        }
        let mut file = File::open(&path).map_err(|_| "mailboxMissing")?;
        let size = file.metadata().map_err(|_| "filesIo")?.len();
        if offset > size {
            return Err("badRequest");
        }
        file.seek(SeekFrom::Start(offset)).map_err(|_| "filesIo")?;
        let want = usize::try_from((size - offset).min(CHUNK as u64)).unwrap_or(CHUNK);
        let mut buffer = vec![0u8; want];
        file.read_exact(&mut buffer).map_err(|_| "filesChanged")?;
        let end = offset + want as u64;
        self.lock().done.insert(id.to_owned(), end);
        if status == Status::Waiting {
            self.change(&party, id, |item| item.status = Status::PickingUp);
        }
        Ok(json!({ "data": base64::engine::general_purpose::STANDARD.encode(&buffer), "size": size, "eof": end >= size }))
    }

    /// The peer has these items now: they are delivered, and their copies go.
    pub fn ack(&self, peer: &str, ids: &[String]) -> Result<Value, &'static str> {
        if ids.len() > MAX_POLL || ids.iter().any(|id| !is_id(id)) {
            return Err("badRequest");
        }
        let party = Party::Peer(peer.to_owned());
        for id in ids {
            self.lock().done.remove(id);
            let waiting = self
                .lock()
                .conversations
                .get(&party)
                .and_then(|items| items.iter().find(|item| item.id == *id))
                .filter(|item| item.mine && matches!(item.status, Status::Waiting | Status::PickingUp))
                .cloned();
            let Some(item) = waiting else { continue };
            // The copy goes before the item says delivered.
            Self::drop_owned(&item);
            self.change(&party, id, |item| {
                item.status = Status::Delivered;
                item.path = None;
                item.owned = false;
            });
            self.lock().secrets.remove(id);
        }
        Ok(Value::Null)
    }

    // ----- What this device does on its own -----

    /// Asks a device that this one controls for its outbox, and takes what waits there.
    pub fn poll(self: &Arc<Self>, device: &str) -> Result<(), &'static str> {
        let party = Party::Device(device.to_owned());
        let answer = match self.host.call(device, &json!({ "command": "mailboxPoll" })) {
            Ok(answer) => answer,
            Err(code) => {
                // Only a refusal says that the mailbox is off there. Any other error says nothing about it:
                // the device was not reached, or it did not understand, so it keeps what it said last.
                if code == "notPermitted" {
                    self.set_granted(device, false);
                } else {
                    self.note_check(device, Outcome::Unreachable, Some(code));
                }
                return Err(code);
            }
        };
        self.set_granted(device, true);
        let list = answer.as_array().ok_or("remoteFailed")?;
        let mut acks = Vec::new();
        for entry in list.iter().take(MAX_POLL) {
            let Some(remote) = entry.get("id").and_then(Value::as_str).filter(|id| is_id(id)) else { continue };
            // What is past the limit stays in that outbox, unacknowledged, for a later poll.
            let new = !self.lock().conversations.get(&party).is_some_and(|items| items.iter().any(|item| item.remote.as_deref() == Some(remote)));
            if new && self.admit(&party).is_err() {
                break;
            }
            if let Some(text) = entry.get("text").and_then(Value::as_str) {
                if !self.known(&party, remote) {
                    let Ok(text) = clean_text(text) else { continue };
                    let mut item = Item::new(false, Status::Received);
                    item.remote = Some(remote.to_owned());
                    item.text = Some(text);
                    self.add(&party, item.clone());
                    self.host.arrived(&party, &item);
                }
                acks.push(remote.to_owned());
                continue;
            }
            let Some(size) = entry.get("size").and_then(Value::as_u64).filter(|size| *size <= MAX_FILE_SIZE) else { continue };
            let name = clean_file_name(entry.get("name").and_then(Value::as_str).unwrap_or("file"));
            let folder = entry.get("folder").and_then(Value::as_bool).unwrap_or(false);
            // An item that is here already is fetched again only when it failed on its own.
            let existing = self.lock().conversations.get(&party).and_then(|items| items.iter().find(|item| item.remote.as_deref() == Some(remote)).cloned());
            match existing {
                Some(item) if item.status == Status::Failed => {
                    let _ = self.fetch(device, &item.id, remote, &name, size);
                }
                Some(item) if item.status == Status::Saved => acks.push(remote.to_owned()),
                Some(_) => {}
                None => {
                    let mut item = Item::new(false, Status::Arriving);
                    item.remote = Some(remote.to_owned());
                    item.name = Some(name.clone());
                    item.size = size;
                    item.folder = folder;
                    let id = item.id.clone();
                    self.add(&party, item);
                    let _ = self.fetch(device, &id, remote, &name, size);
                }
            }
        }
        self.poll_secrets(device, &mut acks);
        if !acks.is_empty() {
            let _ = self.host.call(device, &json!({ "command": "mailboxAck", "args": { "ids": acks } }));
        }
        Ok(())
    }

    /// Takes the secrets that wait for this device. A device of an older version has none to give.
    fn poll_secrets(&self, device: &str, acks: &mut Vec<String>) {
        let party = Party::Device(device.to_owned());
        let Ok(mut answer) = self.host.call(device, &json!({ "command": "mailboxPollSecrets" })) else { return };
        self.take_secrets(&party, &answer, acks);
        wipe(&mut answer);
    }

    fn take_secrets(&self, party: &Party, answer: &Value, acks: &mut Vec<String>) {
        let Some(list) = answer.as_array() else { return };
        for entry in list.iter().take(MAX_POLL) {
            let Some(remote) = entry.get("id").and_then(Value::as_str).filter(|id| is_id(id)) else { continue };
            let Some(text) = entry.get("text").and_then(Value::as_str) else { continue };
            if !self.known(party, remote) {
                if self.admit(party).is_err() {
                    break;
                }
                let Ok(text) = clean_text(text) else { continue };
                let mut item = Item::new(false, Status::Received);
                item.remote = Some(remote.to_owned());
                self.hold(&mut item, text, true);
                self.add(party, item.clone());
                self.host.arrived(party, &item);
            }
            acks.push(remote.to_owned());
        }
    }

    /// The text of a secret that arrived here, while it lives. Only the person here asks for it.
    pub fn copy_secret(&self, party: &Party, id: &str) -> Result<Zeroizing<String>, &'static str> {
        self.expire_secrets(now());
        let inner = self.lock();
        let item = inner.conversations.get(party).and_then(|items| items.iter().find(|item| item.id == id)).ok_or("mailboxUnknown")?;
        if !item.secret || item.mine || item.status != Status::Received {
            return Err("mailboxSecretGone");
        }
        inner.secrets.get(id).map(|secret| secret.text.clone()).ok_or("mailboxSecretGone")
    }

    /// Drops the secrets of items that are gone.
    fn collect_secrets(inner: &mut Inner) {
        let ids: HashSet<String> = inner.conversations.values().flatten().filter(|item| item.secret).map(|item| item.id.clone()).collect();
        inner.secrets.retain(|id, _| ids.contains(id));
    }

    /// Wipes the secrets that are `SECRET_SECONDS` old, and ends every secret item whose text is gone.
    pub fn expire_secrets(&self, at: u64) {
        let mut changed = Vec::new();
        {
            let mut inner = self.lock();
            inner.secrets.retain(|_, secret| secret.until > at);
            Self::collect_secrets(&mut inner);
            let parties: Vec<Party> = inner.conversations.keys().cloned().collect();
            for party in parties {
                let Inner { conversations, secrets, .. } = &mut *inner;
                let Some(items) = conversations.get_mut(&party) else { continue };
                let mut touched = false;
                for item in items.iter_mut().filter(|item| item.secret && !secrets.contains_key(&item.id)) {
                    if matches!(item.status, Status::Received | Status::Waiting | Status::PickingUp | Status::Sending | Status::Queued | Status::Failed) {
                        item.status = Status::Expired;
                        item.error = None;
                        touched = true;
                    }
                }
                if touched {
                    self.save(&inner, &party);
                    changed.push(party);
                }
            }
        }
        for party in &changed {
            self.host.changed(party);
        }
    }

    /// Queues the fetch of a file of a device's outbox.
    fn fetch(self: &Arc<Self>, device: &str, id: &str, remote: &str, name: &str, size: u64) -> Result<(), &'static str> {
        let incoming = self.dir.join("incoming");
        ensure_private_dir(&incoming)?;
        let part = incoming.join(format!("{}.part", new_id()));
        let party = Party::Device(device.to_owned());
        self.change(&party, id, |item| {
            item.status = Status::Arriving;
            item.error = None;
        });
        let this = self.clone();
        let (finish_device, finish_id, finish_remote, finish_part) = (device.to_owned(), id.to_owned(), remote.to_owned(), part.clone());
        let finish: Finish = Box::new(move |outcome| this.fetched(&finish_device, &finish_id, &finish_remote, &finish_part, outcome));
        let Some(job) = self.host.fetch_file(device, remote, name, size, part, finish) else {
            self.change(&party, id, |item| {
                item.status = Status::Failed;
                item.error = Some("workerUnavailable".into());
            });
            return Err("workerUnavailable");
        };
        let mut inner = self.lock();
        let moving = inner.conversations.get(&party).and_then(|items| items.iter().find(|item| item.id == id)).is_some_and(|item| item.status == Status::Arriving);
        if moving {
            inner.jobs.insert(id.to_owned(), job);
        }
        Ok(())
    }

    fn fetched(self: &Arc<Self>, device: &str, id: &str, remote: &str, part: &Path, outcome: Result<(), &'static str>) {
        self.lock().jobs.remove(id);
        let party = Party::Device(device.to_owned());
        match outcome {
            Ok(()) => {
                if self.store_arrived(&party, id, part).is_ok() {
                    let _ = self.host.call(device, &json!({ "command": "mailboxAck", "args": { "ids": [remote] } }));
                }
            }
            Err(code) => {
                let _ = fs::remove_file(part);
                self.change(&party, id, |item| {
                    item.status = if code == "stopped" { Status::Stopped } else { Status::Failed };
                    item.error = (code != "stopped").then(|| code.to_owned());
                });
            }
        }
    }

    /// Ends outbox items that waited too long, secrets that lived too long, and incoming files that stopped moving.
    pub fn expire(&self, at: u64) {
        self.expire_secrets(at);
        let mut changed = Vec::new();
        {
            let mut inner = self.lock();
            let parties: Vec<Party> = inner.conversations.keys().filter(|party| matches!(party, Party::Peer(_))).cloned().collect();
            for party in parties {
                let Some(items) = inner.conversations.get_mut(&party) else { continue };
                let mut touched = false;
                for item in items.iter_mut().filter(|item| item.mine && item.status == Status::Waiting && at.saturating_sub(item.at) > OUTBOX_SECONDS) {
                    Self::drop_owned(item);
                    item.status = Status::Expired;
                    item.path = None;
                    item.owned = false;
                    touched = true;
                }
                if touched {
                    self.save(&inner, &party);
                    changed.push(party);
                }
            }
        }
        let idle: Vec<Incoming> = {
            let mut inner = self.lock();
            let ids: Vec<String> = inner.incoming.iter().filter(|(_, up)| up.last.elapsed() >= INCOMING_IDLE).map(|(key, _)| key.clone()).collect();
            ids.iter().filter_map(|key| inner.incoming.remove(key)).collect()
        };
        for upload in idle {
            let _ = fs::remove_file(&upload.part);
            self.change(&Party::Peer(upload.peer.clone()), &upload.item, |item| {
                item.status = Status::Failed;
                item.error = Some("remoteTimeout".into());
            });
        }
        for party in &changed {
            self.host.changed(party);
        }
    }

    /// Trims every conversation to its limits.
    pub fn trim_all(&self, at: u64) {
        let mut inner = self.lock();
        let parties: Vec<Party> = inner.conversations.keys().cloned().collect();
        for party in parties {
            if let Some(items) = inner.conversations.get_mut(&party) {
                let before = items.len();
                Self::trim(items, at);
                if items.len() != before {
                    self.save(&inner, &party);
                }
                Self::collect_secrets(&mut inner);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn items(&self, party: &Party) -> Vec<Item> {
        self.lock().conversations.get(party).cloned().unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn set_items(&self, party: &Party, items: Vec<Item>) {
        let mut inner = self.lock();
        inner.conversations.insert(party.clone(), items);
        self.save(&inner, party);
    }
}

// ----- The app around the mailbox -----

/// The mailbox of the app, which it manages.
pub type Shared = Arc<Mailbox>;

fn party_of(party: crate::dispatch::MailboxParty) -> Result<Party, &'static str> {
    let party = match party {
        crate::dispatch::MailboxParty::Device(id) => Party::Device(id),
        crate::dispatch::MailboxParty::Peer(id) => Party::Peer(id),
    };
    if party.valid() { Ok(party) } else { Err("badRequest") }
}

/// Runs one mailbox request. It can wait for a device or a disk, so call it off the main thread.
pub fn run(app: &tauri::AppHandle, origin: crate::dispatch::Origin, request: crate::dispatch::Request) -> Result<Value, &'static str> {
    use crate::dispatch::Request;
    use tauri::Manager;
    let mailbox = app.try_state::<Shared>().map(|state| state.inner().clone()).ok_or("unsupported")?;
    let peer = || origin.peer().map(str::to_owned).ok_or("notPermitted");
    match request {
        Request::MailboxPut { id, text } => mailbox.put(&peer()?, &id, &text),
        Request::MailboxPutSecret { id, text } => {
            let text = Zeroizing::new(text);
            mailbox.put_secret(&peer()?, &id, &text)
        }
        Request::MailboxPollSecrets => Ok(mailbox.outbox_secrets(&peer()?)),
        Request::MailboxBegin { id, name, size } => mailbox.begin(&peer()?, &id, &name, size),
        Request::MailboxWrite { upload_id, offset, data } => mailbox.write(&peer()?, &upload_id, offset, &data),
        Request::MailboxFinish { upload_id } => mailbox.finish(&peer()?, &upload_id),
        Request::MailboxAbort { upload_id } => mailbox.abort(&peer()?, &upload_id),
        Request::MailboxPoll => Ok(mailbox.outbox(&peer()?)),
        Request::MailboxRead { id, offset } => mailbox.read(&peer()?, &id, offset),
        Request::MailboxAck { ids } => mailbox.ack(&peer()?, &ids),
        Request::MailboxList { party } => serde_json::to_value(mailbox.conversation(&party_of(party)?)).map_err(|_| "workerUnavailable"),
        Request::MailboxSummary => serde_json::to_value(mailbox.summary()).map_err(|_| "workerUnavailable"),
        Request::MailboxCheck { party } => match party_of(party)? {
            Party::Device(id) => mailbox.poll(&id).map(|()| Value::Null).or_else(|code| if code == "notPermitted" { Ok(Value::Null) } else { Err(code) }),
            Party::Peer(_) => Ok(Value::Null),
        },
        Request::MailboxSendText { party, text, secret } => {
            let text = Zeroizing::new(text);
            let party = party_of(party)?;
            if secret { mailbox.send_secret(&party, &text) } else { mailbox.send_text(&party, &text) }.map(|()| Value::Null)
        }
        Request::MailboxCopySecret { party, id } => {
            // The dispatcher allows it to the person here only. This says so again where the text leaves memory.
            if !matches!(origin, crate::dispatch::Origin::Local) {
                return Err("localOnly");
            }
            let text = mailbox.copy_secret(&party_of(party)?, &id)?;
            crate::clipboard::write_concealed(&text).map(|()| Value::Null)
        }
        Request::MailboxSendPaths { party, paths } => mailbox.send_paths(&party_of(party)?, &paths).map(|()| Value::Null),
        Request::MailboxPaste { party } => {
            let party = party_of(party)?;
            let clipboard = app.state::<crate::platform::System>().clipboard.clone();
            mailbox.paste(&party, &*clipboard, chrono::Local::now().naive_local())
        }
        Request::MailboxCancel { party, id } => mailbox.cancel(&party_of(party)?, &id).map(|()| Value::Null),
        Request::MailboxRetry { party, id } => mailbox.retry(&party_of(party)?, &id).map(|()| Value::Null),
        Request::MailboxRemove { party, id } => mailbox.remove(&party_of(party)?, &id).map(|()| Value::Null),
        Request::MailboxClear { party } => {
            mailbox.clear(&party_of(party)?);
            Ok(Value::Null)
        }
        Request::MailboxMarkRead { party } => {
            let party = party_of(party)?;
            mailbox.mark_read(&party);
            // The person here opened the conversation, so the bell no longer needs to point to it.
            if matches!(origin, crate::dispatch::Origin::Local) {
                crate::inbox::dismiss_route(app, &party.route(), None);
            }
            Ok(Value::Null)
        }
        Request::MailboxReveal { party, id } => open_path(&mailbox.file_of(&party_of(party)?, &id)?, true).map(|()| Value::Null),
        Request::MailboxOpen { party, id } => open_path(&mailbox.file_of(&party_of(party)?, &id)?, false).map(|()| Value::Null),
        Request::MailboxSetFolder { folder } => mailbox.set_folder(folder).map(|()| Value::Null),
        _ => Err("badRequest"),
    }
}

/// Opens a file with its default application, or shows it in Finder. The path is absolute, so
/// `open` reads it as a file and never as an option.
fn open_path(path: &Path, reveal: bool) -> Result<(), &'static str> {
    let mut command = crate::spawn::command("/usr/bin/open");
    if reveal {
        command.arg("-R");
    }
    let done = command
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if done { Ok(()) } else { Err("filesOpenFailed") }
}

/// The app as the mailbox sees it.
pub struct AppHost(pub tauri::AppHandle);

/// The event that tells the webview a conversation changed.
pub const CHANGED_EVENT: &str = "mailbox-changed";

impl Host for AppHost {
    fn call(&self, device: &str, request: &Value) -> Result<Value, &'static str> {
        use tauri::Manager;
        self.0.state::<super::service::Service>().forward(device, request)
    }

    fn send_file(&self, device: &str, item: &str, name: &str, local: PathBuf, finish: Finish) -> Option<u64> {
        use tauri::Manager;
        let transfers = self.0.try_state::<super::transfers::Transfers>()?;
        Some(transfers.queue_mailbox_send(device, item, name, local, finish))
    }

    fn fetch_file(&self, device: &str, item: &str, name: &str, size: u64, part: PathBuf, finish: Finish) -> Option<u64> {
        use tauri::Manager;
        let transfers = self.0.try_state::<super::transfers::Transfers>()?;
        Some(transfers.queue_mailbox_fetch(device, item, name, size, part, finish))
    }

    fn stop_job(&self, job: u64) {
        use tauri::Manager;
        if let Some(transfers) = self.0.try_state::<super::transfers::Transfers>() {
            transfers.stop(job);
        }
    }

    fn job(&self, job: u64) -> Option<(u64, u64, JobState)> {
        use tauri::Manager;
        self.0.try_state::<super::transfers::Transfers>()?.progress_of(job)
    }

    fn changed(&self, party: &Party) {
        use tauri::Emitter;
        let _ = self.0.emit_to("main", CHANGED_EVENT, party);
    }

    fn arrived(&self, party: &Party, item: &Item) {
        let device = self.name_of(party).unwrap_or_default();
        let mut params = std::collections::BTreeMap::new();
        params.insert("device".to_owned(), device);
        let key = match (&item.text, &item.name) {
            // A secret says only that it came, never what it holds.
            _ if item.secret => "mailboxSecret",
            (Some(text), _) => {
                params.insert("item".to_owned(), crate::inbox::preview(text));
                "mailboxText"
            }
            (None, name) => {
                params.insert("item".to_owned(), name.clone().unwrap_or_default());
                "mailboxFile"
            }
        };
        params.insert("detail".to_owned(), if item.secret { "mailboxSecretOpen" } else { "mailboxOpen" }.to_owned());
        params.insert(crate::inbox::ITEM_PARAM.to_owned(), item.id.clone());
        crate::inbox::record(
            &self.0,
            crate::inbox::NewEntry { kind: crate::inbox::Kind::Message, key: key.to_owned(), params, route: Some(party.route()), live: false },
            crate::inbox::Alert::Yes,
            crate::inbox::Repeat::Allow,
        );
    }

    fn online(&self, party: &Party) -> Option<bool> {
        use tauri::Manager;
        let Party::Device(id) = party else { return None };
        let service = self.0.try_state::<super::service::Service>()?;
        service.remote_devices().into_iter().find(|device| device.id == *id)?.online
    }

    fn failed(&self, party: &Party, item: &Item) {
        let device = self.name_of(party).unwrap_or_default();
        let mut params = std::collections::BTreeMap::new();
        params.insert("device".to_owned(), device.clone());
        params.insert("name".to_owned(), device);
        if !item.secret {
            params.insert("item".to_owned(), crate::inbox::preview(item.text.as_deref().or(item.name.as_deref()).unwrap_or_default()));
        }
        if let Some(reason) = &item.error {
            params.insert("detail".to_owned(), reason.clone());
        }
        params.insert(crate::inbox::ITEM_PARAM.to_owned(), item.id.clone());
        crate::inbox::record(
            &self.0,
            crate::inbox::NewEntry {
                kind: crate::inbox::Kind::Error,
                key: if item.secret { "mailboxSecretSendFailed" } else { "mailboxSendFailed" }.to_owned(),
                params,
                route: Some(party.route()),
                live: false,
            },
            crate::inbox::Alert::No,
            crate::inbox::Repeat::Allow,
        );
    }

    fn removed(&self, party: &Party, id: Option<&str>) {
        crate::inbox::dismiss_item(&self.0, &party.route(), id);
    }

    fn name_of(&self, party: &Party) -> Option<String> {
        use tauri::Manager;
        let service = self.0.try_state::<super::service::Service>()?;
        match party {
            Party::Device(id) => service.device(id).map(|device| device.name),
            Party::Peer(id) => service.peer_name(id),
        }
    }

    fn allowed(&self, party: &Party) -> bool {
        use tauri::Manager;
        let Some(service) = self.0.try_state::<super::service::Service>() else { return false };
        match party {
            Party::Device(id) => service.device(id).is_some(),
            Party::Peer(id) => service.peer_may_use_mailbox(id),
        }
    }
}

/// Removes the conversation of a device that is gone.
pub fn forget(app: &tauri::AppHandle, party: &Party) {
    use tauri::Manager;
    if let Some(mailbox) = app.try_state::<Shared>() {
        mailbox.forget(party);
    }
}

/// Asks every device that this one controls for its outbox, once a minute, for as long as the app lives.
pub fn start(app: &tauri::AppHandle) {
    let handle = app.clone();
    let _ = std::thread::Builder::new().name("mailbox-poll".into()).spawn(move || loop {
        use tauri::Manager;
        let Some(mailbox) = handle.try_state::<Shared>().map(|state| state.inner().clone()) else { return };
        let at = now();
        mailbox.expire(at);
        mailbox.trim_all(at);
        if let Some(service) = handle.try_state::<super::service::Service>() {
            for device in service.remote_devices() {
                // A device that was not reached lately is skipped, so a poll never waits on it.
                if device.online == Some(false) {
                    continue;
                }
                let _ = mailbox.poll(&device.id);
            }
        }
        std::thread::sleep(POLL_EVERY);
    });
}

#[cfg(test)]
mod tests;
