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

use super::{ensure_private_dir, files::MAX_FILE_SIZE, now, transfers::{Finish, State as JobState}};
use serde_json::{json, Value};
use zeroize::Zeroizing;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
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


mod app;
mod transfer;
mod types;

pub use app::{forget, run, start, AppHost, Shared};
pub use types::{
    clean_file_name, clean_text, free_name, is_id, picture_name, Check, Conversation, Host, Item, ItemView,
    Outcome, Party, Status, Summary,
};
use types::{failure_reason, folder_name, move_file, new_id, visible_name, wipe, Incoming, Inner, Secret};

pub struct Mailbox {
    dir: PathBuf,
    home: Option<PathBuf>,
    downloads: Option<PathBuf>,
    host: Box<dyn Host>,
    inner: Mutex<Inner>,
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


/// Creates a private 0600 file without overwriting an existing one.
pub(super) fn create_private_file(path: &Path) -> Result<File, &'static str> {
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).map_err(|_| "filesDenied")
}

/// Creates a receive folder recursively with standard directory permissions.
pub(super) fn create_receive_dir(folder: &Path) -> Result<(), &'static str> {
    fs::DirBuilder::new().recursive(true).mode(0o755).create(folder).map_err(|_| "filesDenied")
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


#[cfg(test)]
mod tests;
