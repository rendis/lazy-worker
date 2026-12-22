//! Transparently encrypted local storage for Boards / Pizarras.

pub mod crypto;
pub mod library;
pub mod protocol;

#[cfg(test)]
mod tests;

pub use crypto::is_valid_opaque_id;
pub use library::{BoardStore, StorageError};
