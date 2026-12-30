//! What macOS answers its own way among the calls that every Unix shares (`platform::unix`).

use std::{
    ffi::CStr,
    io,
    os::fd::RawFd,
    path::{Path, PathBuf},
};

/// The shell of a person whose own one cannot be used.
pub const FALLBACK_SHELL: &str = "/bin/zsh";
/// The variables of the session that a started program keeps here, beside the ones of every Unix.
pub const SESSION_VARIABLES: &[&str] = &[];
/// The group of the administrators. They can become root, so a directory of root that they can write, such as
/// `/Applications`, is as safe as one that root alone can write.
pub const ADMIN_GROUP: Option<u32> = Some(80);

/// The group that owns what root owns.
pub const ROOT_GROUP: &str = "wheel";

/// The folder that holds the settings folder of every app of this user.
pub fn config_root(home: &Path) -> PathBuf {
    home.join("Library/Application Support")
}

/// Renames, and fails when the new name exists.
pub fn rename_new(from: &CStr, to: &CStr) -> io::Result<()> {
    // SAFETY: both are valid paths that live for the call.
    let status = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    if status == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Asks the drive itself to flush, which `fsync` does not do here. It costs about 4 ms on a Mac.
pub fn flush_drive(descriptor: RawFd) -> bool {
    // SAFETY: the caller keeps the descriptor open for the whole call.
    unsafe { libc::fcntl(descriptor, libc::F_FULLFSYNC) == 0 }
}

extern "C" {
    /// `<mach-o/getsect.h>`. Where a segment of a loaded file is, and its size.
    fn getsegmentdata(header: *const libc::c_void, name: *const libc::c_char, size: *mut libc::c_ulong) -> *const u8;
}

/// Whether an address is in the part of a loaded program or library that never changes: its `__TEXT` segment.
pub fn is_fixed(address: usize) -> bool {
    let mut found = std::mem::MaybeUninit::<libc::Dl_info>::uninit();
    // SAFETY: the address is only looked up, never read, and `found` has room for the answer.
    if unsafe { libc::dladdr(address as *const libc::c_void, found.as_mut_ptr()) } == 0 {
        return false;
    }
    let mut size = 0;
    // SAFETY: `dladdr` filled `found`, and its base is the header of a file that stays loaded.
    let start = unsafe { getsegmentdata(found.assume_init().dli_fbase, c"__TEXT".as_ptr(), &mut size) } as usize;
    start != 0 && address.checked_sub(start).is_some_and(|from| from < size as usize)
}
