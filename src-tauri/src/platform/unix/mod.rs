//! POSIX code that every Unix adapter shares.

pub mod console;
pub mod echo;
pub mod face_gate;
pub mod files;
pub mod handwriting;
mod helper_link;
pub mod interfaces;
pub mod jobs;
pub mod language_model;
pub mod mirror_process;
pub mod model_servers;
pub mod local;
pub mod open_files;
pub mod process;
pub mod pty;
pub mod scripts;
pub mod stream;
pub mod secure;
pub mod signals;
pub mod speakers;
pub mod ssh_tools;
pub mod sshd;
pub mod transcriber;
pub mod user_session;

#[cfg(test)]
pub use std::os::unix::fs::symlink;
