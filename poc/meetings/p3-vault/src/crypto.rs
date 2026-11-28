//! XChaCha20-Poly1305 sealing, Argon2id key derivation and the record
//! plaintext layout shared by both backends.

use crate::secure::{SecretKey, KEY_LEN};
use crate::Result;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

pub const NONCE_LEN: usize = 24;
pub const TAG_LEN: usize = 16;
pub const SEAL_OVERHEAD: usize = NONCE_LEN + TAG_LEN;
pub const SALT_LEN: usize = 16;
/// Records are padded so that their stored size is a multiple of this.
pub const PAD_TO: usize = 4096;

pub fn random(buf: &mut [u8]) {
    getrandom::fill(buf).expect("system random source");
}

/// Encrypt `plain` with a fresh random nonce. Returns nonce || ciphertext || tag.
pub fn seal(key: &SecretKey, aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let cipher = XChaCha20Poly1305::new_from_slice(key.bytes()).expect("32-byte key");
    let mut nonce = [0u8; NONCE_LEN];
    random(&mut nonce);
    let nonce = XNonce::from(nonce);
    let ct = cipher
        .encrypt(&nonce, Payload { msg: plain, aad })
        .expect("plaintext within AEAD limits");
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

pub fn open(key: &SecretKey, aad: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if sealed.len() < SEAL_OVERHEAD {
        return Err("sealed value too short".into());
    }
    let cipher = XChaCha20Poly1305::new_from_slice(key.bytes()).expect("32-byte key");
    let nonce = XNonce::try_from(&sealed[..NONCE_LEN]).expect("nonce length");
    cipher
        .decrypt(&nonce, Payload { msg: &sealed[NONCE_LEN..], aad })
        .map(Zeroizing::new)
        .map_err(|_| "authentication failed".into())
}

/// Argon2id with the crate's default (recommended) parameters:
/// m = 19 MiB, t = 2, p = 1. Returns two independent 32-byte keys.
pub fn derive(passphrase: &[u8], salt: &[u8; SALT_LEN]) -> Result<(SecretKey, SecretKey)> {
    let mut out = Zeroizing::new([0u8; 2 * KEY_LEN]);
    argon2::Argon2::default()
        .hash_password_into(passphrase, salt, out.as_mut_slice())
        .map_err(|e| format!("argon2: {e}"))?;
    Ok((SecretKey::from_slice(&out[..KEY_LEN]), SecretKey::from_slice(&out[KEY_LEN..])))
}

pub fn argon2_params() -> (u32, u32, u32) {
    let p = argon2::Params::default();
    (p.m_cost(), p.t_cost(), p.p_cost())
}

/// Plaintext of a sealed piece: [content len u32][content][zero padding],
/// padded so that `len + extra` is a multiple of PAD_TO, where `extra` is the
/// fixed overhead the caller adds around it on disk.
pub fn pad(content: &[u8], extra: usize) -> Zeroizing<Vec<u8>> {
    let min = 4 + content.len() + extra;
    let total = min.div_ceil(PAD_TO) * PAD_TO;
    let mut buf = Zeroizing::new(vec![0u8; total - extra]);
    buf[..4].copy_from_slice(&(content.len() as u32).to_le_bytes());
    buf[4..4 + content.len()].copy_from_slice(content);
    buf
}

pub fn unpad(plain: &[u8]) -> Result<&[u8]> {
    let len = u32::from_le_bytes(plain.get(..4).ok_or("short")?.try_into()?) as usize;
    plain.get(4..4 + len).ok_or_else(|| "bad padding".into())
}

/// Content of a meeting record: kind, time and data.
pub fn encode_record(kind: u8, t_ms: u64, data: &[u8]) -> Zeroizing<Vec<u8>> {
    let mut buf = Zeroizing::new(Vec::with_capacity(9 + data.len()));
    buf.push(kind);
    buf.extend_from_slice(&t_ms.to_le_bytes());
    buf.extend_from_slice(data);
    buf
}

pub fn decode_record(content: &[u8]) -> Result<crate::Record> {
    if content.len() < 9 {
        return Err("short record".into());
    }
    Ok(crate::Record {
        kind: content[0],
        t_ms: u64::from_le_bytes(content[1..9].try_into()?),
        data: Zeroizing::new(content[9..].to_vec()),
    })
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
