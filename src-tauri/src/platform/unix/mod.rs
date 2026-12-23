//! POSIX code that every Unix adapter shares.

pub mod console;
pub mod echo;
pub mod files;
pub mod interfaces;
pub mod jobs;
pub mod local;
pub mod open_files;
pub mod process;
pub mod pty;
pub mod scripts;
pub mod stream;
pub mod secure;
pub mod signals;
pub mod ssh_tools;
pub mod sshd;
pub mod user_session;

#[cfg(test)]
pub use std::os::unix::fs::symlink;
