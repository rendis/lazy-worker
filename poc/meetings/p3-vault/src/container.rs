//! Backend B: one append-only container file.
//!
//! File: a 128-byte header, then records. Each record is
//!   len u32 | header sealed with the vault key | body sealed with a key
//! The header (kind, meeting, seq) is bound to the record's offset. The body
//! of a data record is sealed with its meeting key; the body of a key record
//! is the meeting key sealed with the vault key. Every record is padded so its
//! stored size is a multiple of 4096 bytes. Records only ever append, except
//! that deleting a meeting overwrites its key record body with random bytes.

use crate::crypto::{self, SALT_LEN, SEAL_OVERHEAD};
use crate::secure::SecretKey;
use crate::{Record, Result, Sync, Vault};
use std::collections::{BTreeMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "vault.lwv";
const COMPACT_NAME: &str = "vault.lwv.compact";
const MAGIC: &[u8; 8] = b"LWVAULT1";
const HEADER_LEN: u64 = 128;
const HEADER_PLAIN: usize = 1 + 8 + 8 + 4;
const HEADER_SEALED: usize = HEADER_PLAIN + SEAL_OVERHEAD;
/// Bytes of a record outside its body plaintext.
const RECORD_EXTRA: usize = 4 + HEADER_SEALED + SEAL_OVERHEAD;

const T_KEY: u8 = 1;
const T_DATA: u8 = 2;
const T_TOMB: u8 = 3;

struct Entry {
    kind: u8,
    meeting: u64,
    seq: u64,
    off: u64,
    total: u64,
}

pub struct FileVault {
    file: File,
    path: PathBuf,
    dir: PathBuf,
    vault_key: SecretKey,
    sync: Sync,
    end: u64,
    entries: Vec<Entry>,
    keys: BTreeMap<u64, SecretKey>,
    key_off: BTreeMap<u64, u64>,
    deleted: HashSet<u64>,
    next_seq: BTreeMap<u64, u64>,
    /// Bytes cut from a torn last record when the vault opened.
    pub torn_bytes: u64,
}

fn header_aad(off: u64) -> [u8; 12] {
    let mut aad = [0u8; 12];
    aad[..4].copy_from_slice(b"lw-h");
    aad[4..].copy_from_slice(&off.to_le_bytes());
    aad
}

fn sync_file(file: &File, sync: Sync) -> Result<()> {
    let fd = file.as_raw_fd();
    // SAFETY: fd is an open descriptor owned by `file`.
    let rc = unsafe {
        match sync {
            Sync::Normal => libc::fsync(fd),
            Sync::Full => libc::fcntl(fd, libc::F_FULLFSYNC),
        }
    };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

fn sync_dir(dir: &Path) -> Result<()> {
    File::open(dir)?.sync_all()?;
    Ok(())
}

fn build_header(salt: &[u8; SALT_LEN], key: &SecretKey) -> Vec<u8> {
    let (m, t, p) = crypto::argon2_params();
    let mut h = Vec::with_capacity(HEADER_LEN as usize);
    h.extend_from_slice(MAGIC);
    h.extend_from_slice(&1u32.to_le_bytes());
    h.extend_from_slice(&m.to_le_bytes());
    h.extend_from_slice(&t.to_le_bytes());
    h.extend_from_slice(&p.to_le_bytes());
    h.extend_from_slice(salt);
    let check = crypto::seal(key, &h.clone(), b"lazy-worker-vault");
    h.extend_from_slice(&check);
    h.resize(HEADER_LEN as usize, 0);
    h
}

impl FileVault {
    pub fn open(dir: &Path, passphrase: &[u8], sync: Sync) -> Result<Self> {
        let path = dir.join(FILE_NAME);
        // A compaction that never finished left only ciphertext; drop it.
        let _ = std::fs::remove_file(dir.join(COMPACT_NAME));
        let mut file = OpenOptions::new().read(true).write(true).create(true).mode(0o600).open(&path)?;
        let vault_key;
        if file.metadata()?.len() == 0 {
            let mut salt = [0u8; SALT_LEN];
            crypto::random(&mut salt);
            vault_key = crypto::derive(passphrase, &salt)?.0;
            file.write_all(&build_header(&salt, &vault_key))?;
            sync_file(&file, sync)?;
            sync_dir(dir)?;
        } else {
            let mut h = [0u8; HEADER_LEN as usize];
            file.read_exact_at(&mut h, 0)?;
            if &h[..8] != MAGIC {
                return Err("not a vault file".into());
            }
            let salt: [u8; SALT_LEN] = h[24..40].try_into()?;
            vault_key = crypto::derive(passphrase, &salt)?.0;
            let check_len = SEAL_OVERHEAD + b"lazy-worker-vault".len();
            crypto::open(&vault_key, &h[..40], &h[40..40 + check_len]).map_err(|_| "wrong passphrase")?;
        }
        let mut v = FileVault {
            file,
            path,
            dir: dir.to_path_buf(),
            vault_key,
            sync,
            end: HEADER_LEN,
            entries: Vec::new(),
            keys: BTreeMap::new(),
            key_off: BTreeMap::new(),
            deleted: HashSet::new(),
            next_seq: BTreeMap::new(),
            torn_bytes: 0,
        };
        v.scan()?;
        Ok(v)
    }

    fn scan(&mut self) -> Result<()> {
        let len = self.file.metadata()?.len();
        let mut off = HEADER_LEN;
        let mut prefix = [0u8; 4 + HEADER_SEALED];
        while off < len {
            let rest = len - off;
            let ok = rest >= prefix.len() as u64 && {
                self.file.read_exact_at(&mut prefix, off)?;
                let total = 4 + u32::from_le_bytes(prefix[..4].try_into()?) as u64;
                total <= rest && total >= RECORD_EXTRA as u64
            };
            let header = if ok { crypto::open(&self.vault_key, &header_aad(off), &prefix[4..]).ok() } else { None };
            let Some(h) = header else {
                // Only the last record can be torn, because the file only
                // appends. Anything after a bad record is also cut.
                self.torn_bytes = rest;
                self.file.set_len(off)?;
                sync_file(&self.file, self.sync)?;
                break;
            };
            let total = 4 + u32::from_le_bytes(prefix[..4].try_into()?) as u64;
            let kind = h[0];
            let meeting = u64::from_le_bytes(h[1..9].try_into()?);
            let seq = u64::from_le_bytes(h[9..17].try_into()?);
            match kind {
                T_KEY => {
                    let body = self.read_body(off, total)?;
                    // A destroyed key fails authentication: the meeting is gone.
                    if let Ok(plain) = crypto::open(&self.vault_key, &crypto::key_aad(meeting), &body) {
                        self.keys.insert(meeting, SecretKey::from_slice(crypto::unpad(&plain)?));
                        self.next_seq.entry(meeting).or_insert(0);
                    } else {
                        self.deleted.insert(meeting);
                    }
                    self.key_off.insert(meeting, off);
                }
                T_DATA => {
                    let next = self.next_seq.entry(meeting).or_insert(0);
                    *next = (*next).max(seq + 1);
                }
                T_TOMB => {
                    self.deleted.insert(meeting);
                }
                _ => return Err("unknown record kind".into()),
            }
            self.entries.push(Entry { kind, meeting, seq, off, total });
            off += total;
        }
        for m in &self.deleted {
            self.keys.remove(m);
        }
        self.end = off;
        Ok(())
    }

    fn read_body(&self, off: u64, total: u64) -> Result<Vec<u8>> {
        let start = 4 + HEADER_SEALED as u64;
        let mut body = vec![0u8; (total - start) as usize];
        self.file.read_exact_at(&mut body, off + start)?;
        Ok(body)
    }

    /// Seals and writes one record with a single write, then syncs.
    fn write_record(&mut self, kind: u8, meeting: u64, seq: u64, body: &[u8]) -> Result<()> {
        let off = self.end;
        let mut h = [0u8; HEADER_PLAIN];
        h[0] = kind;
        h[1..9].copy_from_slice(&meeting.to_le_bytes());
        h[9..17].copy_from_slice(&seq.to_le_bytes());
        h[17..21].copy_from_slice(&(body.len() as u32).to_le_bytes());
        let header = crypto::seal(&self.vault_key, &header_aad(off), &h);
        let total = 4 + header.len() + body.len();
        let mut rec = Vec::with_capacity(total);
        rec.extend_from_slice(&((total - 4) as u32).to_le_bytes());
        rec.extend_from_slice(&header);
        rec.extend_from_slice(body);
        debug_assert_eq!(total % crypto::PAD_TO, 0);
        self.file.write_all_at(&rec, off)?;
        sync_file(&self.file, self.sync)?;
        self.end = off + total as u64;
        self.entries.push(Entry { kind, meeting, seq, off, total: total as u64 });
        Ok(())
    }

    fn padded(content: &[u8]) -> zeroize::Zeroizing<Vec<u8>> {
        crypto::pad(content, RECORD_EXTRA)
    }

    /// Writes a torn record at the end, as a crash in the middle of a write
    /// would leave it (test hook).
    pub fn write_torn_tail(&mut self, bytes: usize) -> Result<()> {
        let mut junk = vec![0u8; bytes];
        crypto::random(&mut junk);
        junk[..4].copy_from_slice(&(8192u32).to_le_bytes());
        self.file.write_all_at(&junk, self.end)?;
        sync_file(&self.file, self.sync)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Vault for FileVault {
    fn create_meeting(&mut self) -> Result<u64> {
        let id = self.key_off.keys().next_back().copied().unwrap_or(0) + 1;
        let key = SecretKey::random();
        let plain = Self::padded(key.bytes());
        let body = crypto::seal(&self.vault_key, &crypto::key_aad(id), &plain);
        self.key_off.insert(id, self.end);
        self.write_record(T_KEY, id, 0, &body)?;
        self.keys.insert(id, key);
        self.next_seq.insert(id, 0);
        Ok(id)
    }

    fn append(&mut self, meeting: u64, kind: u8, t_ms: u64, data: &[u8]) -> Result<()> {
        let seq = *self.next_seq.get(&meeting).ok_or("no such meeting")?;
        let key = self.keys.get(&meeting).ok_or("no such meeting")?;
        let content = crypto::encode_record(kind, t_ms, data);
        let body = crypto::seal(key, &crypto::record_aad(meeting, seq), &Self::padded(&content));
        self.write_record(T_DATA, meeting, seq, &body)?;
        self.next_seq.insert(meeting, seq + 1);
        Ok(())
    }

    fn meetings(&mut self) -> Result<Vec<u64>> {
        Ok(self.keys.keys().copied().collect())
    }

    fn read(&mut self, meeting: u64) -> Result<Vec<Record>> {
        // Read the key from the file, not from memory, so a deleted key shows.
        let off = *self.key_off.get(&meeting).ok_or("meeting key not found")?;
        let total = self.entries.iter().find(|e| e.off == off).ok_or("key record missing")?.total;
        let key_body = self.read_body(off, total)?;
        let plain = crypto::open(&self.vault_key, &crypto::key_aad(meeting), &key_body)?;
        let key = SecretKey::from_slice(crypto::unpad(&plain)?);
        let mut out = Vec::new();
        for e in self.entries.iter().filter(|e| e.kind == T_DATA && e.meeting == meeting) {
            let body = self.read_body(e.off, e.total)?;
            let plain = crypto::open(&key, &crypto::record_aad(meeting, e.seq), &body)?;
            out.push(crypto::decode_record(crypto::unpad(&plain)?)?);
        }
        Ok(out)
    }

    fn delete_meeting(&mut self, meeting: u64) -> Result<()> {
        let off = *self.key_off.get(&meeting).ok_or("no such meeting")?;
        let total = self.entries.iter().find(|e| e.off == off).ok_or("key record missing")?.total;
        // Overwrite the wrapped key in place, then sync: from here on the
        // records of this meeting cannot be opened.
        let start = 4 + HEADER_SEALED as u64;
        let mut noise = vec![0u8; (total - start) as usize];
        crypto::random(&mut noise);
        self.file.write_all_at(&noise, off + start)?;
        sync_file(&self.file, self.sync)?;
        self.keys.remove(&meeting);
        self.deleted.insert(meeting);
        let tomb = crypto::seal(&self.vault_key, b"lw-t", &Self::padded(&[]));
        self.write_record(T_TOMB, meeting, 0, &tomb)
    }

    fn compact(&mut self) -> Result<()> {
        let tmp_path = self.dir.join(COMPACT_NAME);
        let mut tmp = OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&tmp_path)?;
        let mut header = [0u8; HEADER_LEN as usize];
        self.file.read_exact_at(&mut header, 0)?;
        tmp.write_all(&header)?;
        let mut new_off = HEADER_LEN;
        for e in self.entries.iter().filter(|e| !self.deleted.contains(&e.meeting)) {
            let body = self.read_body(e.off, e.total)?;
            // Only the header is sealed again, for its new offset. The body is
            // copied as ciphertext; nothing is decrypted here.
            let mut h = [0u8; HEADER_PLAIN];
            h[0] = e.kind;
            h[1..9].copy_from_slice(&e.meeting.to_le_bytes());
            h[9..17].copy_from_slice(&e.seq.to_le_bytes());
            h[17..21].copy_from_slice(&(body.len() as u32).to_le_bytes());
            let sealed = crypto::seal(&self.vault_key, &header_aad(new_off), &h);
            let mut rec = Vec::with_capacity(e.total as usize);
            rec.extend_from_slice(&((e.total - 4) as u32).to_le_bytes());
            rec.extend_from_slice(&sealed);
            rec.extend_from_slice(&body);
            tmp.write_all(&rec)?;
            new_off += e.total;
        }
        sync_file(&tmp, self.sync)?;
        std::fs::rename(&tmp_path, &self.path)?;
        sync_dir(&self.dir)?;
        tmp.seek(SeekFrom::Start(0))?;
        self.file = tmp;
        self.entries.clear();
        self.keys.clear();
        self.key_off.clear();
        self.deleted.clear();
        self.next_seq.clear();
        self.scan()
    }

    fn sealed_payloads(&mut self, meeting: u64) -> Result<Vec<Vec<u8>>> {
        self.entries
            .iter()
            .filter(|e| e.kind == T_DATA && e.meeting == meeting)
            .map(|e| self.read_body(e.off, e.total))
            .collect()
    }

    fn disk_bytes(&self) -> Result<u64> {
        crate::dir_bytes(&self.dir)
    }
}
