//! The own container: one append-only file of padded, sealed records. Ported from `poc/meetings/p3-vault`
//! (backend B), which passed every check of its `RESULTS.md`.
//!
//! File: a header of 256 bytes, then records. Each record is
//!   `length u32 | header sealed with the vault key | body`.
//! The header (kind, sub kind, meeting, sequence, body length) is bound to the record's offset. The body of a data
//! record is sealed with the key of its meeting. The body of a key record is that meeting key sealed with the vault
//! key. Every record is padded so its stored size is a multiple of 4096 bytes, so key and data records look alike.
//!
//! Records only append. Two things write in place: deleting a meeting overwrites the body of its key record with
//! random bytes, and `rewrite` makes a new file (new vault key, a meeting without its deleted records or with only
//! some kinds) and renames it over the old one. Nothing that is not ciphertext reaches the disk: no temporary file,
//! no log, and the only file besides the vault is the half-made `.compact` one, which holds ciphertext too.

use super::crypto::{self, SecretKey, SALT_LEN, SEAL_OVERHEAD};
use crate::platform::{self, Code};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

pub const FILE_NAME: &str = "vault.lwv";
const COMPACT_NAME: &str = "vault.lwv.compact";
const MAGIC: &[u8; 8] = b"LWVAULT2";
const VERSION: u32 = 1;
const HEADER_LEN: u64 = 256;
/// The check value that proves a key opens the header.
const CHECK_TEXT: &[u8] = b"lazy-worker-vault";
const CHECK_AT: usize = 128;
const RECOVERY_AT: usize = 32;
const RECOVERY_LEN: usize = SEAL_OVERHEAD + crypto::KEY_LEN;
const HEADER_PLAIN: usize = 1 + 1 + 8 + 8 + 4;
const HEADER_SEALED: usize = HEADER_PLAIN + SEAL_OVERHEAD;
/// Bytes of a record outside its body plaintext.
const RECORD_EXTRA: usize = 4 + HEADER_SEALED + SEAL_OVERHEAD;
/// The largest body of one record. A picture is far below it.
pub const MAX_RECORD: usize = 64 * 1024 * 1024;

const T_KEY: u8 = 1;
const T_DATA: u8 = 2;

/// The container failed for a reason that the person cannot fix: the disk, or a file that is not a vault.
pub const FAILED: Code = "vaultFailed";
/// The key does not open this vault.
pub const WRONG_KEY: Code = "vaultKeyWrong";
/// A record does not authenticate or does not open. The file is left as it is.
pub const CORRUPT: Code = "vaultCorrupt";
/// The file is damaged in the middle. What comes before the damage opens and reads; nothing is written, and nothing
/// is deleted, so the person (or a later version) can still recover the rest.
pub const READ_ONLY: Code = "vaultReadOnly";
pub const NO_MEETING: Code = "meetingNotFound";
pub const TOO_LARGE: Code = "vaultTooLarge";

fn io_failed<T>(result: io::Result<T>) -> Result<T, Code> {
    result.map_err(|_| FAILED)
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    kind: u8,
    sub: u8,
    meeting: u64,
    seq: u64,
    offset: u64,
    total: u64,
}

/// What opens the vault key when the Keychain item is gone: the vault key sealed with a key from the recovery phrase.
pub struct Recovery {
    pub salt: [u8; SALT_LEN],
    pub key: SecretKey,
}

/// What a rewrite changes.
pub struct Rewrite<'a> {
    /// The vault key of the new file.
    pub key: SecretKey,
    pub recovery: Option<Recovery>,
    /// Gives one meeting a new meeting key and keeps only the records of these sub kinds.
    pub rekey: Option<(u64, &'a [u8])>,
    /// Sub kinds whose newer record replaces the older ones: only the newest of each stays in the new file.
    pub supersede: &'a [u8],
    /// Replaces records of one meeting in the same atomic rewrite: none of its records of the `drop` sub kinds goes to the
    /// new file, and `add` (sub kind, data) follows at its end, sealed with the meeting's key. Never with `rekey` of the
    /// same meeting.
    pub replace: Option<Replace>,
}

/// Records of one meeting that a rewrite replaces (`Rewrite::replace`).
pub struct Replace {
    pub meeting: u64,
    pub drop: Vec<u8>,
    pub add: Vec<(u8, Vec<u8>)>,
}

pub struct Container {
    file: File,
    path: PathBuf,
    dir: PathBuf,
    key: SecretKey,
    durable: bool,
    end: u64,
    entries: Vec<Entry>,
    keys: BTreeMap<u64, SecretKey>,
    key_at: BTreeMap<u64, Entry>,
    deleted: BTreeSet<u64>,
    next_seq: BTreeMap<u64, u64>,
    /// Bytes cut from a torn last record when the vault opened.
    pub torn_bytes: u64,
    /// Where the first record that cannot be trusted starts. The container reads what is before it and writes nothing.
    damaged_at: Option<u64>,
    /// A rewrite failed after the rename: this state no longer matches the file. The vault locks and opens again.
    broken: bool,
    /// The last write of a record failed (a full disk, say). The next one that lands clears it.
    write_failed: bool,
}

fn build_header(key: &SecretKey, recovery: Option<&Recovery>) -> Vec<u8> {
    let mut header = vec![0u8; HEADER_LEN as usize];
    header[..8].copy_from_slice(MAGIC);
    header[8..12].copy_from_slice(&VERSION.to_le_bytes());
    if let Some(recovery) = recovery {
        header[12] = 1;
        header[16..32].copy_from_slice(&recovery.salt);
        let wrapped = crypto::seal(&recovery.key, b"lw-w", key.bytes());
        debug_assert_eq!(wrapped.len(), RECOVERY_LEN);
        header[RECOVERY_AT..RECOVERY_AT + RECOVERY_LEN].copy_from_slice(&wrapped);
    }
    let check = crypto::seal(key, &header[..CHECK_AT], CHECK_TEXT);
    header[CHECK_AT..CHECK_AT + check.len()].copy_from_slice(&check);
    header
}

/// Makes a rename or a new file durable. With `durable` the drive is asked to flush too (`F_FULLFSYNC`, as SQLite does
/// for its directory): a plain `fsync` can leave a rename undone after a power loss.
fn sync_dir(dir: &Path, durable: bool) -> Result<(), Code> {
    io_failed(File::open(dir).and_then(|directory| platform::sync(&directory, durable)))
}

pub fn exists(dir: &Path) -> bool {
    std::fs::metadata(dir.join(FILE_NAME)).map(|meta| meta.len() > 0).unwrap_or(false)
}

/// One record read back: sub kind, sequence, data.
pub type Record = (u8, u64, Zeroizing<Vec<u8>>);

/// The salt and the wrapped vault key of a recovery phrase.
pub type RecoveryWrap = ([u8; SALT_LEN], Vec<u8>);

/// The salt and the wrapped vault key of the recovery phrase, when the vault has one. No key is needed to read them.
pub fn recovery_wrap(dir: &Path) -> Result<Option<RecoveryWrap>, Code> {
    let file = io_failed(File::open(dir.join(FILE_NAME)))?;
    let mut header = [0u8; HEADER_LEN as usize];
    io_failed(platform::read_at(&file, &mut header, 0))?;
    if &header[..8] != MAGIC {
        return Err(FAILED);
    }
    if header[12] != 1 {
        return Ok(None);
    }
    let salt = header[16..32].try_into().map_err(|_| FAILED)?;
    Ok(Some((salt, header[RECOVERY_AT..RECOVERY_AT + RECOVERY_LEN].to_vec())))
}

impl Container {
    fn blank(file: File, dir: &Path, key: SecretKey, durable: bool) -> Self {
        Self {
            file,
            path: dir.join(FILE_NAME),
            dir: dir.to_path_buf(),
            key,
            durable,
            end: HEADER_LEN,
            entries: Vec::new(),
            keys: BTreeMap::new(),
            key_at: BTreeMap::new(),
            deleted: BTreeSet::new(),
            next_seq: BTreeMap::new(),
            torn_bytes: 0,
            damaged_at: None,
            broken: false,
            write_failed: false,
        }
    }

    /// Whether the file is damaged in the middle. It reads up to the damage and takes no write.
    pub fn is_damaged(&self) -> bool {
        self.damaged_at.is_some()
    }

    /// Marks this container as no longer matching its file, so the vault closes it and opens the file again.
    pub fn mark_broken(&mut self) {
        self.broken = true;
    }

    /// Whether a rewrite failed after the rename, so the caller must close this container and open the file again.
    pub fn is_broken(&self) -> bool {
        self.broken
    }

    /// Whether a write may land: the file is not damaged or out of step, and the last write did not fail.
    pub fn takes_writes(&self) -> bool {
        self.writable().is_ok() && !self.write_failed
    }

    fn writable(&self) -> Result<(), Code> {
        if self.broken {
            return Err(FAILED);
        }
        if self.damaged_at.is_some() {
            return Err(READ_ONLY);
        }
        Ok(())
    }

    /// The bytes of records that a newer record of a replaced kind made useless, and that a rewrite would drop.
    pub fn superseded_bytes(&self, supersede: &[u8]) -> u64 {
        let newest = self.newest_of(supersede);
        self.entries.iter().filter(|entry| self.is_superseded(entry, &newest)).map(|entry| entry.total).sum()
    }

    fn newest_of(&self, supersede: &[u8]) -> BTreeMap<(u64, u8), u64> {
        let mut newest: BTreeMap<(u64, u8), u64> = BTreeMap::new();
        for entry in self.entries.iter().filter(|entry| entry.kind == T_DATA && supersede.contains(&entry.sub) && !self.deleted.contains(&entry.meeting)) {
            let seq = newest.entry((entry.meeting, entry.sub)).or_default();
            *seq = (*seq).max(entry.seq);
        }
        newest
    }

    fn is_superseded(&self, entry: &Entry, newest: &BTreeMap<(u64, u8), u64>) -> bool {
        entry.kind == T_DATA && !self.deleted.contains(&entry.meeting) && newest.get(&(entry.meeting, entry.sub)).is_some_and(|seq| entry.seq < *seq)
    }

    /// Makes an empty vault. It fails when a file is already there.
    pub fn create(dir: &Path, key: SecretKey, recovery: Option<&Recovery>, durable: bool) -> Result<Self, Code> {
        let _ = std::fs::remove_file(dir.join(COMPACT_NAME));
        // A crash while the first header was written leaves an empty file.
        if !exists(dir) {
            let _ = std::fs::remove_file(dir.join(FILE_NAME));
        }
        let file = io_failed(platform::open_private(&dir.join(FILE_NAME), true))?;
        io_failed(platform::write_at(&file, &build_header(&key, recovery), 0))?;
        io_failed(platform::sync(&file, durable))?;
        sync_dir(dir, durable)?;
        Ok(Self::blank(file, dir, key, durable))
    }

    /// Opens a vault that `key` opens. A cut or torn last record is dropped. A record in the middle that does not
    /// authenticate stops the open and leaves the file as it is.
    pub fn open(dir: &Path, key: SecretKey, durable: bool) -> Result<Self, Code> {
        // A rewrite that never finished left only ciphertext; drop it. The old file is whole until the rename.
        let _ = std::fs::remove_file(dir.join(COMPACT_NAME));
        let file = io_failed(platform::open_private(&dir.join(FILE_NAME), false))?;
        let mut header = [0u8; HEADER_LEN as usize];
        io_failed(platform::read_at(&file, &mut header, 0))?;
        if &header[..8] != MAGIC || u32::from_le_bytes(header[8..12].try_into().map_err(|_| FAILED)?) != VERSION {
            return Err(FAILED);
        }
        let check_len = SEAL_OVERHEAD + CHECK_TEXT.len();
        match crypto::open(&key, &header[..CHECK_AT], &header[CHECK_AT..CHECK_AT + check_len]) {
            Ok(text) if text.as_slice() == CHECK_TEXT => {}
            _ => return Err(WRONG_KEY),
        }
        let mut container = Self::blank(file, dir, key, durable);
        container.scan()?;
        Ok(container)
    }

    fn file_len(&self) -> Result<u64, Code> {
        Ok(io_failed(self.file.metadata())?.len())
    }

    /// Whether the `rest` bytes of the file from `offset` are all zero.
    fn zeros_from(&self, offset: u64, rest: u64) -> Result<bool, Code> {
        let mut chunk = vec![0u8; 64 * 1024];
        let mut done = 0u64;
        while done < rest {
            let size = chunk.len().min((rest - done) as usize);
            io_failed(platform::read_at(&self.file, &mut chunk[..size], offset + done))?;
            if chunk[..size].iter().any(|byte| *byte != 0) {
                return Ok(false);
            }
            done += size as u64;
        }
        Ok(true)
    }

    fn scan(&mut self) -> Result<(), Code> {
        self.entries.clear();
        self.keys.clear();
        self.key_at.clear();
        self.deleted.clear();
        self.next_seq.clear();
        self.damaged_at = None;
        let len = self.file_len()?;
        let mut offset = HEADER_LEN;
        let mut prefix = [0u8; 4 + HEADER_SEALED];
        while offset < len {
            let rest = len - offset;
            let mut total = 0u64;
            let mut header = None;
            if rest >= prefix.len() as u64 {
                io_failed(platform::read_at(&self.file, &mut prefix, offset))?;
                total = 4 + u32::from_le_bytes(prefix[..4].try_into().map_err(|_| FAILED)?) as u64;
                header = crypto::open(&self.key, &crypto::header_aad(offset), &prefix[4..]).ok();
            }
            // The file only appends, so a write that a crash cut is the last record, and a cut record has these marks:
            // too few bytes to hold its header, a header that is whole and a body that reaches past the end, a length
            // that a writer could have made and that reaches past the end, or a tail of zeros (after a power loss the
            // file can reach its new length before the data). Anything else that does not authenticate is damage.
            let torn = match &header {
                Some(header) => {
                    // The header is authenticated and carries the length of the body: the prefix must agree with it.
                    let body_len = u32::from_le_bytes(header[18..22].try_into().map_err(|_| FAILED)?) as u64;
                    if total != 4 + HEADER_SEALED as u64 + body_len || total < RECORD_EXTRA as u64 {
                        self.damaged_at = Some(offset);
                        break;
                    }
                    total > rest
                }
                None => rest < prefix.len() as u64 || (total > rest && Self::plausible_total(total)) || self.zeros_from(offset, rest)?,
            };
            if torn {
                self.torn_bytes = rest;
                io_failed(self.file.set_len(offset))?;
                io_failed(platform::sync(&self.file, self.durable))?;
                break;
            }
            let Some(header) = header else {
                self.damaged_at = Some(offset);
                break;
            };
            let entry = Entry {
                kind: header[0],
                sub: header[1],
                meeting: u64::from_le_bytes(header[2..10].try_into().map_err(|_| FAILED)?),
                seq: u64::from_le_bytes(header[10..18].try_into().map_err(|_| FAILED)?),
                offset,
                total,
            };
            match entry.kind {
                T_KEY => {
                    let body = self.read_body(&entry)?;
                    // A destroyed key fails authentication: the meeting is gone.
                    match crypto::open(&self.key, &crypto::key_aad(entry.meeting), &body).ok().and_then(|plain| crypto::unpad(&plain).and_then(SecretKey::from_slice)) {
                        Some(meeting_key) => {
                            self.keys.insert(entry.meeting, meeting_key);
                            self.next_seq.entry(entry.meeting).or_insert(0);
                        }
                        None => {
                            self.deleted.insert(entry.meeting);
                        }
                    }
                    self.key_at.insert(entry.meeting, entry);
                }
                T_DATA => {
                    let next = self.next_seq.entry(entry.meeting).or_insert(0);
                    *next = (*next).max(entry.seq + 1);
                }
                _ => {
                    self.damaged_at = Some(offset);
                    break;
                }
            }
            self.entries.push(entry);
            offset += total;
        }
        for meeting in &self.deleted {
            self.keys.remove(meeting);
            self.next_seq.remove(meeting);
        }
        self.end = offset.min(self.file_len()?);
        Ok(())
    }

    /// Whether a writer could have made a record of this stored size: a whole number of blocks, no larger than one
    /// record can be. A length that a flipped bit made fails this most of the time.
    fn plausible_total(total: u64) -> bool {
        total.is_multiple_of(crypto::PAD_TO as u64) && total >= RECORD_EXTRA as u64 && total <= (MAX_RECORD + RECORD_EXTRA + crypto::PAD_TO) as u64
    }

    fn read_body(&self, entry: &Entry) -> Result<Vec<u8>, Code> {
        let start = 4 + HEADER_SEALED as u64;
        let mut body = vec![0u8; (entry.total - start) as usize];
        io_failed(platform::read_at(&self.file, &mut body, entry.offset + start))?;
        Ok(body)
    }

    /// Seals the header for `offset`.
    fn seal_header(key: &SecretKey, offset: u64, kind: u8, sub: u8, meeting: u64, seq: u64, body_len: usize) -> Vec<u8> {
        let mut plain = [0u8; HEADER_PLAIN];
        plain[0] = kind;
        plain[1] = sub;
        plain[2..10].copy_from_slice(&meeting.to_le_bytes());
        plain[10..18].copy_from_slice(&seq.to_le_bytes());
        plain[18..22].copy_from_slice(&(body_len as u32).to_le_bytes());
        crypto::seal(key, &crypto::header_aad(offset), &plain)
    }

    fn record_bytes(header: &[u8], body: &[u8]) -> Vec<u8> {
        let total = 4 + header.len() + body.len();
        debug_assert_eq!(total % crypto::PAD_TO, 0);
        let mut record = Vec::with_capacity(total);
        record.extend_from_slice(&((total - 4) as u32).to_le_bytes());
        record.extend_from_slice(header);
        record.extend_from_slice(body);
        record
    }

    /// Seals and writes one record with a single write, then syncs. When it returns, a killed process loses nothing
    /// of it, and with `durable` neither does a power loss.
    fn write_record(&mut self, kind: u8, sub: u8, meeting: u64, seq: u64, body: &[u8]) -> Result<Entry, Code> {
        self.writable()?;
        let offset = self.end;
        let header = Self::seal_header(&self.key, offset, kind, sub, meeting, seq, body.len());
        let record = Self::record_bytes(&header, body);
        let written = io_failed(platform::write_at(&self.file, &record, offset)).and_then(|()| io_failed(platform::sync(&self.file, self.durable)));
        self.write_failed = written.is_err();
        written?;
        self.end = offset + record.len() as u64;
        let entry = Entry { kind, sub, meeting, seq, offset, total: record.len() as u64 };
        self.entries.push(entry);
        Ok(entry)
    }

    pub fn create_meeting(&mut self, meeting: u64) -> Result<(), Code> {
        if self.key_at.contains_key(&meeting) {
            return Err(FAILED);
        }
        let key = SecretKey::random();
        let plain = crypto::pad(key.bytes(), RECORD_EXTRA);
        let body = crypto::seal(&self.key, &crypto::key_aad(meeting), &plain);
        let entry = self.write_record(T_KEY, 0, meeting, 0, &body)?;
        self.key_at.insert(meeting, entry);
        self.keys.insert(meeting, key);
        self.next_seq.insert(meeting, 0);
        Ok(())
    }

    /// Adds one record to a meeting. Durable against a process kill when it returns.
    pub fn append(&mut self, meeting: u64, sub: u8, data: &[u8]) -> Result<(), Code> {
        if data.len() > MAX_RECORD {
            return Err(TOO_LARGE);
        }
        let seq = *self.next_seq.get(&meeting).ok_or(NO_MEETING)?;
        let key = self.keys.get(&meeting).ok_or(NO_MEETING)?;
        let body = crypto::seal(key, &crypto::record_aad(meeting, seq), &crypto::pad(data, RECORD_EXTRA));
        self.write_record(T_DATA, sub, meeting, seq, &body)?;
        self.next_seq.insert(meeting, seq + 1);
        Ok(())
    }

    /// The meetings that can be opened.
    pub fn meetings(&self) -> Vec<u64> {
        self.keys.keys().copied().collect()
    }

    /// For each meeting, the sequence number of its newest data record of one of the given sub kinds. A change to any of
    /// them raises it, so the search index tells what to read again without decrypting anything.
    pub fn newest(&self, subs: &[u8]) -> BTreeMap<u64, u64> {
        let mut newest = BTreeMap::new();
        for entry in self.entries.iter().filter(|entry| entry.kind == T_DATA && subs.contains(&entry.sub)) {
            let seq: &mut u64 = newest.entry(entry.meeting).or_default();
            *seq = (*seq).max(entry.seq);
        }
        newest
    }

    pub fn has_meeting(&self, meeting: u64) -> bool {
        self.keys.contains_key(&meeting)
    }

    /// The records of a meeting of the given sub kinds, in the order they were written: sub kind, sequence, data.
    pub fn read(&self, meeting: u64, subs: &[u8]) -> Result<Vec<Record>, Code> {
        let key = self.keys.get(&meeting).ok_or(NO_MEETING)?;
        let mut out = Vec::new();
        for entry in self.entries.iter().filter(|entry| entry.kind == T_DATA && entry.meeting == meeting && subs.contains(&entry.sub)) {
            let body = self.read_body(entry)?;
            let plain = crypto::open(key, &crypto::record_aad(meeting, entry.seq), &body).map_err(|_| CORRUPT)?;
            out.push((entry.sub, entry.seq, Zeroizing::new(crypto::unpad(&plain).ok_or(CORRUPT)?.to_vec())));
        }
        Ok(out)
    }

    /// Destroys the key of a meeting: its body in the key record is overwritten with random bytes and synced. From
    /// here on no record of the meeting can be opened. `rewrite` then drops them from the file.
    pub fn destroy_meeting(&mut self, meeting: u64) -> Result<(), Code> {
        self.writable()?;
        let entry = *self.key_at.get(&meeting).ok_or(NO_MEETING)?;
        let start = 4 + HEADER_SEALED as u64;
        let mut noise = vec![0u8; (entry.total - start) as usize];
        crypto::random(&mut noise);
        io_failed(platform::write_at(&self.file, &noise, entry.offset + start))?;
        io_failed(platform::sync(&self.file, self.durable))?;
        self.keys.remove(&meeting);
        self.next_seq.remove(&meeting);
        self.deleted.insert(meeting);
        Ok(())
    }

    /// Whether the file still holds the records of a deleted meeting.
    pub fn has_garbage(&self) -> bool {
        !self.deleted.is_empty()
    }

    /// Writes a new file with a new vault key, without the records of deleted meetings, and renames it over the
    /// old one. The old file is whole until the rename, and a crash before it leaves a `.compact` file of ciphertext
    /// that the next open drops. Nothing is decrypted into a file: a body is copied as it is, except the key records
    /// (sealed again with the new vault key) and the records of a re-keyed meeting.
    ///
    /// Order, as SQLite and `man fsync` ask for it on macOS: the new file is written and flushed with `F_FULLFSYNC`,
    /// renamed, and the directory is flushed the same way. Only then does the caller change the Keychain, so the old
    /// vault key is there until the new file is durable. After the rename this container holds the new file and key
    /// at once; if a step after it fails, the container is marked broken and the caller closes it and opens the file again.
    pub fn rewrite(&mut self, plan: Rewrite) -> Result<(), Code> {
        self.rewrite_with(plan, None)
    }

    /// `rewrite` with the vault key and the header that the file has now: the records of one meeting are replaced and the
    /// old versions of `supersede` kinds dropped, in the same atomic steps, and the Keychain is not involved.
    pub fn rewrite_in_place(&mut self, supersede: &[u8], replace: Replace) -> Result<(), Code> {
        let mut header = vec![0u8; HEADER_LEN as usize];
        io_failed(platform::read_at(&self.file, &mut header, 0))?;
        self.rewrite_with(Rewrite { key: self.key.copy(), recovery: None, rekey: None, supersede, replace: Some(replace) }, Some(header))
    }

    fn rewrite_with(&mut self, plan: Rewrite, header: Option<Vec<u8>>) -> Result<(), Code> {
        self.writable()?;
        let temporary_path = self.dir.join(COMPACT_NAME);
        let _ = std::fs::remove_file(&temporary_path);
        let temporary = io_failed(platform::open_private(&temporary_path, true))?;
        let result = self.rewrite_into(&temporary, &plan, header.as_deref()).and_then(|()| io_failed(platform::sync(&temporary, self.durable)));
        if result.is_err() {
            drop(temporary);
            let _ = std::fs::remove_file(&temporary_path);
            return result;
        }
        io_failed(std::fs::rename(&temporary_path, &self.path))?;
        self.file = temporary;
        self.key = plan.key;
        self.broken = true;
        sync_dir(&self.dir, self.durable)?;
        self.scan()?;
        self.broken = false;
        Ok(())
    }

    fn rewrite_into(&self, temporary: &File, plan: &Rewrite, header: Option<&[u8]>) -> Result<(), Code> {
        let header = header.map_or_else(|| build_header(&plan.key, plan.recovery.as_ref()), <[u8]>::to_vec);
        io_failed(platform::write_at(temporary, &header, 0))?;
        let new_meeting_key = plan.rekey.map(|_| SecretKey::random());
        let newest = self.newest_of(plan.supersede);
        if let Some(replace) = &plan.replace {
            if plan.rekey.is_some_and(|(meeting, _)| meeting == replace.meeting) || replace.add.iter().any(|(_, data)| data.len() > MAX_RECORD) {
                return Err(FAILED);
            }
        }
        let replaced = |entry: &Entry| plan.replace.as_ref().is_some_and(|replace| entry.kind == T_DATA && entry.meeting == replace.meeting && replace.drop.contains(&entry.sub));
        let mut at = HEADER_LEN;
        for entry in self.entries.iter().filter(|entry| !self.deleted.contains(&entry.meeting) && !self.is_superseded(entry, &newest) && !replaced(entry)) {
            let body = self.read_body(entry)?;
            let rekeyed = matches!(plan.rekey, Some((meeting, _)) if meeting == entry.meeting);
            let body = match entry.kind {
                T_KEY => {
                    let plain = if rekeyed {
                        crypto::pad(new_meeting_key.as_ref().ok_or(FAILED)?.bytes(), RECORD_EXTRA)
                    } else {
                        let plain = crypto::open(&self.key, &crypto::key_aad(entry.meeting), &body).map_err(|_| CORRUPT)?;
                        Zeroizing::new(plain.to_vec())
                    };
                    crypto::seal(&plan.key, &crypto::key_aad(entry.meeting), &plain)
                }
                _ if rekeyed => {
                    if !plan.rekey.is_some_and(|(_, keep)| keep.contains(&entry.sub)) {
                        continue;
                    }
                    let old = self.keys.get(&entry.meeting).ok_or(CORRUPT)?;
                    let aad = crypto::record_aad(entry.meeting, entry.seq);
                    let plain = crypto::open(old, &aad, &body).map_err(|_| CORRUPT)?;
                    crypto::seal(new_meeting_key.as_ref().ok_or(FAILED)?, &aad, &plain)
                }
                _ => body,
            };
            let header = Self::seal_header(&plan.key, at, entry.kind, entry.sub, entry.meeting, entry.seq, body.len());
            let record = Self::record_bytes(&header, &body);
            io_failed(platform::write_at(temporary, &record, at))?;
            at += record.len() as u64;
        }
        if let Some(replace) = &plan.replace {
            let key = self.keys.get(&replace.meeting).ok_or(NO_MEETING)?;
            let first = *self.next_seq.get(&replace.meeting).ok_or(NO_MEETING)?;
            for (seq, (sub, data)) in (first..).zip(&replace.add) {
                let body = crypto::seal(key, &crypto::record_aad(replace.meeting, seq), &crypto::pad(data, RECORD_EXTRA));
                let header = Self::seal_header(&plan.key, at, T_DATA, *sub, replace.meeting, seq, body.len());
                let record = Self::record_bytes(&header, &body);
                io_failed(platform::write_at(temporary, &record, at))?;
                at += record.len() as u64;
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes a torn record at the end, as a crash in the middle of a write would leave it (test hook).
    #[cfg(test)]
    pub fn write_torn_tail(&mut self, bytes: usize) -> Result<(), Code> {
        let mut junk = vec![0u8; bytes];
        crypto::random(&mut junk);
        junk[..4].copy_from_slice(&(8188u32).to_le_bytes());
        io_failed(platform::write_at(&self.file, &junk, self.end))?;
        io_failed(platform::sync(&self.file, self.durable))
    }

    /// Where the first record of a meeting starts in the file (test hook).
    #[cfg(test)]
    pub fn first_offset_of(&self, meeting: u64) -> Option<u64> {
        self.entries.iter().find(|entry| entry.meeting == meeting).map(|entry| entry.offset)
    }

    /// The sealed bodies of the records of a meeting as they are on disk (test hook).
    #[cfg(test)]
    pub fn sealed_bodies(&self, meeting: u64) -> Result<Vec<Vec<u8>>, Code> {
        self.entries.iter().filter(|entry| entry.kind == T_DATA && entry.meeting == meeting).map(|entry| self.read_body(entry)).collect()
    }
}
