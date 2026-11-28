//! P3: two vault backends behind one trait.
//!
//! A (`sqlc`): SQLCipher pages + a per-meeting key layer on each record.
//! B (`container`): an own append-only file of padded, sealed records.

pub mod container;
pub mod crypto;
pub mod secure;
pub mod spy;
pub mod sqlc;

use std::path::Path;
use zeroize::Zeroizing;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + std::marker::Sync>>;

pub const KIND_TEXT: u8 = 1;
pub const KIND_PICTURE: u8 = 2;

pub struct Record {
    pub kind: u8,
    pub t_ms: u64,
    pub data: Zeroizing<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sync {
    /// `fsync` (or SQLite synchronous=FULL): survives a process kill.
    Normal,
    /// `F_FULLFSYNC` (or SQLite fullfsync=ON): also asks the drive to flush.
    Full,
}

pub trait Vault {
    fn create_meeting(&mut self) -> Result<u64>;
    /// Durable against a process kill when it returns.
    fn append(&mut self, meeting: u64, kind: u8, t_ms: u64, data: &[u8]) -> Result<()>;
    fn meetings(&mut self) -> Result<Vec<u64>>;
    fn read(&mut self, meeting: u64) -> Result<Vec<Record>>;
    /// Destroys the meeting key first, then drops its records.
    fn delete_meeting(&mut self, meeting: u64) -> Result<()>;
    /// Removes what deleted meetings left in the file.
    fn compact(&mut self) -> Result<()>;
    /// The sealed record payloads of a meeting as stored (test hook).
    fn sealed_payloads(&mut self, meeting: u64) -> Result<Vec<Vec<u8>>>;
    /// Bytes of every file the backend keeps.
    fn disk_bytes(&self) -> Result<u64>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    A,
    B,
}

impl Backend {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "a" | "sqlcipher" => Ok(Backend::A),
            "b" | "container" => Ok(Backend::B),
            _ => Err(format!("unknown backend {s}").into()),
        }
    }
}

pub fn open(backend: Backend, dir: &Path, passphrase: &[u8], sync: Sync) -> Result<Box<dyn Vault>> {
    std::fs::create_dir_all(dir)?;
    Ok(match backend {
        Backend::A => Box::new(sqlc::SqlVault::open(dir, passphrase, sync)?),
        Backend::B => Box::new(container::FileVault::open(dir, passphrase, sync)?),
    })
}

pub fn dir_bytes(dir: &Path) -> Result<u64> {
    let mut total = 0;
    for entry in std::fs::read_dir(dir)? {
        let meta = entry?.metadata()?;
        if meta.is_file() {
            total += meta.len();
        }
    }
    Ok(total)
}
