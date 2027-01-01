//! The vault of Meetings: the one place where anything of a meeting reaches the disk, and only as ciphertext.
//!
//! - `container`: one append-only file of padded, sealed records, one random key for each meeting.
//! - `crypto`: XChaCha20-Poly1305, locked and wiped keys, padding.
//! - `records`: what a meeting is made of (properties, transcript segments, summary, notes, pictures, voiceprints).
//! - this file: `Vault`, which owns the lock. The vault key is random. It lives in the login Keychain
//!   (`SecretStore`). The person reads their meetings only after they prove themselves (`UserVerification`: Touch ID or the
//!   account password). A recording that starts while the vault is locked opens it for the app's own work alone, so the first
//!   words of a call never wait for a prompt: every view still finds it locked (`shut`), and it closes when that work ends.
//!   Locking drops every key from memory. Deleting a meeting destroys its key, gives the file a new vault
//!   key, and rewrites it without the meeting. An optional recovery phrase (24 words) can open the vault when the
//!   Keychain item is gone.
//!
//! Hard rules this file keeps: no temporary file, cache or log holds a meeting (the container writes ciphertext
//! only), a log or an error holds ids and codes only, and the process takes no core dump (`harden`).

// The record API is for the stages that follow (capture, transcription, summaries, the library, voices).
#![allow(dead_code)]

mod container;
pub(crate) mod crypto;
mod records;
pub mod organize;
pub mod parts;
pub mod search;

use crate::{
    meetings::{
        model::{Change, Filter, Folder, Library, Task},
        settings::{Relock, Retention},
        transcribe::YOU,
    },
    platform::{self, Code, SecretName, SecretStore, SessionActivity, UserVerification},
};
use container::{Container, Recovery, Rewrite};
use crypto::SecretKey;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
};
use zeroize::Zeroizing;

pub use records::{Formatted, Meeting, Meta, Pause, PictureInfo, Proposal, Segment, VoiceSample, Voiceprint, Voices, VoicesView};

/// The vault has a recovery phrase and the Keychain no longer holds its key: a new file would lose the phrase without
/// saying so. The person makes a new phrase first.
pub const RECOVERY_LOST: Code = "recoveryLost";
/// The vault is locked: unlock it first.
pub const LOCKED: Code = "meetingsLocked";
/// The Keychain has no key for the vault that is on disk. The recovery phrase can open it.
pub const KEY_MISSING: Code = "vaultKeyMissing";
/// The words are not a valid recovery phrase, or not the one of this vault.
pub const PHRASE_INVALID: Code = "recoveryPhraseInvalid";
/// The vault has no recovery phrase.
pub const NO_RECOVERY: Code = "recoveryNone";

const SERVICE: &str = "com.rendis.lazyworker.meetings";
const KEY_NAME: SecretName = SecretName { service: SERVICE, account: "vault-key" };
/// The new vault key while a rewrite runs, so a crash between the rename and the Keychain write loses nothing.
const NEXT_NAME: SecretName = SecretName { service: SERVICE, account: "vault-key-next" };
/// The salt and the key of the recovery phrase, so a new vault key can be wrapped for it again.
const RECOVERY_NAME: SecretName = SecretName { service: SERVICE, account: "recovery-key" };
/// The meeting that is no meeting: it holds the folders and the voices known across meetings.
const LIBRARY: u64 = 0;
/// Seconds of system idle time after which "after 10 minutes idle" locks the vault.
const IDLE_SECONDS: u64 = 600;
/// Bytes of replaced records (old notes, summaries, properties) that start a compaction.
const COMPACT_AFTER: u64 = 2 * 1024 * 1024;
/// What the system prompt says the app wants, until the app gives the words of its language (`set_unlock_reason`).
const UNLOCK_REASON: &str = "open your meetings";

/// The words of the unlock prompt in the language the app speaks now.
pub type UnlockReason = Arc<dyn Fn() -> String + Send + Sync>;

/// Turns off core dumps for this process, so no key or transcript can reach a core file. Call it first in `main`.
pub fn harden() {
    let _ = platform::disable_core_dumps();
}

/// What the Meetings view reads about the vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultState {
    /// A vault file exists. Before the first recording it does not.
    pub exists: bool,
    pub locked: bool,
    /// The vault has a recovery phrase.
    pub recovery: bool,
    /// The file is damaged in the middle: the meetings before the damage open and read, nothing is written, and
    /// nothing is deleted. Known only while the vault is open.
    pub damaged: bool,
    /// The system offers Touch ID now, so the unlock button can say so; otherwise it asks for the account password.
    pub biometrics: bool,
}

struct Unlocked {
    container: Container,
    /// The properties of every meeting, read once at unlock so the library lists without decrypting anything.
    index: BTreeMap<u64, Meta>,
    folders: Vec<Folder>,
    /// The types, the tags and what the series learned (`meetings::organize`).
    organization: crate::meetings::organize::Organization,
    /// The newest `ORGANIZATION` record could not be read (a newer release wrote it): it is never written over.
    organization_unreadable: bool,
}

/// Keeps the vault unlocked while it lives. A recording holds one: its keys must stay until it ends.
pub struct RecordingGuard(Arc<AtomicUsize>);

impl Drop for RecordingGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct Vault {
    dir: PathBuf,
    secrets: Arc<dyn SecretStore>,
    verification: Arc<dyn UserVerification>,
    activity: Arc<dyn SessionActivity>,
    /// A durable sync asks the drive to flush, which survives a power loss (about 4 ms a record on a Mac).
    durable: bool,
    /// One unlock at a time, so two requests never show two prompts.
    gate: Mutex<()>,
    inner: Mutex<Option<Unlocked>>,
    recordings: Arc<AtomicUsize>,
    /// Open for a recording only: the person did not prove themselves, so it is locked for them.
    shut: AtomicBool,
    /// A lock came, or was due, while some work held the vault open (`lock_waits`).
    lock_waits: AtomicBool,
    /// The vault could not open by itself (`open_by_itself`): it waits for the person instead of trying at every read.
    refused: AtomicBool,
    /// A retention or compaction pass runs; a second one waits for the next minute.
    maintaining: AtomicBool,
    /// How many times each meeting lost its transcript (deleted, or kept only its summary) in this process. The end pass reads
    /// it when it starts and `replace_transcript` writes nothing when it moved: a pass never brings back what the person let go.
    epochs: Mutex<HashMap<u64, u64>>,
    /// The end pass's rewrites of each meeting in this process (`replace_transcript`): how many, and where the last one sent
    /// each line. A summary made from the lines before it is pointed at the new lines as it is written (`put_summary`).
    rewrites: Mutex<HashMap<u64, PassRewrite>>,
    /// The words of the unlock prompt, read when it shows.
    reason: Mutex<Option<UnlockReason>>,
    /// The passages that search decrypted, in memory only. `lock` clears them.
    search: search::Index,
    /// Told the id of a meeting whose transcript goes (deleted, or only its summary kept), so what is kept outside the
    /// vault for it goes too (the audio of the end pass, `transcribe::audio`).
    forget: Mutex<Option<Forget>>,
}

/// What `Vault::set_forget` calls.
pub type Forget = Arc<dyn Fn(&str) + Send + Sync>;

/// Where the transcript of a meeting stands in this process (`Vault::stand`): how many times it was let go (`epoch`:
/// deleted, or only its summary kept) and how many times the end pass rewrote it (`rewrite`). A summary or formatted lines
/// made from an older stand are refused when the transcript was let go since, and follow the new lines when it was rewritten.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stand {
    pub epoch: u64,
    pub rewrite: u64,
}

/// The last rewrite of a meeting's transcript by the end pass: the ids it kept and where it moved the ids it dropped.
#[derive(Default)]
struct PassRewrite {
    count: u64,
    kept: std::collections::HashSet<u64>,
    moved: BTreeMap<u64, u64>,
}

impl PassRewrite {
    fn follow(&self, id: u64) -> Option<u64> {
        if self.kept.contains(&id) { Some(id) } else { self.moved.get(&id).copied().filter(|to| self.kept.contains(to)) }
    }
}

/// What the end-of-meeting pass replaces the transcript with (`Vault::replace_transcript`): every line of the new transcript,
/// and where each line that it drops is cited from now on (its id to the id of a new line).
pub struct Transcript {
    pub segments: Vec<Segment>,
    pub moved: BTreeMap<u64, u64>,
}

/// Points every `sources` list of a summary (topics, points, tasks and the sections of the last stable release) at the
/// lines that now hold what its ids said; an id that names no line any more goes.
fn repoint_sources(value: &mut Value, follow: &impl Fn(u64) -> Option<u64>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                match child {
                    Value::Array(ids) if key == "sources" => {
                        let mut seen = std::collections::HashSet::new();
                        ids.retain_mut(|id| match id.as_u64().and_then(follow) {
                            Some(to) if seen.insert(to) => {
                                *id = Value::from(to);
                                true
                            }
                            _ => false,
                        });
                    }
                    _ => repoint_sources(child, follow),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| repoint_sources(item, follow)),
        _ => {}
    }
}

/// Re-points the markers of the summary that the person edited (Tiptap `source` nodes, `attrs.ids`) as `repoint_sources`
/// does: a marker whose lines all went keeps no id and shows as unsourced.
fn repoint_markers(value: &mut Value, follow: &impl Fn(u64) -> Option<u64>) {
    match value {
        Value::Object(map) => {
            if map.get("type").and_then(Value::as_str) == Some("source") {
                if let Some(Value::Array(ids)) = map.get_mut("attrs").and_then(|attrs| attrs.get_mut("ids")) {
                    let mut seen = std::collections::HashSet::new();
                    ids.retain_mut(|id| match id.as_u64().and_then(follow) {
                        Some(to) if seen.insert(to) => {
                            *id = Value::from(to);
                            true
                        }
                        _ => false,
                    });
                }
                return;
            }
            map.values_mut().for_each(|child| repoint_markers(child, follow));
        }
        Value::Array(items) => items.iter_mut().for_each(|item| repoint_markers(item, follow)),
        _ => {}
    }
}

pub fn id_of(meeting: u64) -> String {
    format!("{meeting:016x}")
}

/// A random id of 16 hex digits, for something that is not a meeting (a known voice).
pub fn random_id() -> String {
    let mut bytes = [0u8; 8];
    crypto::random(&mut bytes);
    id_of(u64::from_le_bytes(bytes))
}

/// The meeting that an id names. The library meeting has no id the webview can use.
fn meeting_of(id: &str) -> Result<u64, Code> {
    if id.len() != 16 || !id.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) {
        return Err(crate::meetings::NOT_FOUND);
    }
    match u64::from_str_radix(id, 16) {
        Ok(LIBRARY) | Err(_) => Err(crate::meetings::NOT_FOUND),
        Ok(meeting) => Ok(meeting),
    }
}

fn stored_key(secrets: &dyn SecretStore, name: SecretName) -> Result<Option<SecretKey>, Code> {
    Ok(secrets.get(name)?.and_then(|bytes| SecretKey::from_slice(&bytes)))
}

impl Vault {
    /// The vault under `dir` (a folder inside the app's config folder, made 0700 at the first unlock).
    pub fn new(dir: PathBuf, secrets: Arc<dyn SecretStore>, verification: Arc<dyn UserVerification>, activity: Arc<dyn SessionActivity>) -> Self {
        Self { dir, secrets, verification, activity, durable: true, gate: Mutex::new(()), inner: Mutex::new(None), recordings: Arc::new(AtomicUsize::new(0)), shut: AtomicBool::new(false), lock_waits: AtomicBool::new(false), refused: AtomicBool::new(false), maintaining: AtomicBool::new(false), search: search::Index::default(), reason: Mutex::new(None), forget: Mutex::new(None), epochs: Mutex::default(), rewrites: Mutex::default() }
    }

    /// Where the vault says that the transcript of a meeting goes (`forget`).
    pub fn set_forget(&self, forget: Forget) {
        *self.forget.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(forget);
    }

    /// Where the transcript of a meeting stands (`epochs`): the end pass reads it as it starts.
    pub fn transcript_epoch(&self, id: &str) -> u64 {
        meeting_of(id).map_or(0, |meeting| self.epochs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&meeting).copied().unwrap_or(0))
    }

    /// Where the transcript of a meeting stands now (`Stand`). A writer reads it before it reads the lines it works from.
    pub fn stand(&self, id: &str) -> Stand {
        let Ok(meeting) = meeting_of(id) else { return Stand::default() };
        let rewrite = self.rewrites.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&meeting).map_or(0, |rewrite| rewrite.count);
        Stand { epoch: self.epoch(meeting), rewrite }
    }

    fn epoch(&self, meeting: u64) -> u64 {
        self.epochs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&meeting).copied().unwrap_or(0)
    }

    /// The transcript of a meeting is let go (deleted, or only its summary kept). First thing under the vault lock of the
    /// delete, so a reader of the lines (`read_standing`) either sees them gone or a stand that moved: no pass, summary or
    /// formatting made from them is written or sent after it (`replace_transcript`, `put_summary`, `append_formatted`, and
    /// the engine calls of `summary`, compare the stand).
    fn let_go(&self, meeting: u64) {
        *self.epochs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(meeting).or_default() += 1;
    }

    /// A write made from `since` may go in: the meeting is there, keeps its transcript, and was not let go since.
    fn standing(&self, unlocked: &Unlocked, meeting: u64, since: Stand) -> Result<(), Code> {
        if self.epoch(meeting) != since.epoch || unlocked.index.get(&meeting).is_none_or(|meta| meta.summary_only) {
            return Err(crate::meetings::NOT_FOUND);
        }
        Ok(())
    }

    fn forget(&self, id: &str) {
        let forget = self.forget.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(forget) = forget {
            forget(id);
        }
    }

    /// Gives the words of the unlock prompt, read each time it shows, so they follow the language of the app.
    pub fn set_unlock_reason(&self, reason: UnlockReason) {
        *self.reason.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reason);
    }

    /// A vault whose appends sync like a process kill needs, not like a power loss (the tests use it).
    #[cfg(test)]
    fn quick(mut self) -> Self {
        self.durable = false;
        self
    }

    /// The state of the open vault. A closure that panicked leaves it unknown: it is dropped (every key is wiped), the
    /// poison is cleared so the next unlock works, and this call fails.
    fn guard(&self) -> Result<std::sync::MutexGuard<'_, Option<Unlocked>>, Code> {
        match self.inner.lock() {
            Ok(inner) => Ok(inner),
            Err(poisoned) => {
                *poisoned.into_inner() = None;
                self.inner.clear_poison();
                self.search.clear();
                Err(container::FAILED)
            }
        }
    }

    pub fn state(&self) -> VaultState {
        let exists = container::exists(&self.dir);
        let (locked, damaged) = match self.inner.try_lock() {
            Ok(inner) => (inner.is_none() || self.shut(), inner.as_ref().is_some_and(|unlocked| unlocked.container.is_damaged())),
            // A vault that is busy with a record is open. This runs under the lock of the app, so it never waits.
            Err(std::sync::TryLockError::WouldBlock) => (self.shut(), false),
            Err(_) => (true, false),
        };
        VaultState { exists, locked, recovery: exists && matches!(container::recovery_wrap(&self.dir), Ok(Some(_))), damaged, biometrics: self.verification.biometrics() }
    }

    // ---- the lock ----

    /// Opens the vault. With `verify` the person proves themselves first (Touch ID or the account password); the
    /// prompt runs with no lock held. The first call makes the vault and its key, and asks nothing: an empty vault holds
    /// nothing to protect. An open vault stays as it is.
    pub fn unlock(&self, verify: bool) -> Result<(), Code> {
        let _one_at_a_time = self.gate.lock().map_err(|_| container::FAILED)?;
        let open = self.guard()?.is_some();
        if open && !self.shut() {
            return Ok(());
        }
        if verify && container::exists(&self.dir) {
            let reason = self.reason.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let words = reason.map_or_else(|| UNLOCK_REASON.to_owned(), |reason| reason());
            self.verification.verify(&words)?;
        }
        let mut inner = self.guard()?;
        // The recording that had it open may have ended while the prompt waited, and the vault closed with it.
        if inner.is_none() {
            *inner = Some(self.open_container()?);
        }
        self.shut.store(false, Ordering::SeqCst);
        self.refused.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// Opens a vault that exists with no question, for a device whose person did not ask for one ("Ask for Touch ID" is
    /// off): there, a vault that is only closed, as after a launch, never reads as locked. It never makes a vault. A failure
    /// (the key is gone, the Keychain said no) is tried once and leaves it closed: the unlock screen says why.
    pub fn open_by_itself(&self) {
        let state = self.state();
        if state.exists && state.locked && !self.refused.load(Ordering::SeqCst) && self.unlock(false).is_err() {
            self.refused.store(true, Ordering::SeqCst);
        }
    }

    /// Opens the vault for a recording, with no prompt: a call does not wait for one. With `verify` a vault that was locked
    /// stays locked for the person (`shut`) until they prove themselves (`unlock`). An open vault stays as it is.
    pub fn unlock_to_record(&self, verify: bool) -> Result<(), Code> {
        let _one_at_a_time = self.gate.lock().map_err(|_| container::FAILED)?;
        let mut inner = self.guard()?;
        if inner.is_none() {
            let asks = verify && container::exists(&self.dir);
            *inner = Some(self.open_container()?);
            self.shut.store(asks, Ordering::SeqCst);
        }
        Ok(())
    }

    /// Whether the vault is open for a recording only, and so locked for every view.
    pub fn shut(&self) -> bool {
        self.shut.load(Ordering::SeqCst)
    }

    pub fn busy(&self) -> bool {
        self.recordings.load(Ordering::SeqCst) > 0
    }

    /// An explicit lock must not discard keys while a writer still needs them.
    pub fn lock_if_idle(&self) -> Result<(), Code> {
        if self.busy() {
            self.lock_waits.store(true, Ordering::SeqCst);
            return Err(crate::meetings::recorder::BUSY);
        }
        self.lock();
        Ok(())
    }

    /// Whether the vault would be locked now but for the work that holds it: what has more work in line stops there.
    pub fn lock_waits(&self) -> bool {
        self.lock_waits.load(Ordering::SeqCst)
    }

    /// Drops every key and every property from memory. The next read asks again.
    pub fn lock(&self) {
        // A poisoned lock still drops the keys: the vault must lock whatever panicked before.
        let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *inner = None;
        self.shut.store(false, Ordering::SeqCst);
        self.lock_waits.store(false, Ordering::SeqCst);
        drop(inner);
        self.inner.clear_poison();
        // After the vault lock is let go: a search refresh holds the index and waits for the vault.
        self.search.clear();
    }

    /// Locks when the screen locks, or after the idle time of "after 10 minutes idle". Never during a recording:
    /// its keys must stay until it ends, and the next tick locks. Nothing to ask again when Touch ID is off. A vault that is
    /// open for a recording only locks as soon as no recording needs it.
    pub fn tick(&self, require_verification: bool, relock: Relock) {
        if self.shut() && self.recordings.load(Ordering::SeqCst) == 0 {
            return self.lock();
        }
        let busy = self.busy();
        if !busy {
            self.lock_waits.store(false, Ordering::SeqCst);
        }
        if !require_verification {
            return;
        }
        let is_open = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        if is_open && (self.activity.screen_locked() || (relock == Relock::Idle10 && self.activity.idle_seconds() >= IDLE_SECONDS)) {
            if busy {
                self.lock_waits.store(true, Ordering::SeqCst);
            } else {
                self.lock();
            }
        }
    }

    /// "Guardar transcripciones": keeps only the summary of one meeting that is older than the person chose, and returns
    /// whether it did. Its transcript, pictures and voiceprints go the way "keep only the summary" sends them (the vault
    /// key rotates). One meeting a call, because each one rewrites the file; the caller asks again until it says no.
    /// A meeting with no summary yet keeps everything: nothing would be left of it. Nothing happens while a recording
    /// runs or while the vault is locked, so it never asks for Touch ID by itself. `now` is seconds since the Unix epoch.
    pub fn expire(&self, keep: Retention, now: u64) -> bool {
        let days: u64 = match keep {
            Retention::Always => return false,
            Retention::Days30 => 30,
            Retention::Days7 => 7,
        };
        if self.recordings.load(Ordering::SeqCst) > 0 {
            return false;
        }
        let due = self
            .with(|unlocked| {
                let old: Vec<u64> = unlocked
                    .index
                    .iter()
                    .filter(|(_, meta)| !meta.summary_only && meta.started_at.saturating_add(meta.seconds).saturating_add(days * 86_400) <= now)
                    .map(|(meeting, _)| *meeting)
                    .collect();
                for meeting in old {
                    if !unlocked.container.read(meeting, &[records::SUMMARY])?.is_empty() {
                        return Ok(Some(id_of(meeting)));
                    }
                }
                Ok(None)
            })
            .ok()
            .flatten();
        due.is_some_and(|id| self.keep_only_summary(&id).is_ok())
    }

    /// The housekeeping of an open vault, once a minute and off the clock thread: retention first, and when nothing
    /// is due, the compaction of old versions of edited records once they pass `COMPACT_AFTER`. One pass at a time.
    pub fn maintain(&self, keep: Retention, now: u64) {
        struct Done<'a>(&'a std::sync::atomic::AtomicBool);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        if self.maintaining.swap(true, Ordering::SeqCst) {
            return;
        }
        let _done = Done(&self.maintaining);
        if !self.expire(keep, now) {
            self.compact();
        }
    }

    /// Writes the file again without the old versions of replaced records (notes, summaries, properties) once they
    /// hold `COMPACT_AFTER` bytes. Returns whether it did. Not during a recording, and never with the vault locked.
    fn compact(&self) -> bool {
        if self.recordings.load(Ordering::SeqCst) > 0 {
            return false;
        }
        self.with(|unlocked| {
            if unlocked.container.is_damaged() || unlocked.container.superseded_bytes(records::REPLACED) < COMPACT_AFTER {
                return Ok(false);
            }
            self.rotate(unlocked, None).map(|()| true)
        })
        .unwrap_or(false)
    }

    /// Whether the vault is locked now. It never waits: a vault that is busy with a record is open.
    pub fn is_locked(&self) -> bool {
        match self.inner.try_lock() {
            Ok(inner) => inner.is_none(),
            Err(std::sync::TryLockError::WouldBlock) => false,
            Err(std::sync::TryLockError::Poisoned(inner)) => inner.into_inner().is_none(),
        }
    }

    /// Whether the vault is open and a write may land now: not damaged (read-only), and the last write did not fail (a full
    /// disk). Work that would only end in a failed write (`Summaries::resume`) waits for it.
    pub fn takes_writes(&self) -> bool {
        self.with(|unlocked| Ok(unlocked.container.takes_writes())).unwrap_or(false)
    }

    /// The meetings whose work after the recording did not finish (`Meta::final_pending`, `Meta::format_pending`) and that no
    /// recording or end pass holds: the id, and whether the final summary is still to come.
    pub fn unfinished(&self) -> Result<Vec<(String, bool)>, Code> {
        self.with(|unlocked| {
            Ok(unlocked
                .index
                .iter()
                .filter(|(_, meta)| (meta.final_pending || meta.format_pending) && !meta.transcribing && !meta.improving && !meta.summary_only)
                .map(|(meeting, meta)| (id_of(*meeting), meta.final_pending))
                .collect())
        })
    }

    /// Holds the vault open for one recording.
    pub fn recording(&self) -> RecordingGuard {
        self.recordings.fetch_add(1, Ordering::SeqCst);
        RecordingGuard(self.recordings.clone())
    }

    fn open_container(&self) -> Result<Unlocked, Code> {
        crate::preferences::prepare(&self.dir).map_err(|_| container::FAILED)?;
        let container = if !container::exists(&self.dir) {
            // The key goes to the Keychain first, so a vault never exists without it.
            let key = SecretKey::random();
            self.secrets.set(KEY_NAME, key.bytes())?;
            self.secrets.delete(NEXT_NAME)?;
            self.secrets.delete(RECOVERY_NAME)?;
            Container::create(&self.dir, key, None, self.durable)?
        } else {
            let primary = stored_key(&*self.secrets, KEY_NAME)?;
            let next = stored_key(&*self.secrets, NEXT_NAME)?;
            if primary.is_none() && next.is_none() {
                return Err(KEY_MISSING);
            }
            let opened = match primary {
                Some(key) => Container::open(&self.dir, key, self.durable).map(|opened| (opened, false)),
                None => Err(container::WRONG_KEY),
            };
            match (opened, next) {
                (Ok((container, _)), _) => {
                    // A rewrite that never reached the rename left a key that nothing uses.
                    self.secrets.delete(NEXT_NAME)?;
                    container
                }
                (Err(container::WRONG_KEY), Some(key)) => {
                    // The rewrite reached the rename, and the Keychain write after it did not: finish it.
                    let container = Container::open(&self.dir, key.copy(), self.durable)?;
                    self.secrets.set(KEY_NAME, key.bytes())?;
                    self.secrets.delete(NEXT_NAME)?;
                    container
                }
                (Err(code), _) => return Err(code),
            }
        };
        self.finish(container)
    }

    /// Makes the library meeting if it is missing, drops what deleted meetings left, and reads the properties.
    fn finish(&self, container: Container) -> Result<Unlocked, Code> {
        let mut unlocked = Unlocked { container, index: BTreeMap::new(), folders: Vec::new(), organization: Default::default(), organization_unreadable: false };
        // A file that is damaged in the middle opens read-only: nothing is written and nothing is dropped.
        if !unlocked.container.is_damaged() {
            if !unlocked.container.has_meeting(LIBRARY) {
                unlocked.container.create_meeting(LIBRARY)?;
            }
            // A crash after a delete destroyed its key and before the rewrite left records that nobody can open. Without
            // the phrase's key in the Keychain the cleanup waits: the unreadable records stay and nothing is lost.
            if unlocked.container.has_garbage() {
                match self.rotate(&mut unlocked, None) {
                    Err(RECOVERY_LOST) => {}
                    other => other?,
                }
            }
        }
        // A meeting whose properties cannot be read stays out of the library; the others open.
        for meeting in unlocked.container.meetings().into_iter().filter(|meeting| *meeting != LIBRARY) {
            if let Ok(mut found) = unlocked.container.read(meeting, &[records::META]) {
                let mut meta: Meta = found.pop().and_then(|(_, _, data)| records::decode(&data)).unwrap_or_default();
                if meta.improving {
                    // A previous process stopped during the end pass: every live line was sealed before it began, and the
                    // pass replaces them in one atomic rewrite, so the live text stands whole. Its audio died with its key.
                    meta.improving = false;
                    meta.improve_failed = true;
                    meta.transcribing = false;
                } else if meta.transcribing {
                    // Partial evidence: only the person asks for its summary (as for a recording that ends incomplete).
                    meta.final_pending = false;
                    // A previous process stopped before the writer sealed its last segments. Nothing can
                    // recover unprocessed audio. Keep the warning even in a read-only recovery.
                    use crate::meetings::capture::losses::{Loss, Reason};
                    meta.transcribing = false;
                    meta.losses.push(Loss { start_ms: 0, end_ms: meta.seconds.saturating_mul(1000), reason: Reason::Interrupted });
                }
                // A release before `title_suggested` left the title of the AI waiting for a yes. A meeting with a summary takes
                // it now, as one that is recorded today; the file changes with the next thing that the person does.
                // The name that every call has stays waiting: it is no title.
                let waits = meta.suggested_title.clone().filter(|title| meta.title_auto && !crate::meetings::organize::is_generic(title));
                if let Some(title) = waits {
                    if unlocked.container.read(meeting, &[records::SUMMARY]).is_ok_and(|found| !found.is_empty()) {
                        meta.take_title(title);
                    }
                }
                unlocked.index.insert(meeting, meta);
            }
        }
        if !unlocked.container.is_damaged() && self.drop_old_voices(&mut unlocked).is_err() && unlocked.container.is_broken() {
            // The file changed and a step after it failed: the next unlock opens it again from disk. Any other failure (a full
            // drive) leaves the file as it was, no read answers the old voices, and the next unlock tries again.
            return Err(container::FAILED);
        }
        if !unlocked.container.is_damaged() && self.clear_mixed_voices(&mut unlocked).is_err() && unlocked.container.is_broken() {
            return Err(container::FAILED);
        }
        unlocked.folders = unlocked.container.read(LIBRARY, &[records::FOLDERS]).ok().and_then(|mut found| found.pop()).and_then(|(_, _, data)| records::decode(&data)).unwrap_or_default();
        if let Some((_, _, data)) = unlocked.container.read(LIBRARY, &[records::ORGANIZATION]).ok().and_then(|mut found| found.pop()) {
            match records::decode(&data) {
                Some(organization) => unlocked.organization = organization,
                None => unlocked.organization_unreadable = true,
            }
        }
        unlocked.backfill_tags();
        Ok(unlocked)
    }

    /// The recovery key that the Keychain holds, when the vault has a recovery phrase.
    fn stored_recovery(&self) -> Result<Option<Recovery>, Code> {
        let Some(bytes) = self.secrets.get(RECOVERY_NAME)? else {
            return Ok(None);
        };
        let (Some(salt), Some(key)) = (bytes.get(..16).and_then(|salt| salt.try_into().ok()), bytes.get(16..).and_then(SecretKey::from_slice)) else {
            return Ok(None);
        };
        Ok(Some(Recovery { salt, key }))
    }

    /// The recovery key that a new file must carry. A file that has a phrase while the Keychain lost its key would lose
    /// the phrase silently, so that is an error the person fixes by making a new phrase.
    fn recovery_to_keep(&self) -> Result<Option<Recovery>, Code> {
        let recovery = self.stored_recovery()?;
        if recovery.is_none() && matches!(container::recovery_wrap(&self.dir), Ok(Some(_))) {
            return Err(RECOVERY_LOST);
        }
        Ok(recovery)
    }

    /// Gives the file a new random vault key and drops the records of deleted meetings and the old versions of
    /// replaced records. With `rekey` one meeting also gets a new meeting key and keeps only some kinds of records.
    ///
    /// Two phases for the vault key: the Keychain gets the new key beside the old one (`NEXT_NAME`) before the file
    /// is written; the old key stays in `KEY_NAME` until the new file is renamed and the directory is flushed to the
    /// drive. Only then does `KEY_NAME` change. `unlock` finishes the step when a crash cut it. If the file changed
    /// and a step after it failed, the container is marked broken: `with` closes it, and the next unlock opens the
    /// file from disk with whichever key opens it.
    fn rotate(&self, unlocked: &mut Unlocked, rekey: Option<(u64, &[u8])>) -> Result<(), Code> {
        self.rotate_with(unlocked, rekey, Vec::new())
    }

    fn rotate_with(&self, unlocked: &mut Unlocked, rekey: Option<(u64, &[u8])>, replace: Vec<container::Replace>) -> Result<(), Code> {
        let recovery = self.recovery_to_keep()?;
        let next = SecretKey::random();
        self.secrets.set(NEXT_NAME, next.bytes())?;
        unlocked.container.rewrite(Rewrite { key: next.copy(), recovery, rekey, supersede: records::REPLACED, replace })?;
        let promoted = self.secrets.set(KEY_NAME, next.bytes()).and_then(|()| self.secrets.delete(NEXT_NAME));
        if promoted.is_err() {
            unlocked.container.mark_broken();
        }
        promoted
    }

    // ---- the recovery phrase ----

    /// Makes a recovery phrase (24 words) and returns it once. It replaces the phrase that came before. The vault
    /// keeps only a key that the phrase unwraps, never the words.
    pub fn create_recovery_phrase(&self) -> Result<Zeroizing<String>, Code> {
        let mut entropy = Zeroizing::new([0u8; crypto::KEY_LEN]);
        crypto::random(entropy.as_mut_slice());
        let phrase = bip39::Mnemonic::from_entropy(entropy.as_slice()).map_err(|_| container::FAILED)?;
        let mut salt = [0u8; crypto::SALT_LEN];
        crypto::random(&mut salt);
        let key = crypto::recovery_key(entropy.as_slice(), &salt);
        let mut stored = Zeroizing::new(salt.to_vec());
        stored.extend_from_slice(key.bytes());
        let mut inner = self.guard()?;
        let unlocked = inner.as_mut().ok_or(LOCKED)?;
        self.secrets.set(RECOVERY_NAME, &stored)?;
        self.rotate(unlocked, None)?;
        Ok(Zeroizing::new(phrase.to_string()))
    }

    /// Opens a vault whose Keychain item is gone with its recovery phrase, and puts the key back in the Keychain.
    pub fn recover(&self, words: &str) -> Result<(), Code> {
        let _one_at_a_time = self.gate.lock().map_err(|_| container::FAILED)?;
        if self.shut() {
            return Err(crate::meetings::recorder::BUSY);
        }
        if self.guard()?.is_some() {
            return Ok(());
        }
        let phrase = bip39::Mnemonic::parse(words.trim().to_lowercase()).map_err(|_| PHRASE_INVALID)?;
        let entropy = Zeroizing::new(phrase.to_entropy());
        if !container::exists(&self.dir) {
            return Err(NO_RECOVERY);
        }
        let (salt, wrapped) = container::recovery_wrap(&self.dir)?.ok_or(NO_RECOVERY)?;
        let recovery_key = crypto::recovery_key(&entropy, &salt);
        let key = crypto::open(&recovery_key, b"lw-w", &wrapped).ok().and_then(|bytes| SecretKey::from_slice(&bytes)).ok_or(PHRASE_INVALID)?;
        let container = Container::open(&self.dir, key.copy(), self.durable).map_err(|code| if code == container::WRONG_KEY { PHRASE_INVALID } else { code })?;
        let mut stored = Zeroizing::new(salt.to_vec());
        stored.extend_from_slice(recovery_key.bytes());
        self.secrets.set(KEY_NAME, key.bytes())?;
        self.secrets.set(RECOVERY_NAME, &stored)?;
        self.secrets.delete(NEXT_NAME)?;
        let unlocked = self.finish(container)?;
        *self.guard()? = Some(unlocked);
        self.refused.store(false, Ordering::SeqCst);
        Ok(())
    }

    // ---- the records ----

    fn with<T>(&self, work: impl FnOnce(&mut Unlocked) -> Result<T, Code>) -> Result<T, Code> {
        let mut inner = self.guard()?;
        let result = work(inner.as_mut().ok_or(LOCKED)?);
        // A rewrite that failed after its rename leaves a container that no longer matches the file: close it.
        if inner.as_ref().is_some_and(|unlocked| unlocked.container.is_broken()) {
            *inner = None;
            drop(inner);
            self.search.clear();
        }
        result
    }

    /// Starts a meeting and returns its id. The meeting is on disk at once, so a kill leaves it.
    pub fn create_meeting(&self, meta: Meta) -> Result<String, Code> {
        self.with(|unlocked| self.create_in(unlocked, meta).map(id_of))
    }

    fn create_in(&self, unlocked: &mut Unlocked, meta: Meta) -> Result<u64, Code> {
        let meeting = loop {
            let mut bytes = [0u8; 8];
            crypto::random(&mut bytes);
            let meeting = u64::from_le_bytes(bytes);
            if meeting != LIBRARY && !unlocked.container.has_meeting(meeting) {
                break meeting;
            }
        };
        unlocked.container.create_meeting(meeting)?;
        unlocked.container.append(meeting, records::META, &records::encode(&meta))?;
        unlocked.index.insert(meeting, meta);
        Ok(meeting)
    }

    /// Replaces the properties of a meeting.
    pub fn put_meta(&self, id: &str, meta: Meta) -> Result<(), Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            unlocked.container.append(meeting, records::META, &records::encode(&meta))?;
            unlocked.index.insert(meeting, meta);
            Ok(())
        })
    }

    /// Names the meeting with the title that a summary made from the content, or with the name that its call window showed,
    /// which is the meeting's own and goes first (`Meta::take_title`), unless it is one that every call has. Nothing once the title is the person's. Returns whether
    /// the title changed.
    pub fn suggest_title(&self, id: &str, title: &str) -> Result<bool, Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let mut meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
            let title = match meta.window_title.as_deref().filter(|name| !crate::meetings::organize::is_generic(name)) {
                Some(_) => match meta.suggested_title.clone() {
                    Some(name) => name,
                    None => return Ok(false),
                },
                None => title.to_owned(),
            };
            if !meta.take_title(title) {
                return Ok(false);
            }
            unlocked.container.append(meeting, records::META, &records::encode(&meta))?;
            unlocked.index.insert(meeting, meta);
            Ok(true)
        })
    }

    /// Keeps the name of the meeting that its call window showed, and proposes it as the title while the title is the
    /// recorder's own, with its date when the meeting is one that comes back (`place::title`). It takes the place of a title
    /// that the AI gave, unless it is one that every call has ("Meeting"). Whether anything changed.
    pub fn name_from_window(&self, id: &str, name: &str, language: crate::meetings::export::Language) -> Result<bool, Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let mut meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
            if meta.window_title.as_deref() == Some(name) {
                return Ok(false);
            }
            meta.window_title = Some(name.to_owned());
            if meta.title_open() && name != meta.title {
                let others: Vec<(String, Meta)> = unlocked.index.iter().filter(|(other, _)| **other != meeting).map(|(other, meta)| (id_of(*other), meta.clone())).collect();
                let recurring = crate::meetings::organize::place::comes_back(name, &unlocked.organization, &others);
                let title = crate::meetings::organize::place::title(Some(name), None, recurring, meta.started_at, language).unwrap_or_else(|| name.to_owned());
                if meta.title_suggested {
                    if !crate::meetings::organize::is_generic(name) {
                        meta.take_title(title);
                    }
                } else {
                    meta.suggested_title = Some(title);
                }
            }
            unlocked.container.append(meeting, records::META, &records::encode(&meta))?;
            unlocked.index.insert(meeting, meta);
            Ok(true)
        })
    }

    /// Adds a phrase of the transcript, or replaces the one with the same id. One record, durable when it returns:
    /// a killed app loses the last few seconds, never more.
    pub fn append_segment(&self, id: &str, segment: &Segment) -> Result<(), Code> {
        self.append(id, records::SEGMENT, &records::encode(segment))
    }

    /// Compare and write under one vault lock. An automatic pass may arrive after a person moved a phrase,
    /// confirmed its speaker or combined voices. Work only from the most recent sealed records. `change` hears whether the
    /// voice of the line has a name that the person confirmed.
    pub fn relabel_speakers(&self, id: &str, change: impl Fn(&Segment, bool) -> Option<String>) -> Result<Vec<Segment>, Code> {
        self.relabel(id, change)
    }

    /// The person made voices one (`Naming::identify`): their lines speak as `change` says, confirmed or not. Under the vault
    /// lock and from the newest lines, so a line that the end pass dropped or rewrote meanwhile never comes back.
    pub fn move_speakers(&self, id: &str, change: impl Fn(&Segment) -> Option<String>) -> Result<Vec<Segment>, Code> {
        self.relabel(id, |segment, _| change(segment))
    }

    fn relabel(&self, id: &str, change: impl Fn(&Segment, bool) -> Option<String>) -> Result<Vec<Segment>, Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let mut voices = Voices::default();
            let mut segments = BTreeMap::new();
            for (kind, _, data) in unlocked.container.read(meeting, &[records::SEGMENT, records::VOICES])? {
                if kind == records::VOICES {
                    voices = records::decode(&data).ok_or(container::FAILED)?;
                } else {
                    let segment: Segment = records::decode(&data).ok_or(container::FAILED)?;
                    segments.insert(segment.id, segment);
                }
            }
            let mut changed = Vec::new();
            for mut segment in segments.into_values() {
                let confirmed = segment.speaker.as_deref().is_some_and(|speaker| voices.confirmed(speaker));
                let Some(target) = change(&segment, confirmed) else { continue };
                let target = voices.resolve(&target);
                // A confirmed phrase is no longer a guess, even where the guess was right.
                if segment.speaker.as_deref() != Some(target) || segment.tentative {
                    segment.speaker = Some(target.to_owned());
                    segment.tentative = false;
                    unlocked.container.append(meeting, records::SEGMENT, &records::encode(&segment))?;
                    changed.push(segment);
                }
            }
            Ok(changed)
        })
    }

    /// The end-of-meeting pass: replaces every line of the transcript with `plan`'s, in one atomic rewrite of the file
    /// (`Container::rewrite_in_place`), so the old text does not stay in the file and a crash leaves either transcript whole.
    /// `plan` reads the newest lines and the voices under the same lock, so a person's change made while the pass ran
    /// counts; None keeps the transcript as it is. Nothing is written when the meeting let its transcript go since the pass
    /// began (`since`, `transcript_epoch`: deleted, or only its summary kept). What cites a line follows it: a dropped id
    /// points to the line that `Transcript::moved` names in the marked lines, the sources of the model's summary, the
    /// markers of the summary that the person edited and the sources of the tasks. A formatted line stays only where its
    /// line kept its id and its text. Returns the new lines, sorted by time.
    ///
    /// The vault key does not change (no Keychain write, unlike `delete`): the pass only refines text that the meeting
    /// already held under the same keys, so a new key would protect nothing more, and a Keychain failure here could only
    /// have broken the vault.
    pub fn replace_transcript(&self, id: &str, since: u64, plan: impl FnOnce(&[Segment], &Voices) -> Option<Transcript>) -> Result<Option<Vec<Segment>>, Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let let_go = self.epochs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&meeting).copied().unwrap_or(0) != since;
            if let_go || unlocked.index.get(&meeting).is_none_or(|meta| meta.summary_only) || !unlocked.container.has_meeting(meeting) {
                return Ok(None);
            }
            let mut voices = Voices::default();
            let mut segments: BTreeMap<u64, Segment> = BTreeMap::new();
            let mut formatted: BTreeMap<u64, records::Formatted> = BTreeMap::new();
            let (mut marked, mut summary, mut doc) = (None, None, None);
            for (kind, _, data) in unlocked.container.read(meeting, &[records::SEGMENT, records::VOICES, records::FORMATTED, records::MARKED, records::SUMMARY, records::SUMMARY_DOC])? {
                match kind {
                    records::VOICES => voices = records::decode(&data).ok_or(container::FAILED)?,
                    records::SEGMENT => {
                        let segment: Segment = records::decode(&data).ok_or(container::FAILED)?;
                        segments.insert(segment.id, segment);
                    }
                    records::FORMATTED => formatted.extend(records::decode::<records::Formatted>(&data).map(|line| (line.id, line))),
                    records::MARKED => marked = records::decode::<Vec<u64>>(&data),
                    // An empty record is a reset to the model's summary; a doc that does not parse is left as it is.
                    records::SUMMARY_DOC => doc = serde_json::from_slice::<Value>(&data).ok(),
                    _ => summary = records::decode::<Value>(&data),
                }
            }
            let mut current: Vec<Segment> = segments.values().cloned().collect();
            current.sort_by_key(|segment| (segment.start_ms, segment.id));
            let Some(Transcript { segments: mut lines, moved }) = plan(&current, &voices) else { return Ok(None) };
            lines.sort_by_key(|segment| (segment.start_ms, segment.id));
            // The pass heard what the live text says: nothing to write.
            if moved.is_empty() && lines == current {
                return Ok(Some(lines));
            }
            let kept: std::collections::HashSet<u64> = lines.iter().map(|line| line.id).collect();
            let follow = |id: u64| if kept.contains(&id) { Some(id) } else { moved.get(&id).copied().filter(|to| kept.contains(to)) };
            let mut add: Vec<(u8, Vec<u8>)> = lines.iter().map(|line| (records::SEGMENT, records::encode(line))).collect();
            let mut drop = vec![records::SEGMENT, records::FORMATTED];
            let same = |line: &&records::Formatted| lines.iter().any(|new| new.id == line.id && segments.get(&line.id).is_some_and(|old| old.text == new.text));
            add.extend(formatted.values().filter(same).map(|line| (records::FORMATTED, records::encode(line))));
            if let Some(marked) = marked {
                let mut marked: Vec<u64> = marked.into_iter().filter_map(follow).collect();
                marked.sort_unstable();
                marked.dedup();
                drop.push(records::MARKED);
                add.push((records::MARKED, records::encode(&marked)));
            }
            if let Some(mut summary) = summary {
                repoint_sources(&mut summary, &follow);
                drop.push(records::SUMMARY);
                add.push((records::SUMMARY, records::encode(&summary)));
            }
            if let Some(mut edited) = doc.clone() {
                repoint_markers(&mut edited, &follow);
                if Some(&edited) != doc.as_ref() {
                    drop.push(records::SUMMARY_DOC);
                    add.push((records::SUMMARY_DOC, edited.to_string().into_bytes()));
                }
            }
            let mut meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
            let before = meta.tasks.clone();
            for task in &mut meta.tasks {
                let mut seen = std::collections::HashSet::new();
                task.sources = task.sources.iter().copied().filter_map(follow).filter(|id| seen.insert(*id)).collect();
            }
            let meta_changed = meta.tasks != before;
            if meta_changed {
                drop.push(records::META);
                add.push((records::META, records::encode(&meta)));
            }
            unlocked.container.rewrite_in_place(records::REPLACED, container::Replace { meeting, drop, add })?;
            if meta_changed {
                unlocked.index.insert(meeting, meta);
            }
            let mut rewrites = self.rewrites.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let rewrite = rewrites.entry(meeting).or_default();
            *rewrite = PassRewrite { count: rewrite.count + 1, kept, moved };
            Ok(Some(lines))
        })
    }

    /// The formatted text of phrases, apart from the real text: the segments stay what was heard. `since` is where the
    /// transcript stood when the lines were read: nothing is written when it was let go or rewritten since (the words are gone).
    pub fn append_formatted(&self, id: &str, since: Stand, lines: &[records::Formatted]) -> Result<(), Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            self.standing(unlocked, meeting, since)?;
            if self.rewrites.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&meeting).map_or(0, |rewrite| rewrite.count) != since.rewrite {
                return Err(crate::meetings::NOT_FOUND);
            }
            lines.iter().try_for_each(|line| unlocked.container.append(meeting, records::FORMATTED, &records::encode(line)))
        })
    }

    /// Adds calls to what the meeting has used so far: one record, read and written again under one lock, so two passes that
    /// end together both count.
    pub fn add_usage(&self, id: &str, calls: Vec<crate::meetings::engine::Spent>) -> Result<(), Code> {
        if calls.is_empty() {
            return Ok(());
        }
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let mut lines: Vec<crate::meetings::engine::Spent> = match unlocked.container.read(meeting, &[records::USAGE])?.pop() {
                None => Vec::new(),
                Some((_, _, data)) => match records::decode(&data) {
                    Some(lines) => lines,
                    // A newer release wrote it: its sealed bytes stay, and these calls go uncounted.
                    None => {
                        eprintln!("Meetings: the usage record of a meeting is from a newer version; it is kept and not written");
                        return Ok(());
                    }
                },
            };
            crate::meetings::engine::spend::add(&mut lines, calls);
            unlocked.container.append(meeting, records::USAGE, &records::encode(&lines))
        })
    }

    /// Replaces the summary. Its shape belongs to the summary stage. The pending items of the meeting follow it until
    /// the person edits them. `since` is where the transcript stood when the summary's lines were read: a meeting that let
    /// its transcript go since (or keeps only its summary, whose names are settled) is not written, and a summary of lines
    /// that the end pass rewrote since cites the lines that hold its words now. Returns the summary as written.
    pub fn put_summary(&self, id: &str, since: Stand, summary: &Value) -> Result<Value, Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            self.standing(unlocked, meeting, since)?;
            let mut summary = summary.clone();
            if let Some(rewrite) = self.rewrites.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&meeting).filter(|rewrite| rewrite.count != since.rewrite) {
                repoint_sources(&mut summary, &|id| rewrite.follow(id));
            }
            let summary = &summary;
            let meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?;
            if !meta.tasks_edited {
                let tasks: Vec<Task> = summary.get("tasks").and_then(|tasks| serde_json::from_value(tasks.clone()).ok()).unwrap_or_default();
                if tasks != meta.tasks {
                    let meta = Meta { tasks, ..meta.clone() };
                    unlocked.container.append(meeting, records::META, &records::encode(&meta))?;
                    unlocked.index.insert(meeting, meta);
                }
            }
            unlocked.container.append(meeting, records::SUMMARY, &records::encode(summary))?;
            Ok(summary.clone())
        })
    }

    /// Replaces the notes of the meeting.
    pub fn put_notes(&self, id: &str, notes: &str) -> Result<(), Code> {
        self.append(id, records::NOTES, notes.as_bytes())
    }

    /// Replaces the moments that the person marked, in milliseconds on the meeting clock. They always reach the summary.
    pub fn put_marks(&self, id: &str, marks: &[u64]) -> Result<(), Code> {
        self.append(id, records::MARKS, &records::encode(&marks))
    }

    /// Adds a picture of shared screen content, or replaces the one with the same id.
    pub fn put_picture(&self, id: &str, info: &PictureInfo, bytes: &[u8]) -> Result<(), Code> {
        self.append(id, records::PICTURE, &records::encode_picture(info, bytes))
    }

    /// Adds the voice of a speaker of this meeting, or of the voices known across meetings when `id` is none.
    /// A meeting that keeps only its summary takes none (`append`): its voices went with its transcript.
    pub fn put_voiceprint(&self, id: Option<&str>, voiceprint: &Voiceprint) -> Result<(), Code> {
        match id {
            Some(id) => self.append(id, records::VOICEPRINT, &encode_voice(voiceprint)),
            None => self.with(|unlocked| {
                unlocked.container.append(LIBRARY, records::VOICEPRINT, &encode_voice(voiceprint))?;
                // Each change of a known voice is a whole record: past this many, only the newest of each voice stays.
                let known = unlocked.container.read(LIBRARY, &[records::VOICEPRINT])?;
                let total = known.len();
                let known = newest_voices(known);
                if total > known.len() + OLD_VOICES {
                    let add = known.iter().map(|print| (records::VOICEPRINT, encode_voice(print))).collect();
                    unlocked.container.rewrite_in_place(records::REPLACED, container::Replace { meeting: LIBRARY, drop: vec![records::VOICEPRINT], add })?;
                }
                Ok(())
            }),
        }
    }

    /// The names and proposals of the voices of a meeting. The newest record wins.
    pub fn put_voices(&self, id: &str, voices: &Voices) -> Result<(), Code> {
        self.append(id, records::VOICES, &records::encode(voices))
    }

    pub fn voices(&self, id: &str) -> Result<Voices, Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| Ok(unlocked.container.read(meeting, &[records::VOICES])?.pop().and_then(|(_, _, data)| records::decode(&data)).unwrap_or_default()))
    }

    /// The name of the call window that waits for a yes, while the title is still the automatic one. It never waits for the vault:
    /// the app reads it under its own lock, so a busy or locked vault answers none.
    pub fn suggested_title(&self, id: &str) -> Option<String> {
        let meeting = meeting_of(id).ok()?;
        let inner = self.inner.try_lock().ok()?;
        let meta = inner.as_ref()?.index.get(&meeting)?;
        meta.suggested_title.clone().filter(|_| meta.title_auto)
    }

    /// The title once it is no longer the recorder's own, and whether it is one that the AI gave and waits for a yes. Like
    /// `suggested_title`, it never waits for the vault: a busy or locked vault answers none.
    pub fn own_title(&self, id: &str) -> Option<(String, bool)> {
        let meeting = meeting_of(id).ok()?;
        let inner = self.inner.try_lock().ok()?;
        let meta = inner.as_ref()?.index.get(&meeting)?;
        (!meta.title_auto).then(|| (meta.title.clone(), meta.title_suggested))
    }

    /// Changes the properties of a meeting with a function, as one record.
    pub fn edit_meta(&self, id: &str, change: impl FnOnce(&mut Meta)) -> Result<(), Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let mut meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
            change(&mut meta);
            unlocked.container.append(meeting, records::META, &records::encode(&meta))?;
            unlocked.index.insert(meeting, meta);
            Ok(())
        })
    }

    /// Forgets a known voice. Its records are in the file under the library's key, and the file keeps every version
    /// of a record, so the library's records of voices are written again: a new key for the library, the old records
    /// of voices left out, and the voices that stay appended anew. A crash between the two steps loses the known
    /// voices, which the person names again; it never keeps the deleted one.
    pub fn delete_known_voice(&self, voice: &str) -> Result<(), Code> {
        self.with(|unlocked| {
            let mut kept = newest_voices(unlocked.container.read(LIBRARY, &[records::VOICEPRINT])?);
            let before = kept.len();
            kept.retain(|print| print.id != voice);
            if kept.len() == before {
                return Err(crate::meetings::NOT_FOUND);
            }
            self.rotate(unlocked, Some((LIBRARY, &[records::FOLDERS, records::GLOSSARY, records::OWNER_VOICE, records::ORGANIZATION, records::VOICES_CLEARED])))?;
            for print in &kept {
                unlocked.container.append(LIBRARY, records::VOICEPRINT, &encode_voice(print))?;
            }
            Ok(())
        })
    }

    /// Deletes every saved voice, the person's own too, that another model measured: they cannot be compared with what the
    /// app hears now, so the person names them again. The names that the meetings have stay. The library is written again
    /// under a new key, as `delete_known_voice` does, so the old numbers do not stay in the file.
    fn drop_old_voices(&self, unlocked: &mut Unlocked) -> Result<(), Code> {
        let known = unlocked.container.read(LIBRARY, &[records::VOICEPRINT])?;
        let owner = unlocked.container.read(LIBRARY, &[records::OWNER_VOICE])?;
        if known.iter().chain(&owner).all(|(_, _, data)| decode_voice(data).is_some()) {
            return Ok(());
        }
        let known = newest_voices(known);
        let owner = owner.last().and_then(|(_, _, data)| decode_voice(data));
        self.rotate(unlocked, Some((LIBRARY, &[records::FOLDERS, records::GLOSSARY, records::ORGANIZATION, records::VOICES_CLEARED])))?;
        for (kind, print) in known.iter().map(|print| (records::VOICEPRINT, print)).chain(owner.iter().map(|print| (records::OWNER_VOICE, print))) {
            unlocked.container.append(LIBRARY, kind, &encode_voice(print))?;
        }
        Ok(())
    }

    /// Once: the meetings of the releases that mixed voices lose who said each line, the names of their voices and their
    /// prints, and the library loses the known voices, which learned from them. Nothing can tell a right line from a wrong
    /// one, since the audio is gone. The lines keep their text, the ones of the person at this device stay theirs, and so
    /// does the person's own voice, which enrollment measured alone. A summary reads the same: its names are text from now on.
    ///
    /// It is one atomic rewrite under a new vault key, with the mark that it is done, so a crash leaves all or nothing.
    fn clear_mixed_voices(&self, unlocked: &mut Unlocked) -> Result<(), Code> {
        if !unlocked.container.read(LIBRARY, &[records::VOICES_CLEARED])?.is_empty() {
            return Ok(());
        }
        let mut replace = Vec::new();
        let mut changed = Vec::new();
        for (&meeting, meta) in &unlocked.index {
            // A meeting that cannot be read stays as it is, and the others go on.
            let Ok(found) = unlocked.container.read(meeting, &[records::SEGMENT, records::VOICES, records::VOICEPRINT, records::SUMMARY, records::SUMMARY_DOC]) else { continue };
            let mut segments: BTreeMap<u64, Segment> = BTreeMap::new();
            let (mut voices, mut summary, mut doc, mut prints) = (Voices::default(), None, None, false);
            let mut add = Vec::new();
            for (kind, _, data) in found {
                match kind {
                    records::SEGMENT => match records::decode::<Segment>(&data) {
                        Some(segment) => {
                            segments.insert(segment.id, segment);
                        }
                        None => add.push((records::SEGMENT, data.to_vec())),
                    },
                    records::VOICES => voices = records::decode(&data).unwrap_or_default(),
                    records::SUMMARY => summary = records::decode::<Value>(&data),
                    records::SUMMARY_DOC => doc = serde_json::from_slice::<Value>(&data).ok(),
                    _ => prints = true,
                }
            }
            let theirs = |segment: &Segment| segment.speaker.as_deref().is_some_and(|voice| voice != YOU);
            if !prints && voices == Voices::default() && !segments.values().any(theirs) {
                continue;
            }
            let roster = crate::meetings::summary::Roster::of(&voices, None, segments.values());
            let mut meta = meta.clone();
            meta.numbers = roster.numbers();
            meta.unnamed = 0;
            meta.waiting = false;
            let names: Vec<String> = voices.names.values().map(|name| crate::meetings::naming::name_key(name)).collect();
            meta.people.retain(|person| !names.contains(&crate::meetings::naming::name_key(person)));
            settle_tasks(&roster, &mut meta.tasks);
            let mut drop = vec![records::SEGMENT, records::VOICES, records::VOICEPRINT, records::META];
            if let Some(mut summary) = summary {
                roster.settle_names(&mut summary);
                drop.push(records::SUMMARY);
                add.push((records::SUMMARY, records::encode(&summary)));
            }
            if let Some(mut doc) = doc {
                roster.settle_doc(&mut doc);
                drop.push(records::SUMMARY_DOC);
                add.push((records::SUMMARY_DOC, doc.to_string().into_bytes()));
            }
            for mut segment in segments.into_values() {
                segment.speaker = segment.speaker.filter(|voice| voices.resolve(voice) == YOU).map(|_| YOU.to_owned());
                segment.tentative = false;
                add.push((records::SEGMENT, records::encode(&segment)));
            }
            add.push((records::META, records::encode(&meta)));
            replace.push(container::Replace { meeting, drop, add });
            changed.push((meeting, meta));
        }
        let done = records::encode(&true);
        if replace.is_empty() && unlocked.container.read(LIBRARY, &[records::VOICEPRINT])?.is_empty() {
            return unlocked.container.append(LIBRARY, records::VOICES_CLEARED, &done);
        }
        replace.push(container::Replace { meeting: LIBRARY, drop: vec![records::VOICEPRINT], add: vec![(records::VOICES_CLEARED, done)] });
        self.rotate_with(unlocked, None, replace)?;
        unlocked.index.extend(changed);
        Ok(())
    }

    /// The voice of the person at this device, as the embedding that enrollment measured. It is a unit vector and never
    /// leaves the device. The newest one wins.
    pub fn put_owner_voice(&self, embedding: &[f32]) -> Result<(), Code> {
        let print = Voiceprint { id: "you".into(), name: None, embedding: embedding.to_vec(), ..Voiceprint::default() };
        self.with(|unlocked| unlocked.container.append(LIBRARY, records::OWNER_VOICE, &encode_voice(&print)))
    }

    pub fn owner_voice(&self) -> Result<Option<Vec<f32>>, Code> {
        self.with(|unlocked| {
            let mut found = unlocked.container.read(LIBRARY, &[records::OWNER_VOICE])?;
            Ok(found.pop().and_then(|(_, _, data)| decode_voice(&data)).map(|print| print.embedding).filter(|embedding| !embedding.is_empty()))
        })
    }

    /// Forgets the voice of the person. The file keeps every version of a record, so the library is written again under a
    /// new key without it (the same way `delete_known_voice` does). Nothing else of the library changes.
    pub fn delete_owner_voice(&self) -> Result<(), Code> {
        self.with(|unlocked| self.rotate(unlocked, Some((LIBRARY, &[records::FOLDERS, records::GLOSSARY, records::VOICEPRINT, records::ORGANIZATION, records::VOICES_CLEARED]))))
    }

    /// The words of the person's meetings. The newest list wins.
    pub fn put_glossary(&self, words: &[String]) -> Result<(), Code> {
        self.with(|unlocked| unlocked.container.append(LIBRARY, records::GLOSSARY, &records::encode(&words.to_vec())))
    }

    pub fn glossary(&self) -> Result<Vec<String>, Code> {
        self.with(|unlocked| Ok(unlocked.container.read(LIBRARY, &[records::GLOSSARY])?.pop().and_then(|(_, _, data)| records::decode(&data)).unwrap_or_default()))
    }

    /// The voices of a meeting, or the known ones when `id` is none. The newest record of each voice wins, and one that
    /// another model measured does not count.
    pub fn voiceprints(&self, id: Option<&str>) -> Result<Vec<Voiceprint>, Code> {
        let meeting = id.map(meeting_of).transpose()?.unwrap_or(LIBRARY);
        self.with(|unlocked| Ok(newest_voices(unlocked.container.read(meeting, &[records::VOICEPRINT])?)))
    }

    /// Replaces the user's tree of folders. A meeting whose folder is gone goes back to Recientes (no folder).
    pub fn put_folders(&self, folders: Vec<Folder>) -> Result<(), Code> {
        self.with(|unlocked| {
            unlocked.container.append(LIBRARY, records::FOLDERS, &records::encode(&folders))?;
            let kept: std::collections::HashSet<&str> = folders.iter().map(|folder| folder.id.as_str()).collect();
            let orphans: Vec<u64> = unlocked.index.iter().filter(|(_, meta)| meta.folder.as_deref().is_some_and(|folder| !kept.contains(folder))).map(|(meeting, _)| *meeting).collect();
            for meeting in orphans {
                let meta = Meta { folder: None, ..unlocked.index[&meeting].clone() };
                unlocked.container.append(meeting, records::META, &records::encode(&meta))?;
                unlocked.index.insert(meeting, meta);
            }
            unlocked.folders = folders;
            Ok(())
        })
    }

    /// A meeting that keeps only its summary takes only what that keeps (`SUMMARY_KEEPS`) and the vectors that search makes
    /// from it: no line, formatted line, voice or picture comes back.
    fn append(&self, id: &str, sub: u8, data: &[u8]) -> Result<(), Code> {
        let meeting = meeting_of(id)?;
        let kept = records::SUMMARY_KEEPS.contains(&sub) || sub == records::EMBEDDINGS;
        self.with(|unlocked| {
            if unlocked.index.get(&meeting).is_none_or(|meta| meta.summary_only && !kept) {
                return Err(crate::meetings::NOT_FOUND);
            }
            unlocked.container.append(meeting, sub, data)
        })
    }

    /// The library: every meeting that the filter keeps, newest first, and the tree of folders and the tags.
    pub fn list(&self, filter: &crate::meetings::model::Filter) -> Result<Library, Code> {
        self.with(|unlocked| {
            let matches = |meta: &Meta| {
                let Filter { folder, tag, person, from, to } = filter;
                // An empty folder is the inbox: what is not filed.
                folder.as_ref().is_none_or(|folder| meta.folder.as_deref().unwrap_or_default() == folder)
                    && tag.as_ref().is_none_or(|tag| meta.tags.contains(tag))
                    && person.as_ref().is_none_or(|person| meta.people.contains(person))
                    && from.is_none_or(|from| meta.started_at >= from)
                    && to.is_none_or(|to| meta.started_at <= to)
            };
            let mut items: Vec<_> = unlocked.index.iter().filter(|(_, meta)| matches(meta)).map(|(meeting, meta)| meta.item(id_of(*meeting))).collect();
            items.sort_by(|a, b| b.started_at.cmp(&a.started_at).then_with(|| a.id.cmp(&b.id)));
            Ok(records::library(items, unlocked.folders.clone()))
        })
    }

    /// One meeting with everything the webview shows of it. Voiceprints are not part of it.
    pub fn read(&self, id: &str) -> Result<Meeting, Code> {
        self.read_standing(id).map(|(meeting, _)| meeting)
    }

    /// `read`, and where the transcript stood as it was read (`Stand`), under the same lock: a delete or keep-only either
    /// came before (and the lines are gone) or moves the stand after.
    pub fn read_standing(&self, id: &str) -> Result<(Meeting, Stand), Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let stand = self.stand(id);
            let meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
            let mut segments: BTreeMap<u64, Segment> = BTreeMap::new();
            let mut pictures: BTreeMap<u64, PictureInfo> = BTreeMap::new();
            let mut formatted: BTreeMap<u64, records::Formatted> = BTreeMap::new();
            let (mut summary, mut summary_doc, mut notes, mut marks, mut voices) = (None, None, String::new(), Vec::new(), Voices::default());
            let mut marked = Vec::new();
            let mut usage = Vec::new();
            for (sub, _, data) in unlocked.container.read(meeting, &[records::SEGMENT, records::SUMMARY, records::SUMMARY_DOC, records::NOTES, records::PICTURE, records::MARKS, records::MARKED, records::VOICES, records::FORMATTED, records::USAGE])? {
                match sub {
                    records::USAGE => usage = records::decode(&data).unwrap_or_default(),
                    records::FORMATTED => formatted.extend(records::decode::<records::Formatted>(&data).map(|line| (line.id, line))),
                    records::SEGMENT => segments.extend(records::decode::<Segment>(&data).map(|segment| (segment.id, segment))),
                    records::SUMMARY => summary = records::decode::<Value>(&data),
                    records::SUMMARY_DOC => summary_doc = Some(String::from_utf8_lossy(&data).into_owned()).filter(|doc| !doc.is_empty()),
                    records::NOTES => notes = String::from_utf8_lossy(&data).into_owned(),
                    records::MARKS => marks = records::decode::<Vec<u64>>(&data).unwrap_or_default(),
                    records::MARKED => marked = records::decode::<Vec<u64>>(&data).unwrap_or_default(),
                    records::VOICES => voices = records::decode(&data).unwrap_or_default(),
                    _ => pictures.extend(records::decode_picture(&data).map(|(info, _)| (info.id, info))),
                }
            }
            let mut segments: Vec<Segment> = segments.into_values().collect();
            segments.sort_by_key(|segment| (segment.start_ms, segment.id));
            let mut voices = voices.view();
            if !segments.iter().any(|segment| segment.speaker.as_deref().is_some_and(|voice| voice != YOU)) {
                voices.numbers.clone_from(&meta.numbers);
            }
            Ok((Meeting { item: meta.item(id_of(meeting)), transcribing: meta.transcribing, improving: meta.improving, improve_failed: meta.improve_failed, summary_only: meta.summary_only, loss_note: crate::meetings::capture::losses::worth_note(&meta.losses, meta.seconds), losses: meta.losses.clone(), losses_seen: meta.losses_seen, pauses: meta.pauses.clone(), segments, formatted: formatted.into_values().collect(), summary, edited: meta.tasks_edited || summary_doc.is_some(), summary_doc, notes, no_pictures: meta.no_pictures.clone().filter(|_| pictures.is_empty()), pictures: pictures.into_values().collect(), marks, marked, voices, usage }, stand))
        })
    }

    /// The bytes of one picture.
    pub fn picture(&self, id: &str, picture: u64) -> Result<(PictureInfo, Zeroizing<Vec<u8>>), Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let mut found = None;
            for (_, _, data) in unlocked.container.read(meeting, &[records::PICTURE])? {
                if let Some((info, bytes)) = records::decode_picture(&data).filter(|(info, _)| info.id == picture) {
                    found = Some((info, Zeroizing::new(bytes.to_vec())));
                }
            }
            found.ok_or(crate::meetings::NOT_FOUND)
        })
    }

    /// Changes the properties that the library edits, the notes, and the summary that the person edits.
    pub fn update(&self, id: &str, change: &Change) -> Result<(), Code> {
        let meeting = meeting_of(id)?;
        self.with(|unlocked| {
            let mut meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
            let mut learned = false;
            if let Some(base) = &change.expected_notes {
                let next = change.notes.as_deref().ok_or("badRequest")?;
                let saved = unlocked.container.read(meeting, &[records::NOTES])?.pop()
                    .map(|(_, _, data)| data).unwrap_or_default();
                // A retry may find its own write already committed. Reject a different edit before writing any field.
                if saved.as_slice() != base.as_bytes() && saved.as_slice() != next.as_bytes() {
                    return Err("meetingNotesConflict");
                }
            }
            if let Some(title) = &change.title {
                meta.title = title.clone();
                // Accepting the proposal and typing a title are the same: the title is the person's from now on.
                meta.title_auto = false;
                meta.title_suggested = false;
                meta.suggested_title = None;
            }
            // The person closed the meeting with this title in front of them. While its summary is still to come, a better
            // one may take its place.
            if change.seen_title.as_ref() == Some(&meta.title) && !meta.final_pending {
                meta.title_suggested = false;
            }
            if let Some(seen) = change.losses_seen {
                meta.losses_seen = seen;
            }
            if change.cover.is_some() {
                meta.cover = change.cover;
            }
            if let Some(favorite) = change.favorite {
                meta.favorite = favorite;
            }
            if let Some(folder) = &change.folder {
                if !folder.is_empty() && !unlocked.folders.iter().any(|known| &known.id == folder) {
                    return Err(crate::meetings::NOT_FOUND);
                }
                meta.folder = Some(folder.clone()).filter(|folder| !folder.is_empty());
                // The person's own placement stands against the classification, and the series learns where it goes.
                meta.placed_by_hand = true;
                meta.suggested = meta.suggested.take().map(|suggested| crate::meetings::organize::Suggested { folder: None, ..suggested }).filter(|suggested| !suggested.is_empty());
                if let Some(series) = meta.series.clone() {
                    unlocked.organization.series.entry(series).or_default().folder = meta.folder.clone();
                    learned = true;
                }
            }
            if let Some(kind) = &change.kind {
                if !kind.is_empty() && unlocked.organization.kind(kind).is_none() {
                    return Err(crate::meetings::NOT_FOUND);
                }
                meta.kind = Some(kind.clone()).filter(|kind| !kind.is_empty());
                meta.kind_by_hand = meta.kind.is_some();
                meta.suggested = meta.suggested.take().map(|suggested| crate::meetings::organize::Suggested { kind: None, ..suggested }).filter(|suggested| !suggested.is_empty());
                // The series learns the person's latest choice, as it does for the folder and for a suggestion they accept: the
                // next meetings of it inherit this type, and a cleared type leaves them nothing to inherit.
                if let Some(series) = meta.series.clone() {
                    unlocked.organization.series.entry(series).or_default().kind = meta.kind.clone();
                    learned = true;
                }
            }
            if let Some(tags) = &change.tags {
                meta.tags = tags.clone();
                for tag in tags {
                    learned |= unlocked.organization.tag(tag).is_none() && unlocked.organization.ensure_tag(tag, crate::meetings::organize::Origin::User).is_some();
                }
                if let Some(suggested) = meta.suggested.as_mut() {
                    suggested.tags.retain(|tag| !tags.contains(tag));
                }
            }
            if let Some(people) = &change.people {
                meta.people = people.clone();
            }
            if let Some(tasks) = &change.tasks {
                meta.tasks = tasks.clone();
                meta.tasks_edited = true;
            }
            if change.reset_summary {
                // The items come from the model's summary again, and the edited text goes.
                meta.tasks = match unlocked.container.read(meeting, &[records::SUMMARY])?.pop().and_then(|(_, _, data)| records::decode::<Value>(&data)) {
                    Some(summary) => summary.get("tasks").and_then(|tasks| serde_json::from_value(tasks.clone()).ok()).unwrap_or_default(),
                    None => Vec::new(),
                };
                meta.tasks_edited = false;
                unlocked.container.append(meeting, records::SUMMARY_DOC, b"")?;
            }
            unlocked.container.append(meeting, records::META, &records::encode(&meta))?;
            if learned {
                organize::save_organization(unlocked)?;
            }
            if let Some(notes) = &change.notes {
                unlocked.container.append(meeting, records::NOTES, notes.as_bytes())?;
            }
            if let Some(doc) = &change.summary_doc {
                unlocked.container.append(meeting, records::SUMMARY_DOC, doc.as_bytes())?;
            }
            if let Some(mark) = &change.mark {
                let mut marked = unlocked.container.read(meeting, &[records::MARKED])?.pop().and_then(|(_, _, data)| records::decode::<Vec<u64>>(&data)).unwrap_or_default();
                marked.retain(|segment| *segment != mark.segment);
                if mark.marked {
                    marked.push(mark.segment);
                    marked.sort_unstable();
                }
                unlocked.container.append(meeting, records::MARKED, &records::encode(&marked))?;
            }
            unlocked.index.insert(meeting, meta);
            Ok(())
        })
    }

    /// Deletes a meeting: its key is destroyed first (it cannot be opened from that step on), then the file gets a
    /// new vault key and is written again without it.
    pub fn delete(&self, id: &str) -> Result<(), Code> {
        let meeting = meeting_of(id)?;
        // What is kept outside the vault for it goes first, whatever comes of the rest.
        self.forget(id);
        self.with(|unlocked| {
            // First, under the lock: whatever read the lines before this stops before its next write or call.
            self.let_go(meeting);
            if !unlocked.container.has_meeting(meeting) {
                return Err(crate::meetings::NOT_FOUND);
            }
            // Before the key goes: a delete that cannot finish its rewrite must not leave the meeting half gone.
            self.recovery_to_keep()?;
            unlocked.container.destroy_meeting(meeting)?;
            unlocked.index.remove(&meeting);
            // The registry holds the call name of its series and its line in the undo: what no other meeting needs goes too,
            // and the rewrite keeps only this newest record.
            let id = id_of(meeting);
            // A meeting finds its series by its window title first, then by `series` (as the organizer does): either keeps it.
            let referenced: std::collections::HashSet<String> = unlocked
                .index
                .values()
                .flat_map(|meta| [meta.window_title.as_deref().and_then(crate::meetings::organize::series_key), meta.series.clone()])
                .flatten()
                .collect();
            let organization = &mut unlocked.organization;
            let before = organization.clone();
            organization.series.retain(|key, _| referenced.contains(key.as_str()));
            if let Some(undo) = organization.undo.as_mut() {
                undo.meetings.remove(&id);
                undo.applied.remove(&id);
                undo.series.retain(|key, _| referenced.contains(key.as_str()));
            }
            if *organization != before {
                organize::save_organization(unlocked)?;
            }
            self.rotate(unlocked, None)
        })
    }

    /// Keeps only the summary, the notes and the properties of a meeting. The transcript, the pictures and the
    /// voiceprints of it go with its old key: the kept records are sealed with a new meeting key, and the old key
    /// is not in the new file.
    pub fn keep_only_summary(&self, id: &str) -> Result<(), Code> {
        let meeting = meeting_of(id)?;
        self.forget(id);
        self.with(|unlocked| {
            // First, under the lock: whatever read the lines before this stops before its next write or call.
            self.let_go(meeting);
            let mut meta = unlocked.index.get(&meeting).ok_or(crate::meetings::NOT_FOUND)?.clone();
            // The voices of the meeting go with the transcript, and they are the only map from a token (`@{v3}`) to a name.
            // The names go into the summary, the edited summary and the tasks first, under the old key: a failure after
            // this step leaves a summary that reads the same with or without the voices.
            let mut summary = None;
            let mut doc = None;
            let mut voices = Voices::default();
            let mut segments: BTreeMap<u64, Segment> = BTreeMap::new();
            for (kind, _, data) in unlocked.container.read(meeting, &[records::SUMMARY, records::SUMMARY_DOC, records::VOICES, records::SEGMENT])? {
                match kind {
                    records::SEGMENT => segments.extend(records::decode::<Segment>(&data).map(|segment| (segment.id, segment))),
                    records::SUMMARY => summary = records::decode::<Value>(&data),
                    records::SUMMARY_DOC => doc = serde_json::from_slice::<Value>(&data).ok(),
                    _ => voices = records::decode(&data).unwrap_or_default(),
                }
            }
            let roster = crate::meetings::summary::Roster::of(&voices, None, segments.values());
            if let Some(mut settled) = summary.clone() {
                roster.settle_names(&mut settled);
                if Some(&settled) != summary.as_ref() {
                    unlocked.container.append(meeting, records::SUMMARY, &records::encode(&settled))?;
                }
            }
            if let Some(mut settled) = doc.clone() {
                roster.settle_doc(&mut settled);
                if Some(&settled) != doc.as_ref() {
                    unlocked.container.append(meeting, records::SUMMARY_DOC, settled.to_string().as_bytes())?;
                }
            }
            let before = (meta.tasks.clone(), meta.numbers.clone());
            settle_tasks(&roster, &mut meta.tasks);
            // "Person 3" stays Person 3 with no lines to count from. A second try, after the lines went, keeps what the first left.
            if !segments.is_empty() {
                meta.numbers = roster.numbers();
            }
            if (&meta.tasks, &meta.numbers) != (&before.0, &before.1) {
                unlocked.container.append(meeting, records::META, &records::encode(&meta))?;
                unlocked.index.insert(meeting, meta.clone());
            }
            meta.summary_only = true;
            meta.waiting = false;
            // An end pass that reads the meeting now writes nothing (`replace_transcript`).
            meta.improving = false;
            meta.improve_failed = false;
            meta.final_pending = false;
            meta.format_pending = false;
            // The transcript goes first. A failure after it leaves a meeting without its transcript that still
            // lacks the mark, and the next retention pass does the step again; the other order could mark a
            // meeting done while its transcript stayed in the file.
            self.rotate(unlocked, Some((meeting, records::SUMMARY_KEEPS)))?;
            unlocked.container.append(meeting, records::META, &records::encode(&meta))?;
            unlocked.index.insert(meeting, meta);
            Ok(())
        })
    }
}

/// Writes the names into tasks that must read without the voices of their meeting (`Roster::settle_names`).
fn settle_tasks(roster: &crate::meetings::summary::Roster, tasks: &mut Vec<Task>) {
    if let Ok(mut settled) = serde_json::to_value(&*tasks) {
        roster.settle_names(&mut settled);
        if let Ok(settled) = serde_json::from_value(settled) {
            *tasks = settled;
        }
    }
}

/// How many old versions of the known voices the file keeps before it is written again without them.
const OLD_VOICES: usize = 200;

/// The model that measures the voices now. Another one makes every saved voice useless (`Vault::drop_old_voices`).
const VOICE_MODEL: &str = crate::meetings::models::VOICE_EMBEDDING.sha256;

fn encode_voice(print: &Voiceprint) -> Vec<u8> {
    records::encode(&Voiceprint { model: VOICE_MODEL.to_owned(), ..print.clone() })
}

fn decode_voice(data: &[u8]) -> Option<Voiceprint> {
    records::decode::<Voiceprint>(data).filter(|print| print.model == VOICE_MODEL)
}

/// The newest record of each voice, by id.
fn newest_voices(records: Vec<container::Record>) -> Vec<Voiceprint> {
    let voices: BTreeMap<String, Voiceprint> = records.iter().filter_map(|(_, _, data)| decode_voice(data)).map(|print| (print.id.clone(), print)).collect();
    voices.into_values().collect()
}

#[cfg(test)]
mod tests;
