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

/// Whether an address is in the part of a loaded program or library that never changes: a segment without `PF_W`.
pub fn is_fixed(address: usize) -> bool {
    /// Leaves the address at 0 when a segment that nothing writes holds it, and stops there.
    unsafe extern "C" fn look(info: *mut libc::dl_phdr_info, _: libc::size_t, data: *mut libc::c_void) -> libc::c_int {
        // SAFETY: the loader gives a valid `info` for this call, with `dlpi_phnum` headers, and `data` is the address below.
        let (info, address) = unsafe { (&*info, &mut *data.cast::<usize>()) };
        if info.dlpi_phdr.is_null() {
            return 0;
        }
        // SAFETY: as above.
        let segments = unsafe { std::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum.into()) };
        let holds = segments.iter().any(|segment| {
            let start = (info.dlpi_addr as usize).wrapping_add(segment.p_vaddr as usize);
            segment.p_type == libc::PT_LOAD && segment.p_flags & libc::PF_W == 0 && address.checked_sub(start).is_some_and(|from| from < segment.p_memsz as usize)
        });
        if holds {
            *address = 0;
        }
        holds.into()
    }
    let mut left = address;
    // SAFETY: `look` keeps nothing after the call, and `left` lives through it.
    unsafe { libc::dl_iterate_phdr(Some(look), (&raw mut left).cast()) };
    address != 0 && left == 0
}
