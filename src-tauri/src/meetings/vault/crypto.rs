//! The vault's own use of `sealed`: padding, associated data, and the key of the recovery phrase.
//!
//! Ported from the proof of concept `poc/meetings/p3-vault` (backend B). Argon2 is gone: the vault key is random and
//! lives in the Keychain, and the recovery phrase carries 256 bits of its own, so HKDF is enough.

#[cfg(test)]
pub use crate::sealed::lock_counts;
pub use crate::sealed::{open, random, seal, SecretKey, KEY_LEN, SEAL_OVERHEAD};
use sha2::Sha256;
use zeroize::Zeroizing;

pub const SALT_LEN: usize = 16;
/// Records are padded so that their stored size is a multiple of this.
pub const PAD_TO: usize = 4096;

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
    fn padding_fills_whole_blocks_and_round_trips() {
        for length in [0usize, 1, 100, 4000, 4092, 5000] {
            let content = vec![7u8; length];
            let padded = pad(&content, 100);
            assert_eq!((padded.len() + 100) % PAD_TO, 0);
            assert_eq!(unpad(&padded), Some(&content[..]));
        }
    }
}
