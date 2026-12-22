//! Self-contained XChaCha20-Poly1305 authenticated encryption for Boards storage.
//!
//! Independent of the Meetings vault: Boards never reads, derives from, or shares
//! keys with Meetings. Keys are locked in memory (`mlock`) and zeroized on drop.

use crate::platform;
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use rand_core::{OsRng, RngCore};
use zeroize::{Zeroize, Zeroizing};

pub const KEY_LEN: usize = 32;
pub const NONCE_LEN: usize = 24;
pub const TAG_LEN: usize = 16;
pub const SEAL_OVERHEAD: usize = NONCE_LEN + TAG_LEN;

/// A 32-byte key on the heap, locked out of swap, wiped on drop, never printed.
pub struct SecretKey(Box<[u8; KEY_LEN]>);

impl SecretKey {
    fn zeroed() -> Self {
        let key = Box::new([0u8; KEY_LEN]);
        let _ = platform::lock_memory(key.as_ptr(), KEY_LEN);
        Self(key)
    }

    pub fn random() -> Self {
        let mut key = Self::zeroed();
        fill_random(key.0.as_mut_slice());
        key
    }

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
}

impl Drop for SecretKey {
    fn drop(&mut self) {
        self.0.zeroize();
        // Do not call `munlock` on a 32-byte heap allocation: POSIX `munlock` operates at
        // page granularity (16 KB on Apple Silicon) without reference counting and could
        // inadvertently unlock another live key (e.g. Meetings vault) sharing the same slab page.
    }
}

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WhiteboardSecretKey(..)")
    }
}

pub fn fill_random(buffer: &mut [u8]) {
    OsRng.fill_bytes(buffer);
}

pub fn random_opaque_id() -> String {
    let mut raw = [0u8; 16];
    fill_random(&mut raw);
    let mut out = String::with_capacity(32);
    for byte in raw {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

pub fn is_valid_opaque_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Seals `plain` with a fresh 24-byte random nonce and associated data `aad`.
pub fn seal(key: &SecretKey, aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let cipher = XChaCha20Poly1305::new_from_slice(key.bytes()).expect("32-byte key");
    let mut nonce = [0u8; NONCE_LEN];
    fill_random(&mut nonce);
    let xnonce = XNonce::from(nonce);
    let ciphertext = cipher
        .encrypt(&xnonce, Payload { msg: plain, aad })
        .expect("plaintext within AEAD limits");
    let mut out = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    out
}

/// Opens a blob sealed by `seal`. Any key mismatch, AAD mismatch, or tampered byte fails.
pub fn open(key: &SecretKey, aad: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, ()> {
    if sealed.len() < SEAL_OVERHEAD {
        return Err(());
    }
    let cipher = XChaCha20Poly1305::new_from_slice(key.bytes()).expect("32-byte key");
    let xnonce = XNonce::try_from(&sealed[..NONCE_LEN]).map_err(|_| ())?;
    cipher
        .decrypt(&xnonce, Payload { msg: &sealed[NONCE_LEN..], aad })
        .map(Zeroizing::new)
        .map_err(|_| ())
}
