//! POSIX code that every Unix adapter shares.

pub mod duplex;
pub mod local;
pub mod secure;
pub mod signals;
#[cfg(test)]
pub mod process;
