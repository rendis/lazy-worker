//! What Linux answers its own way among the calls that every Unix shares (`platform::unix`).

use std::{
    ffi::CStr,
    io,
    os::fd::RawFd,
    path::{Path, PathBuf},
};

/// The shell of a person whose own one cannot be used.
pub const FALLBACK_SHELL: &str = "/bin/bash";
/// The variables of the session that a started program keeps here, beside the ones of every Unix: where the desktop, its
/// message bus and its applications are. Without them no program can open a window or talk to the desktop.
pub const SESSION_VARIABLES: &[&str] = &[
    "DBUS_SESSION_BUS_ADDRESS",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_CONFIG_DIRS",
    "XDG_CONFIG_HOME",
    "XDG_CURRENT_DESKTOP",
    "XDG_DATA_DIRS",
    "XDG_DATA_HOME",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
];
/// No group stands beside root for the folders of the system.
pub const ADMIN_GROUP: Option<u32> = None;

/// The group that owns what root owns.
pub const ROOT_GROUP: &str = "root";

/// The folder that holds the settings folder of every app of this user (XDG Base Directory).
pub fn config_root(home: &Path) -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute()).unwrap_or_else(|| home.join(".config"))
}

/// Renames, and fails when the new name exists.
pub fn rename_new(from: &CStr, to: &CStr) -> io::Result<()> {
    // SAFETY: both are valid paths that live for the call.
    let status = unsafe { libc::renameat2(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_NOREPLACE) };
    if status == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// `fsync` asks the drive to flush too, so there is nothing more to ask.
pub fn flush_drive(_: RawFd) -> bool {
    false
}
