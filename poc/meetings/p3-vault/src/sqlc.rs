//! Backend A: SQLCipher. SQLCipher encrypts every page of the database, its
//! rollback journal and its WAL with the page key. On top, each record payload
//! is sealed with its meeting key, which is stored wrapped by the vault key.

use crate::crypto::{self, SALT_LEN};
use crate::secure::SecretKey;
use crate::{Record, Result, Sync, Vault};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use zeroize::{Zeroize, Zeroizing};

pub const DB_NAME: &str = "vault.db";
pub const SALT_NAME: &str = "vault.salt";

pub struct SqlVault {
    conn: Connection,
    dir: PathBuf,
    wrap_key: SecretKey,
    keys: HashMap<u64, SecretKey>,
    next_seq: HashMap<u64, u64>,
}

fn hex(bytes: &[u8]) -> Zeroizing<String> {
    let mut s = Zeroizing::new(String::with_capacity(bytes.len() * 2));
    for b in bytes {
        s.push(char::from(b"0123456789abcdef"[(b >> 4) as usize]));
        s.push(char::from(b"0123456789abcdef"[(b & 15) as usize]));
    }
    s
}

/// Applies the settings that keep SQLite from writing plain data.
pub fn configure(conn: &Connection, page_key: &SecretKey, temp_store: &str, sync: Sync) -> Result<()> {
    let mut sql = Zeroizing::new(String::new());
    sql.push_str("PRAGMA key = \"x'");
    sql.push_str(&hex(page_key.bytes()));
    sql.push_str("'\";");
    conn.execute_batch(&sql)?;
    sql.zeroize();
    // Fails here with a wrong key ("file is not a database").
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))?;
    conn.execute_batch(&format!(
        "PRAGMA cipher_memory_security = ON;
         PRAGMA temp_store = {temp_store};
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = FULL;
         PRAGMA fullfsync = {};
         PRAGMA secure_delete = ON;
         PRAGMA mmap_size = 0;",
        if sync == Sync::Full { "ON" } else { "OFF" }
    ))?;
    Ok(())
}

impl SqlVault {
    pub fn open(dir: &Path, passphrase: &[u8], sync: Sync) -> Result<Self> {
        crate::spy::install();
        let salt_path = dir.join(SALT_NAME);
        let salt: [u8; SALT_LEN] = match std::fs::read(&salt_path) {
            Ok(b) => b.as_slice().try_into()?,
            Err(_) => {
                let mut s = [0u8; SALT_LEN];
                crypto::random(&mut s);
                std::fs::write(&salt_path, s)?;
                s
            }
        };
        let (page_key, wrap_key) = crypto::derive(passphrase, &salt)?;
        let conn = Connection::open(dir.join(DB_NAME))?;
        configure(&conn, &page_key, "MEMORY", sync)?;
        drop(page_key);
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS keys(meeting INTEGER PRIMARY KEY, wrapped BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS records(
                 id INTEGER PRIMARY KEY, meeting INTEGER NOT NULL,
                 seq INTEGER NOT NULL, sealed BLOB NOT NULL);
             CREATE INDEX IF NOT EXISTS records_meeting ON records(meeting, seq);",
        )?;
        let mut vault = SqlVault { conn, dir: dir.to_path_buf(), wrap_key, keys: HashMap::new(), next_seq: HashMap::new() };
        vault.load_keys()?;
        Ok(vault)
    }

    fn load_keys(&mut self) -> Result<()> {
        let mut stmt = self.conn.prepare(
            "SELECT k.meeting, k.wrapped, coalesce((SELECT max(seq) + 1 FROM records r WHERE r.meeting = k.meeting), 0)
             FROM keys k",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?, r.get::<_, i64>(2)?)))?;
        for row in rows {
            let (meeting, wrapped, next) = row?;
            let meeting = meeting as u64;
            let plain = crypto::open(&self.wrap_key, &crypto::key_aad(meeting), &wrapped)?;
            self.keys.insert(meeting, SecretKey::from_slice(&plain));
            self.next_seq.insert(meeting, next as u64);
        }
        Ok(())
    }
}

impl Vault for SqlVault {
    fn create_meeting(&mut self) -> Result<u64> {
        let id: i64 = self.conn.query_row("SELECT coalesce(max(meeting), 0) + 1 FROM keys", [], |r| r.get(0))?;
        let id = id as u64;
        let key = SecretKey::random();
        let wrapped = crypto::seal(&self.wrap_key, &crypto::key_aad(id), key.bytes());
        self.conn.execute("INSERT INTO keys(meeting, wrapped) VALUES (?1, ?2)", params![id as i64, wrapped])?;
        self.keys.insert(id, key);
        self.next_seq.insert(id, 0);
        Ok(id)
    }

    fn append(&mut self, meeting: u64, kind: u8, t_ms: u64, data: &[u8]) -> Result<()> {
        let key = self.keys.get(&meeting).ok_or("no such meeting")?;
        let seq = self.next_seq[&meeting];
        let content = crypto::encode_record(kind, t_ms, data);
        let plain = crypto::pad(&content, crypto::SEAL_OVERHEAD);
        let sealed = crypto::seal(key, &crypto::record_aad(meeting, seq), &plain);
        self.conn.execute(
            "INSERT INTO records(meeting, seq, sealed) VALUES (?1, ?2, ?3)",
            params![meeting as i64, seq as i64, sealed],
        )?;
        self.next_seq.insert(meeting, seq + 1);
        Ok(())
    }

    fn meetings(&mut self) -> Result<Vec<u64>> {
        let mut ids: Vec<u64> = self.keys.keys().copied().collect();
        ids.sort();
        Ok(ids)
    }

    fn read(&mut self, meeting: u64) -> Result<Vec<Record>> {
        let wrapped: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT wrapped FROM keys WHERE meeting = ?1", [meeting as i64], |r| r.get(0))
            .optional()?;
        let wrapped = wrapped.ok_or("meeting key not found")?;
        let key = SecretKey::from_slice(&crypto::open(&self.wrap_key, &crypto::key_aad(meeting), &wrapped)?);
        let mut stmt = self.conn.prepare("SELECT seq, sealed FROM records WHERE meeting = ?1 ORDER BY seq")?;
        let rows = stmt.query_map([meeting as i64], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (seq, sealed) = row?;
            let plain = crypto::open(&key, &crypto::record_aad(meeting, seq as u64), &sealed)?;
            out.push(crypto::decode_record(crypto::unpad(&plain)?)?);
        }
        Ok(out)
    }

    fn delete_meeting(&mut self, meeting: u64) -> Result<()> {
        // Key first, in its own durable transaction: once it commits, the
        // records cannot be read even if the next step never runs.
        self.conn.execute("DELETE FROM keys WHERE meeting = ?1", [meeting as i64])?;
        self.keys.remove(&meeting);
        self.next_seq.remove(&meeting);
        self.conn.execute("DELETE FROM records WHERE meeting = ?1", [meeting as i64])?;
        Ok(())
    }

    fn compact(&mut self) -> Result<()> {
        self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }

    fn sealed_payloads(&mut self, meeting: u64) -> Result<Vec<Vec<u8>>> {
        let mut stmt = self.conn.prepare("SELECT sealed FROM records WHERE meeting = ?1 ORDER BY seq")?;
        let rows = stmt.query_map([meeting as i64], |r| r.get::<_, Vec<u8>>(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    fn disk_bytes(&self) -> Result<u64> {
        crate::dir_bytes(&self.dir)
    }
}
