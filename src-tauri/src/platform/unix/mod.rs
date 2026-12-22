//! POSIX code that every Unix adapter shares.

pub mod files;
pub mod local;
pub mod stream;
pub mod secure;
pub mod signals;
#[cfg(test)]
pub mod process;
