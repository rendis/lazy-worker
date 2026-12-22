//! Keys in memory and XChaCha20-Poly1305 sealing, shared by the vault of Meetings and the library of Boards.
//!
//! Neutral on purpose: each feature keeps its own key, its own Keychain item and its own associated data, and neither
//! reads the other's. The layout on disk is `nonce (24) || ciphertext || tag (16)`; the test below holds files that
//! earlier builds of both features sealed.

use crate::platform;
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use rand_core::{OsRng, RngCore};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use zeroize::{Zeroize, Zeroizing};

pub const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
pub const SEAL_OVERHEAD: usize = NONCE_LEN + TAG_LEN;

#[cfg(test)]
static LOCKED: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
static LOCK_FAILED: AtomicUsize = AtomicUsize::new(0);

/// How many keys the system locked in memory, and how many it refused.
#[cfg(test)]
pub fn lock_counts() -> (usize, usize) {
    (LOCKED.load(Ordering::Relaxed), LOCK_FAILED.load(Ordering::Relaxed))
}

/// A 32-byte key on the heap, kept out of swap and wiped when dropped. It never prints and is never cloned by accident:
/// `copy` says so. Its page stays locked after the drop: `munlock` works on whole pages without counting, so it would
/// unlock another live key that shares the page.
pub struct SecretKey(Box<[u8; KEY_LEN]>);

impl SecretKey {
    fn zeroed() -> Self {
        let key = Box::new([0u8; KEY_LEN]);
        let _locked = platform::lock_memory(key.as_ptr(), KEY_LEN);
        #[cfg(test)]
        if _locked { &LOCKED } else { &LOCK_FAILED }.fetch_add(1, Ordering::Relaxed);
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

/// `bytes` random bytes as hexadecimal.
pub fn random_hex(bytes: usize) -> String {
    let mut data = vec![0u8; bytes];
    random(&mut data);
    data.iter().map(|byte| format!("{byte:02x}")).collect()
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
        assert_eq!(sealed.len(), b"text".len() + SEAL_OVERHEAD);
    }

    #[test]
    fn files_sealed_before_the_two_features_shared_this_code_still_open() {
        let bytes = |hex: &str| -> Vec<u8> {
            (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect()
        };
        let key = SecretKey::from_slice(&(0..32).collect::<Vec<u8>>()).unwrap();
        let boards = bytes("4fed5cbde0937b8d5a62a40ab8399e5e3f7d5e6461a41b329ab99e9203ecf2ec37c7c9fba8a3a4f932a90c2d382f6aa9952193");
        assert_eq!(open(&key, b"lw-wb-index:v1", &boards).unwrap().as_slice(), b"boards text");
        let meetings = bytes("9d4bd3568f6d295d3226b63241d5ab870b52d84e04facab72f280ac74312f5f4c92c8e524856ecc59d7691ede8f7e663d57cecf798");
        let mut record = *b"lw-r\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
        (record[4], record[12]) = (7, 9);
        assert_eq!(open(&key, &record, &meetings).unwrap().as_slice(), b"meetings text");
    }

    #[test]
    fn a_key_never_prints() {
        assert_eq!(format!("{:?}", SecretKey::random()), "SecretKey(..)");
    }
}
