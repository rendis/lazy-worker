//! Keys in memory, XChaCha20-Poly1305 sealing, padding, and the key of the recovery phrase.
//!
//! Ported from the proof of concept `poc/meetings/p3-vault` (backend B). Argon2 is gone: the vault key is random and
//! lives in the Keychain, and the recovery phrase carries 256 bits of its own, so HKDF is enough.

use crate::platform;
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use rand_core::{OsRng, RngCore};
use sha2::Sha256;
use std::sync::atomic::{AtomicUsize, Ordering};
use zeroize::{Zeroize, Zeroizing};

pub const KEY_LEN: usize = 32;
pub const NONCE_LEN: usize = 24;
pub const TAG_LEN: usize = 16;
pub const SEAL_OVERHEAD: usize = NONCE_LEN + TAG_LEN;
pub const SALT_LEN: usize = 16;
/// Records are padded so that their stored size is a multiple of this.
pub const PAD_TO: usize = 4096;

static LOCKED: AtomicUsize = AtomicUsize::new(0);
static LOCK_FAILED: AtomicUsize = AtomicUsize::new(0);

/// How many keys the system locked in memory, and how many it refused.
#[cfg(test)]
pub fn lock_counts() -> (usize, usize) {
    (LOCKED.load(Ordering::Relaxed), LOCK_FAILED.load(Ordering::Relaxed))
}

/// A 32-byte key on the heap, kept out of swap, wiped and unlocked when dropped. It never prints and is never cloned
/// by accident: `copy` says so.
pub struct SecretKey(Box<[u8; KEY_LEN]>);

impl SecretKey {
    fn zeroed() -> Self {
        let key = Box::new([0u8; KEY_LEN]);
        if platform::lock_memory(key.as_ptr(), KEY_LEN) {
            LOCKED.fetch_add(1, Ordering::Relaxed);
        } else {
            LOCK_FAILED.fetch_add(1, Ordering::Relaxed);
        }
        Self(key)
    }

    pub fn random() -> Self {
        let mut key = Self::zeroed();
        random(key.0.as_mut_slice());
        key
    }

    /// The key from exactly 32 bytes.
    pub fn from_slice(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != KEY_LEN {
            return None;
        }
        let mut key = Self::zeroed();
        key.0.copy_from_slice(bytes);
        Some(key)
    }

    pub fn bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    pub fn copy(&self) -> Self {
        let mut key = Self::zeroed();
        key.0.copy_from_slice(&*self.0);
        key
    }
}

impl Drop for SecretKey {
    fn drop(&mut self) {
        self.0.zeroize();
        platform::unlock_memory(self.0.as_ptr(), KEY_LEN);
    }
}

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SecretKey(..)")
    }
}

pub fn random(buffer: &mut [u8]) {
    OsRng.fill_bytes(buffer);
}

/// Encrypts `plain` with a fresh random nonce. Returns nonce, ciphertext and tag.
pub fn seal(key: &SecretKey, aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let cipher = XChaCha20Poly1305::new_from_slice(key.bytes()).expect("32-byte key");
    let mut nonce = [0u8; NONCE_LEN];
    random(&mut nonce);
    let nonce = XNonce::from(nonce);
    let sealed = cipher.encrypt(&nonce, Payload { msg: plain, aad }).expect("plaintext within AEAD limits");
    let mut out = Vec::with_capacity(NONCE_LEN + sealed.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    out
}

/// Opens what `seal` made. A wrong key, a wrong `aad`, or a changed byte all fail the same way.
pub fn open(key: &SecretKey, aad: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, ()> {
    if sealed.len() < SEAL_OVERHEAD {
        return Err(());
    }
    let cipher = XChaCha20Poly1305::new_from_slice(key.bytes()).expect("32-byte key");
    let nonce = XNonce::try_from(&sealed[..NONCE_LEN]).map_err(|_| ())?;
    cipher.decrypt(&nonce, Payload { msg: &sealed[NONCE_LEN..], aad }).map(Zeroizing::new).map_err(|_| ())
}

/// The key that wraps the vault key for the recovery phrase: HKDF-SHA256 of the phrase's entropy.
pub fn recovery_key(entropy: &[u8], salt: &[u8; SALT_LEN]) -> SecretKey {
    let mut out = Zeroizing::new([0u8; KEY_LEN]);
    hkdf::Hkdf::<Sha256>::new(Some(salt), entropy).expand(b"lazy-worker-vault-recovery", out.as_mut_slice()).expect("32 bytes is a valid length");
    SecretKey::from_slice(out.as_slice()).expect("32 bytes")
}

/// `[content length u32][content][zero padding]`, padded so that its length plus `extra` is a multiple of `PAD_TO`,
/// where `extra` is the fixed overhead the caller adds around it on disk.
pub fn pad(content: &[u8], extra: usize) -> Zeroizing<Vec<u8>> {
    let minimum = 4 + content.len() + extra;
    let total = minimum.div_ceil(PAD_TO) * PAD_TO;
    let mut buffer = Zeroizing::new(vec![0u8; total - extra]);
    buffer[..4].copy_from_slice(&(content.len() as u32).to_le_bytes());
    buffer[4..4 + content.len()].copy_from_slice(content);
    buffer
}

pub fn unpad(plain: &[u8]) -> Option<&[u8]> {
    let length = u32::from_le_bytes(plain.get(..4)?.try_into().ok()?) as usize;
    plain.get(4..4 + length)
}

pub fn record_aad(meeting: u64, seq: u64) -> [u8; 20] {
    let mut aad = [0u8; 20];
    aad[..4].copy_from_slice(b"lw-r");
    aad[4..12].copy_from_slice(&meeting.to_le_bytes());
    aad[12..].copy_from_slice(&seq.to_le_bytes());
    aad
}

pub fn key_aad(meeting: u64) -> [u8; 12] {
    let mut aad = [0u8; 12];
    aad[..4].copy_from_slice(b"lw-k");
    aad[4..].copy_from_slice(&meeting.to_le_bytes());
    aad
}

pub fn header_aad(offset: u64) -> [u8; 12] {
    let mut aad = [0u8; 12];
    aad[..4].copy_from_slice(b"lw-h");
    aad[4..].copy_from_slice(&offset.to_le_bytes());
    aad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_value_opens_only_with_its_key_and_its_context() {
        let key = SecretKey::random();
        let sealed = seal(&key, b"one", b"text");
        assert_eq!(open(&key, b"one", &sealed).unwrap().as_slice(), b"text");
        assert!(open(&key, b"two", &sealed).is_err());
        assert!(open(&SecretKey::random(), b"one", &sealed).is_err());
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(open(&key, b"one", &changed).is_err());
        assert_ne!(seal(&key, b"one", b"text"), sealed, "each seal has its own nonce");
    }

    #[test]
    fn padding_fills_whole_blocks_and_round_trips() {
        for length in [0usize, 1, 100, 4000, 4092, 5000] {
            let content = vec![7u8; length];
            let padded = pad(&content, 100);
            assert_eq!((padded.len() + 100) % PAD_TO, 0);
            assert_eq!(unpad(&padded), Some(&content[..]));
        }
    }

    #[test]
    fn a_key_never_prints() {
        assert_eq!(format!("{:?}", SecretKey::random()), "SecretKey(..)");
    }
}
