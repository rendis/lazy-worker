//! The library's own use of `sealed`: opaque names for its files. Boards never reads, derives from, or shares keys with
//! Meetings.

pub use crate::sealed::{open, seal, SecretKey, SEAL_OVERHEAD};

pub fn random_opaque_id() -> String {
    crate::sealed::random_hex(16)
}

pub fn is_valid_opaque_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
