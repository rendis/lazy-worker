//! The OpenSSH programs of the system.

use std::{ffi::OsString, path::Path};

/// Where a program is, a file that is always empty, and whether several calls can share one connection.
pub const CLIENT: &str = "/usr/bin/ssh";
pub const NO_FILE: &str = "/dev/null";
pub const SHARES_CONNECTIONS: bool = true;
/// The system answers for a `.local` name at once.
pub const NAMES_ARE_SLOW: bool = false;
/// The least that still says why a connection failed.
pub const LOG_LEVEL: &str = "ERROR";

pub fn client() -> &'static str {
    CLIENT
}

/// Whether the system has these programs. It always comes with them here.
pub fn installed() -> bool {
    true
}

/// Adds them to a system that can come without them.
pub fn install() -> Result<(), &'static str> {
    Ok(())
}

pub fn keygen() -> &'static str {
    "/usr/bin/ssh-keygen"
}

/// The whole environment of these programs.
pub fn environment() -> Vec<(&'static str, OsString)> {
    let mut list = vec![("PATH", OsString::from("/usr/bin:/bin:/usr/sbin:/sbin"))];
    list.extend(std::env::var_os("HOME").map(|home| ("HOME", home)));
    list
}

/// A path as a config file of ssh and its prompts write it.
pub fn path_text(path: &Path) -> Option<String> {
    path.to_str().map(str::to_owned)
}
