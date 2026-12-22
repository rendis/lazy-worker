//! POSIX code that every Unix adapter shares.

pub mod console;
pub mod files;
pub mod interfaces;
pub mod jobs;
pub mod local;
pub mod open_files;
pub mod stream;
pub mod secure;
pub mod signals;
pub mod ssh_tools;
pub mod user_session;

#[cfg(test)]
pub use std::os::unix::fs::symlink;
#[cfg(test)]
pub mod process;
