//! The notifications of this device: what the bell in the panel lists.
//!
//! The bell is live, never a history. A `live` entry states something that is true now, such as an
//! update that waits or a problem in a view: it stays while that is true and goes when it ends. An
//! update has one entry, for the newest version, and it goes once this device runs that version.
//! Any other entry is news: it goes when the person opens it, opens the place it points to, or
//! closes the bell after seeing it, or after `MAX_AGE`. `MAX_ENTRIES` is only a safety limit. The list lives in
//! `<config>/notifications.json`, newest first. Every change is written before the memory copy
//! changes, so the two never disagree. An entry holds a message key that the webview translates,
//! never text to show as it is.

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};

pub const MAX_ENTRIES: usize = 100;
/// An entry older than this goes, in seconds (7 days).
pub const MAX_AGE: u64 = 7 * 24 * 60 * 60;
/// How many dismissed updates the list remembers, so a version never comes back.
const MAX_TOMBSTONES: usize = 50;
/// The event that tells the main window to read the list again.
pub const CHANGED_EVENT: &str = "notifications-changed";
const MAX_KEY: usize = 64;
const MAX_ROUTE: usize = 64;
const MAX_PARAMS: usize = 8;
const MAX_PARAM_NAME: usize = 32;
const MAX_PARAM_VALUE: usize = 200;
const MAX_ID: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Message,
    Error,
    Update,
    Info,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    /// Seconds since the Unix epoch.
    pub at: u64,
    pub kind: Kind,
    /// The message key of the title. `params.detail`, when present, is the key of the second line.
    pub key: String,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    #[serde(default)]
    pub route: Option<String>,
    /// True while the entry states something that is still true. It goes when that ends, not when seen.
    #[serde(default)]
    pub live: bool,
}

impl Entry {
    /// What makes two entries the same news.
    fn fingerprint(&self) -> String {
        format!("{:?}:{}:{}", self.kind, self.key, serde_json::to_string(&self.params).unwrap_or_default())
    }
}

/// What the file holds. An older file holds only the list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Store {
    entries: Vec<Entry>,
    /// The fingerprints of updates that the person dismissed, newest first.
    #[serde(default)]
    dismissed: Vec<String>,
}

/// A notification before it has an id and a time.
#[derive(Clone, Debug)]
pub struct NewEntry {
    pub kind: Kind,
    pub key: String,
    pub params: BTreeMap<String, String>,
    pub route: Option<String>,
    pub live: bool,
}

/// Whether a notification also sounds and shows a macOS banner, as the preferences allow.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Alert {
    Yes,
    No,
}

/// With `Once`, an entry like one listed, or like a dismissed update, is not added again.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    Allow,
    Once,
}

pub struct Inbox {
    path: PathBuf,
    store: Mutex<Store>,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

fn new_id(at: u64) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.subsec_nanos());
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{at:x}-{nanos:x}-{count:x}")
}

/// Letters and digits, as a message key is.
fn is_key(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_KEY && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// A view name or a place in the panel: lowercase letters, digits, `:` and `-`.
fn is_route(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_ROUTE
        && text
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b':' | b'-'))
}

fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_ID
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f' | b'-'))
}

/// Text for people from anywhere: one line, no invisible characters, and bounded.
fn clean_value(text: &str) -> String {
    #[cfg(unix)]
    let text = crate::remote::peers::clean_name(text);
    #[cfg(not(unix))]
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    text.chars().take(MAX_PARAM_VALUE).collect()
}

/// The most characters of a text from another device that a notification shows. `validate` keeps a name to as many.
pub const MAX_PREVIEW: usize = 60;

/// The start of a text for a notification: one line, at most `MAX_PREVIEW` characters, and an
/// ellipsis when it was longer. A longer value would fail `validate`, and the notification with it.
pub fn preview(text: &str) -> String {
    // `validate` cleans the result again, with the rules of a name.
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MAX_PREVIEW {
        return line;
    }
    let mut short: String = line.chars().take(MAX_PREVIEW - 1).collect();
    short.push('…');
    short
}

/// Checks a notification at the boundary and cleans its values.
pub fn validate(entry: NewEntry) -> Result<NewEntry, &'static str> {
    if !is_key(&entry.key)
        || entry.params.len() > MAX_PARAMS
        || entry.route.as_deref().is_some_and(|route| !is_route(route))
    {
        return Err("badRequest");
    }
    let mut params = BTreeMap::new();
    for (name, value) in entry.params {
        let valid_name = !name.is_empty()
            && name.len() <= MAX_PARAM_NAME
            && name.bytes().all(|byte| byte.is_ascii_alphanumeric());
        if !valid_name || value.chars().count() > MAX_PARAM_VALUE {
            return Err("badRequest");
        }
        // The second line is a message key too.
        if name == "detail" && !is_key(&value) {
            return Err("badRequest");
        }
        params.insert(name, clean_value(&value));
    }
    Ok(NewEntry { params, ..entry })
}

/// Checks a route that a request names.
pub fn validate_route(route: &str) -> Result<(), &'static str> {
    if is_route(route) { Ok(()) } else { Err("badRequest") }
}

/// Checks the ids that a request names.
pub fn validate_ids(ids: &[String]) -> Result<(), &'static str> {
    if ids.len() > MAX_ENTRIES || ids.iter().any(|id| !is_id(id)) {
        return Err("badRequest");
    }
    Ok(())
}

impl Inbox {
    /// Reads the list. A missing or unreadable file starts an empty list.
    pub fn open(path: PathBuf) -> Self {
        // A list that an older version wrote with the default mode becomes private now, not at its next change.
        #[cfg(unix)]
        if fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file()) {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        let store = fs::read(&path)
            .ok()
            .and_then(|data| {
                serde_json::from_slice::<Store>(&data).ok().or_else(|| {
                    serde_json::from_slice::<Vec<Entry>>(&data)
                        .ok()
                        .map(|entries| Store { entries, dismissed: Vec::new() })
                })
            })
            .map(|mut store| {
                store.entries.truncate(MAX_ENTRIES);
                store.dismissed.truncate(MAX_TOMBSTONES);
                store
            })
            .unwrap_or_default();
        Self { path, store: Mutex::new(store) }
    }

    /// Writes the list readable by this user only: it holds names and texts from other devices.
    /// The temporary file is new each time, so a file of an older version never lends it its mode.
    fn write(path: &Path, store: &Store) -> Result<(), &'static str> {
        use std::io::Write;
        let data = serde_json::to_vec_pretty(store).map_err(|_| "saveFailed")?;
        let temporary = path.with_extension("tmp");
        let _ = fs::remove_file(&temporary);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let written = options
            .open(&temporary)
            .and_then(|mut file| file.write_all(&data).and_then(|()| file.sync_all()));
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
            return Err("saveFailed");
        }
        fs::rename(temporary, path).map_err(|_| "saveFailed")
    }

    /// Writes the changed list, then keeps it. Entries past `MAX_AGE` go with any change.
    fn change(&self, now: u64, edit: impl FnOnce(&mut Store) -> bool) -> Result<bool, &'static str> {
        let mut store = self.store.lock().map_err(|_| "saveFailed")?;
        let mut next = store.clone();
        let before = next.entries.len();
        next.entries.retain(|entry| now.saturating_sub(entry.at) < MAX_AGE);
        let expired = next.entries.len() != before;
        if !edit(&mut next) && !expired {
            return Ok(false);
        }
        Self::write(&self.path, &next)?;
        *store = next;
        Ok(true)
    }

    /// The entries that are still new, newest first.
    pub fn list(&self) -> Vec<Entry> {
        self.list_at(now())
    }

    fn list_at(&self, now: u64) -> Vec<Entry> {
        let _ = self.change(now, |_| false);
        self.store.lock().map(|store| store.entries.clone()).unwrap_or_default()
    }

    /// How many entries the bell shows.
    pub fn count(&self) -> usize {
        self.list().len()
    }

    /// Adds an entry first in the list and drops the oldest past `MAX_ENTRIES`.
    pub fn add(&self, new: NewEntry, repeat: Repeat) -> Result<Option<Entry>, &'static str> {
        self.add_at(new, repeat, now())
    }

    fn add_at(&self, new: NewEntry, repeat: Repeat, at: u64) -> Result<Option<Entry>, &'static str> {
        let entry = Entry {
            id: new_id(at),
            at,
            kind: new.kind,
            key: new.key,
            params: new.params,
            route: new.route,
            live: new.live,
        };
        let added = entry.clone();
        let fingerprint = entry.fingerprint();
        let mut inserted = false;
        self.change(now().max(at), |store| {
            let seen = store.entries.iter().any(|old| old.fingerprint() == fingerprint)
                || store.dismissed.contains(&fingerprint);
            if repeat == Repeat::Once && seen {
                return false;
            }
            store.entries.insert(0, entry);
            store.entries.truncate(MAX_ENTRIES);
            inserted = true;
            true
        })?;
        Ok(inserted.then_some(added))
    }

    /// Removes the entries that match. A dismissed update is remembered, so it never comes back.
    fn dismiss_where(&self, matches: impl Fn(&Entry) -> bool) -> Result<bool, &'static str> {
        self.change(now(), |store| {
            let (gone, kept): (Vec<Entry>, Vec<Entry>) = std::mem::take(&mut store.entries).into_iter().partition(&matches);
            store.entries = kept;
            for entry in &gone {
                // An update is remembered by its version; a live state by its key, until that state ends.
                let fingerprint = match entry.kind {
                    Kind::Update => entry.fingerprint(),
                    _ if entry.live => live_tombstone(&entry.key),
                    _ => continue,
                };
                if !store.dismissed.contains(&fingerprint) {
                    store.dismissed.insert(0, fingerprint);
                }
            }
            store.dismissed.truncate(MAX_TOMBSTONES);
            !gone.is_empty()
        })
    }

    /// Removes the named entries.
    pub fn dismiss(&self, ids: &[String]) -> Result<bool, &'static str> {
        self.dismiss_where(|entry| ids.contains(&entry.id))
    }

    /// Removes the entries that point to a place, of one kind or of all kinds.
    /// A live entry of information states what runs now, such as a download, so opening its place leaves it.
    pub fn dismiss_route(&self, route: &str, kind: Option<Kind>) -> Result<bool, &'static str> {
        self.dismiss_where(|entry| {
            entry.route.as_deref() == Some(route) && kind.is_none_or(|kind| entry.kind == kind) && !(entry.live && entry.kind == Kind::Info)
        })
    }

    /// Removes the entries of one item of a place, or of every item of it with `None`.
    pub fn dismiss_item(&self, route: &str, item: Option<&str>) -> Result<bool, &'static str> {
        self.dismiss_where(|entry| {
            entry.route.as_deref() == Some(route)
                && item.is_none_or(|item| entry.params.get(ITEM_PARAM).map(String::as_str) == Some(item))
        })
    }

    /// Removes every entry. Dismissed updates stay remembered.
    pub fn clear(&self) -> Result<bool, &'static str> {
        self.dismiss_where(|_| true)
    }

    /// Keeps one update entry, for `version`, or none. An entry of another version goes, and the
    /// new one is added unless the person dismissed it before. It returns the entry it added.
    pub fn set_update(&self, version: Option<&str>) -> Result<(bool, Option<Entry>), &'static str> {
        let at = now();
        let mut added = None;
        let changed = self.change(at, |store| {
            let before = store.entries.len();
            store.entries.retain(|entry| entry.kind != Kind::Update || entry.params.get(VERSION_PARAM).map(String::as_str) == version);
            let mut changed = store.entries.len() != before;
            let Some(version) = version else {
                return changed;
            };
            let entry = update_entry(version, at);
            let fingerprint = entry.fingerprint();
            let present = store.entries.iter().any(|old| old.kind == Kind::Update);
            if !present && !store.dismissed.contains(&fingerprint) {
                store.entries.insert(0, entry.clone());
                store.entries.truncate(MAX_ENTRIES);
                added = Some(entry);
                changed = true;
            }
            changed
        })?;
        Ok((changed, added))
    }

    /// Keeps one live entry of this kind and key while `active`, and none once it is not. It returns
    /// whether the list changed.
    pub fn set_live(&self, new: NewEntry, active: bool) -> Result<bool, &'static str> {
        let at = now();
        self.change(at, |store| {
            let same = |entry: &Entry| entry.live && entry.kind == new.kind && entry.key == new.key;
            let present = store.entries.iter().any(same);
            // A live state the person removed stays away while it lasts, and may come back once it ended and starts again.
            let tombstone = live_tombstone(&new.key);
            if !active {
                let before = store.dismissed.len();
                store.dismissed.retain(|mark| *mark != tombstone);
                if before != store.dismissed.len() && !present {
                    return true;
                }
            } else if !present && store.dismissed.contains(&tombstone) {
                return false;
            }
            if active && !present {
                let entry = Entry {
                    id: new_id(at),
                    at,
                    kind: new.kind,
                    key: new.key.clone(),
                    params: new.params.clone(),
                    route: new.route.clone(),
                    live: true,
                };
                store.entries.insert(0, entry);
                store.entries.truncate(MAX_ENTRIES);
                return true;
            }
            if !active && present {
                store.entries.retain(|entry| !same(entry));
                return true;
            }
            // A live entry that states a measure, such as how far a download is, takes the new one in place.
            if active {
                if let Some(entry) = store.entries.iter_mut().find(|entry| same(entry)) {
                    if entry.params != new.params {
                        entry.params = new.params.clone();
                        return true;
                    }
                }
            }
            false
        })
    }

    /// At launch, drops what a past run stated: an update to a version this device already runs,
    /// and every other live entry, which its source states again while it is still true.
    pub fn settle(&self, running: &str) -> Result<bool, &'static str> {
        self.change(now(), |store| {
            let before = store.entries.len();
            store.entries.retain(|entry| match entry.kind {
                Kind::Update => entry.params.get(VERSION_PARAM).is_some_and(|version| newer(version, running)),
                _ => !entry.live,
            });
            store.entries.len() != before
        })
    }
}

/// How the list remembers a live state the person removed: by its key, so a new measure of it does not bring it back.
fn live_tombstone(key: &str) -> String {
    format!("live:{key}")
}

/// The param that names the version of an update entry.
const VERSION_PARAM: &str = "version";

/// The one entry of an update to `version`.
fn update_entry(version: &str, at: u64) -> Entry {
    Entry {
        id: new_id(at),
        at,
        kind: Kind::Update,
        key: "notifyUpdate".into(),
        params: [(VERSION_PARAM.to_owned(), clean_value(version)), ("detail".to_owned(), "restartToUpdate".to_owned())].into(),
        route: Some("settings".into()),
        live: true,
    }
}

/// True when version `a` is newer than `b`. Each is dotted numbers; anything after `-` or `+` is ignored.
fn newer(a: &str, b: &str) -> bool {
    let parts = |text: &str| -> Vec<u64> {
        text.split(['-', '+']).next().unwrap_or_default().split('.').map(|part| part.parse().unwrap_or(0)).collect()
    };
    let (a, b) = (parts(a), parts(b));
    let length = a.len().max(b.len());
    let at = |list: &[u64], index: usize| list.get(index).copied().unwrap_or(0);
    (0..length).map(|index| at(&a, index).cmp(&at(&b, index))).find(|order| order.is_ne()) == Some(std::cmp::Ordering::Greater)
}

/// The param that names the item of a conversation that an entry is about. It is never shown.
pub const ITEM_PARAM: &str = "itemId";

/// Keeps the one update entry for `version`, or none, and sounds for a new one as the preferences allow.
pub fn set_update(app: &AppHandle, version: Option<&str>) {
    let Some(inbox) = app.try_state::<Inbox>() else {
        return;
    };
    let Ok((moved, added)) = inbox.set_update(version) else {
        return;
    };
    if moved {
        changed(app);
    }
    if let Some(entry) = added {
        announce(app, &entry, Alert::Yes);
    }
}

/// Keeps one live entry while something is true, and takes it away when it ends. It never sounds.
pub fn set_live(app: &AppHandle, new: NewEntry, active: bool) {
    let Ok(new) = validate(new) else {
        return;
    };
    if app.try_state::<Inbox>().is_some_and(|inbox| inbox.set_live(new, active).unwrap_or(false)) {
        changed(app);
    }
}

/// Removes the entries of a conversation item that was deleted, or of every item of it with `None`.
pub fn dismiss_item(app: &AppHandle, route: &str, item: Option<&str>) {
    if let Some(inbox) = app.try_state::<Inbox>() {
        if inbox.dismiss_item(route, item).unwrap_or(false) {
            changed(app);
        }
    }
}

/// Removes the entries that point to a place the person just opened, and says so when any went.
pub fn dismiss_route(app: &AppHandle, route: &str, kind: Option<Kind>) {
    if let Some(inbox) = app.try_state::<Inbox>() {
        if inbox.dismiss_route(route, kind).unwrap_or(false) {
            changed(app);
        }
    }
}

/// Tells the main window and the menu bar that the list changed.
pub fn changed(app: &AppHandle) {
    let _ = app.emit_to("main", CHANGED_EVENT, ());
    #[cfg(target_os = "macos")]
    crate::tray::refresh(app);
}

/// Adds a notification from this app. With `Alert::Yes` it also sounds and shows a macOS banner, as
/// the preferences allow. A notification that cannot be saved is dropped: it is never worth an error.
pub fn record(app: &AppHandle, new: NewEntry, alert: Alert, repeat: Repeat) {
    let Ok(new) = validate(new) else {
        return;
    };
    let Some(inbox) = app.try_state::<Inbox>() else {
        return;
    };
    let Ok(Some(entry)) = inbox.add(new, repeat) else {
        return;
    };
    changed(app);
    announce(app, &entry, alert);
}

/// With `Alert::Yes`, sounds and shows a macOS banner for a new entry, as the preferences allow.
fn announce(app: &AppHandle, entry: &Entry, alert: Alert) {
    #[cfg(target_os = "macos")]
    if alert == Alert::Yes {
        crate::notifications::alert(app, entry);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, alert, entry);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let path = crate::test_support::temp_root().join(format!("lazy-worker-inbox-{}", new_id(now())));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn entry(key: &str) -> NewEntry {
        NewEntry { kind: Kind::Info, key: key.into(), params: BTreeMap::new(), route: None, live: false }
    }

    fn routed(kind: Kind, key: &str, route: &str) -> NewEntry {
        NewEntry { kind, key: key.into(), params: BTreeMap::new(), route: Some(route.into()), live: false }
    }

    fn update(version: &str) -> NewEntry {
        let mut new = routed(Kind::Update, "notifyUpdate", "settings");
        new.params.insert("version".into(), version.into());
        new
    }

    #[test]
    fn the_list_keeps_the_newest_first_and_drops_the_oldest_past_the_limit() {
        let inbox = Inbox::open(folder().join("notifications.json"));
        for index in 0..MAX_ENTRIES + 5 {
            inbox.add(entry(&format!("key{index}")), Repeat::Allow).unwrap();
        }
        let list = inbox.list();
        assert_eq!(list.len(), MAX_ENTRIES);
        assert_eq!(list[0].key, format!("key{}", MAX_ENTRIES + 4));
        assert_eq!(list[MAX_ENTRIES - 1].key, "key5");
        assert_eq!(inbox.count(), MAX_ENTRIES);
    }

    #[test]
    fn the_list_survives_a_restart_and_reads_the_older_file() {
        let path = folder().join("notifications.json");
        let inbox = Inbox::open(path.clone());
        let first = inbox.add(entry("first"), Repeat::Allow).unwrap().unwrap();
        inbox.add(entry("second"), Repeat::Allow).unwrap();
        inbox.dismiss(std::slice::from_ref(&first.id)).unwrap();
        let again = Inbox::open(path.clone());
        assert_eq!(again.list(), inbox.list());
        assert_eq!(again.count(), 1);
        again.clear().unwrap();
        assert!(Inbox::open(path.clone()).list().is_empty());

        let older = vec![Entry { id: "1-2-3".into(), at: now(), kind: Kind::Info, key: "x".into(), params: BTreeMap::new(), route: None, live: false }];
        fs::write(&path, serde_json::to_vec(&older).unwrap()).unwrap();
        assert_eq!(Inbox::open(path).count(), 1);
    }

    #[test]
    fn opening_a_place_removes_what_points_there() {
        let inbox = Inbox::open(folder().join("notifications.json"));
        let mailbox = "mailbox:peer:0123456789abcdef0123456789abcdef";
        inbox.add(routed(Kind::Message, "mailboxText", mailbox), Repeat::Allow).unwrap();
        inbox.add(routed(Kind::Error, "mailboxSendFailed", mailbox), Repeat::Allow).unwrap();
        inbox.add(routed(Kind::Error, "caffeinate", "caffeinate"), Repeat::Allow).unwrap();
        inbox.add(update("0.7.1"), Repeat::Once).unwrap();
        assert!(inbox.dismiss_route(mailbox, None).unwrap());
        assert_eq!(inbox.count(), 2);
        // Settings removes its updates, and a view only its errors.
        assert!(!inbox.dismiss_route("caffeinate", Some(Kind::Update)).unwrap());
        assert!(inbox.dismiss_route("caffeinate", Some(Kind::Error)).unwrap());
        assert!(inbox.dismiss_route("settings", Some(Kind::Update)).unwrap());
        assert_eq!(inbox.count(), 0);
    }

    #[test]
    fn a_deleted_message_takes_its_entries_along() {
        let inbox = Inbox::open(folder().join("notifications.json"));
        let mailbox = "mailbox:peer:0123456789abcdef0123456789abcdef";
        for item in ["aa", "bb"] {
            let mut new = routed(Kind::Message, "mailboxText", mailbox);
            new.params.insert(ITEM_PARAM.into(), item.into());
            new.params.insert("item".into(), format!("text {item}"));
            inbox.add(new, Repeat::Allow).unwrap();
        }
        inbox.add(routed(Kind::Error, "caffeinate", "caffeinate"), Repeat::Allow).unwrap();
        assert!(inbox.dismiss_item(mailbox, Some("aa")).unwrap());
        assert_eq!(inbox.list().iter().filter(|entry| entry.route.as_deref() == Some(mailbox)).count(), 1);
        assert!(inbox.dismiss_item(mailbox, None).unwrap());
        assert_eq!(inbox.count(), 1);
        // Nothing of the texts stays in the file.
        let file = fs::read_to_string(&inbox.path).unwrap();
        assert!(!file.contains("text aa") && !file.contains("text bb"));
    }

    #[test]
    fn an_error_goes_when_its_problem_clears() {
        let inbox = Inbox::open(folder().join("notifications.json"));
        inbox.add(routed(Kind::Error, "devices", "devices"), Repeat::Allow).unwrap();
        inbox.add(routed(Kind::Info, "devices", "devices"), Repeat::Allow).unwrap();
        inbox.dismiss_route("devices", Some(Kind::Error)).unwrap();
        let left = inbox.list();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].kind, Kind::Info);
    }

    #[test]
    fn an_entry_goes_after_seven_days() {
        let inbox = Inbox::open(folder().join("notifications.json"));
        let start = now();
        inbox.add_at(entry("old"), Repeat::Allow, start - MAX_AGE - 1).unwrap();
        inbox.add_at(entry("recent"), Repeat::Allow, start - MAX_AGE + 60).unwrap();
        let left = inbox.list_at(start);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].key, "recent");
        assert!(inbox.list_at(start + 120).is_empty());
    }

    #[test]
    fn a_dismissed_update_never_comes_back() {
        let path = folder().join("notifications.json");
        let inbox = Inbox::open(path.clone());
        assert!(inbox.add(update("0.7.1"), Repeat::Once).unwrap().is_some());
        assert!(inbox.add(update("0.7.1"), Repeat::Once).unwrap().is_none());
        inbox.dismiss_route("settings", Some(Kind::Update)).unwrap();
        // Also after a restart, and after Clear all.
        let again = Inbox::open(path);
        assert!(again.add(update("0.7.1"), Repeat::Once).unwrap().is_none());
        assert!(again.add(update("0.7.2"), Repeat::Once).unwrap().is_some());
        again.clear().unwrap();
        assert!(again.add(update("0.7.2"), Repeat::Once).unwrap().is_none());
        assert!(again.list().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn the_list_is_readable_by_this_user_only_also_over_an_older_file() {
        use std::os::unix::fs::PermissionsExt;
        let path = folder().join("notifications.json");
        // An older version wrote the list with the default mode.
        fs::write(&path, b"[]").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(path.with_extension("tmp"), b"").unwrap();
        fs::set_permissions(path.with_extension("tmp"), fs::Permissions::from_mode(0o644)).unwrap();
        let inbox = Inbox::open(path.clone());
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        inbox.add(entry("first"), Repeat::Allow).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!path.with_extension("tmp").exists());
    }

    #[test]
    fn a_long_text_still_makes_a_notification_with_its_start() {
        let text = format!("first line\n{}", "x".repeat(8 * 1024));
        let mut new = entry("mailboxText");
        new.params.insert("item".into(), preview(&text));
        let cleaned = validate(new).unwrap();
        let item = &cleaned.params["item"];
        assert_eq!(item.chars().count(), MAX_PREVIEW);
        assert!(item.starts_with("first line x"));
        assert!(item.ends_with('…'));
        assert_eq!(preview("  short\ttext "), "short text");
    }

    #[test]
    fn an_unreadable_file_starts_an_empty_list() {
        let path = folder().join("notifications.json");
        fs::write(&path, b"not json").unwrap();
        assert!(Inbox::open(path).list().is_empty());
    }

    #[test]
    fn validation_rejects_bad_input_and_cleans_values() {
        let mut bad_key = entry("a b");
        assert!(validate(bad_key.clone()).is_err());
        bad_key.key = "x".repeat(MAX_KEY + 1);
        assert!(validate(bad_key).is_err());

        let mut bad_route = entry("ok");
        bad_route.route = Some("Settings/../x".into());
        assert!(validate(bad_route).is_err());
        assert!(validate_route("Settings/../x").is_err());
        assert!(validate_route("settings").is_ok());

        let mut bad_detail = entry("ok");
        bad_detail.params.insert("detail".into(), "not a key".into());
        assert!(validate(bad_detail).is_err());

        let mut long = entry("ok");
        long.params.insert("name".into(), "x".repeat(MAX_PARAM_VALUE + 1));
        assert!(validate(long).is_err());

        let mut many = entry("ok");
        for index in 0..=MAX_PARAMS {
            many.params.insert(format!("p{index}"), "v".into());
        }
        assert!(validate(many).is_err());

        let mut fine = entry("ok");
        fine.route = Some("mailbox:0123abcd".into());
        fine.params.insert("name".into(), "Mac\u{202e}mini\n".into());
        let cleaned = validate(fine).unwrap();
        assert!(!cleaned.params["name"].contains('\u{202e}'));
        assert!(!cleaned.params["name"].contains('\n'));

        assert!(validate_ids(&["1a-2b-3".into()]).is_ok());
        assert!(validate_ids(&["../x".into()]).is_err());
    }

    #[test]
    fn the_bell_keeps_one_update_entry_for_the_newest_version() {
        let inbox = Inbox::open(folder().join("notifications.json"));
        let (_, first) = inbox.set_update(Some("0.8.2")).unwrap();
        assert!(first.is_some());
        // The same version again is no news: nothing sounds, and the entry stays as it was.
        assert_eq!(inbox.set_update(Some("0.8.2")).unwrap(), (false, None));
        let (_, newest) = inbox.set_update(Some("0.8.3")).unwrap();
        assert!(newest.is_some());
        let listed = inbox.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].params.get("version").map(String::as_str), Some("0.8.3"));
        assert!(listed[0].live);
        // No update waits any more, so the entry goes.
        assert_eq!(inbox.set_update(None).unwrap(), (true, None));
        assert!(inbox.list().is_empty());
        // A version the person dismissed does not come back.
        inbox.set_update(Some("0.9.0")).unwrap();
        let id = inbox.list()[0].id.clone();
        inbox.dismiss(&[id]).unwrap();
        assert_eq!(inbox.set_update(Some("0.9.0")).unwrap(), (false, None));
    }

    #[test]
    fn a_launch_drops_what_a_past_run_stated() {
        let path = folder().join("notifications.json");
        let inbox = Inbox::open(path.clone());
        inbox.add(update("0.8.2"), Repeat::Allow).unwrap();
        inbox.add(update("0.9.1"), Repeat::Allow).unwrap();
        let mut problem = routed(Kind::Error, "proxy", "proxy");
        problem.live = true;
        inbox.add(problem, Repeat::Allow).unwrap();
        inbox.add(entry("news"), Repeat::Allow).unwrap();
        let again = Inbox::open(path);
        assert!(again.settle("0.9.0").unwrap());
        let keys: Vec<(String, Option<String>)> =
            again.list().into_iter().map(|entry| (entry.key, entry.params.get("version").cloned())).collect();
        // The update to a newer version and the news stay; the old update and the past problem go.
        assert_eq!(keys, [("news".to_owned(), None), ("notifyUpdate".to_owned(), Some("0.9.1".to_owned()))]);
    }

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(newer("0.10.0", "0.9.9"));
        assert!(newer("1.0", "0.9.9"));
        assert!(!newer("0.9.0", "0.9.0"));
        assert!(!newer("0.8.3", "0.9.0"));
        assert!(!newer("0.9.0-beta", "0.9.0"));
        assert!(newer("0.9.1", "0.9"));
    }

    #[test]
    fn a_removed_live_state_stays_away_while_it_lasts_and_comes_back_after_it_ends() {
        let inbox = Inbox::open(folder().join("notifications.json"));
        let low = |left: &str| NewEntry { kind: Kind::Info, key: "meetingsPlanLowLive".into(), params: [("left".to_owned(), left.to_owned())].into(), route: Some("meetings:summaries".into()), live: true };
        assert!(inbox.set_live(low("5%"), true).unwrap());
        let id = inbox.list()[0].id.clone();
        assert!(inbox.dismiss(&[id]).unwrap());
        for left in ["5%", "0%", "0%"] {
            assert!(!inbox.set_live(low(left), true).unwrap(), "the minute check does not bring it back");
        }
        assert!(inbox.list().is_empty());
        inbox.set_live(low("0%"), false).unwrap();
        assert!(inbox.set_live(low("4%"), true).unwrap(), "a new low after the plan recovered shows again");
        // Clearing the whole list remembers it too.
        assert!(inbox.clear().unwrap());
        assert!(!inbox.set_live(low("3%"), true).unwrap());
    }

    #[test]
    fn a_live_state_has_one_entry_while_it_is_true() {
        let inbox = Inbox::open(folder().join("notifications.json"));
        let state = || NewEntry { live: true, ..routed(Kind::Error, "remoteOpenToPasswords", "devices:access") };
        assert!(inbox.set_live(state(), true).unwrap());
        assert!(!inbox.set_live(state(), true).unwrap(), "a second check adds nothing");
        assert_eq!(inbox.list().len(), 1);
        assert!(inbox.list()[0].live);
        assert!(inbox.set_live(state(), false).unwrap());
        assert!(inbox.list().is_empty());
    }

    #[test]
    fn a_live_measure_takes_its_new_value_in_place_and_opening_its_place_leaves_it() {
        let inbox = Inbox::open(folder().join("notifications.json"));
        let at = |percent: &str| NewEntry {
            live: true,
            params: [("percent".to_owned(), percent.to_owned())].into(),
            ..routed(Kind::Info, "meetingsDownloadsLive", "meetings:downloads")
        };
        assert!(inbox.set_live(at("5%"), true).unwrap());
        let id = inbox.list()[0].id.clone();
        assert!(inbox.set_live(at("40%"), true).unwrap(), "a new value changes the entry");
        assert!(!inbox.set_live(at("40%"), true).unwrap(), "the same value changes nothing");
        let entry = &inbox.list()[0];
        assert_eq!((entry.id.as_str(), entry.params["percent"].as_str()), (id.as_str(), "40%"));
        assert!(!inbox.dismiss_route("meetings", Some(Kind::Info)).unwrap(), "what runs now stays when its place opens");
        assert_eq!(inbox.list().len(), 1);
    }
}
