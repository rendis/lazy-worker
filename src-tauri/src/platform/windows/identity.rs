//! Who this process runs as, and who the other users of the system are, as security identifiers.

use crate::platform::UserId;
use std::{ffi::c_void, io, ptr::null_mut, sync::OnceLock};
use windows_sys::Win32::{
    Foundation::{CloseHandle, LocalFree, HANDLE},
    Security::{
        Authorization::ConvertSidToStringSidW, GetTokenInformation, TokenUser, PSID, TOKEN_QUERY, TOKEN_USER,
    },
    System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
};

/// The account of the services of the system.
pub const SYSTEM_SID: &str = "S-1-5-18";
/// The group of the administrators, who can open any file anyway.
pub const ADMINISTRATORS_SID: &str = "S-1-5-32-544";

/// A handle that closes with its scope.
pub struct Handle(pub HANDLE);

// SAFETY: a kernel handle belongs to the process, not to a thread, so any thread may use and close it.
unsafe impl Send for Handle {}
// SAFETY: as above. A shared handle is only given to calls, and closed once, by its owner.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a call that opened it, and nothing closes it twice.
        unsafe { CloseHandle(self.0) };
    }
}

/// The text form of a security identifier.
///
/// # Safety
/// `sid` points to a valid security identifier.
pub unsafe fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = null_mut();
    if ConvertSidToStringSidW(sid, &mut text) == 0 {
        return Err(io::Error::last_os_error());
    }
    let length = (0..).take_while(|&at| *text.add(at) != 0).count();
    let copy = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
    LocalFree(text.cast());
    Ok(copy)
}

fn user_of(process: HANDLE) -> io::Result<String> {
    let mut token: HANDLE = null_mut();
    // SAFETY: `process` is open for the whole call and `token` is a valid out pointer.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = Handle(token);
    // `u64` keeps the buffer aligned for `TOKEN_USER`. A security identifier has 68 bytes at most.
    let mut buffer = [0u64; 32];
    let mut length = 0;
    // SAFETY: the buffer is valid for the size that the call is told.
    if unsafe { GetTokenInformation(token.0, TokenUser, buffer.as_mut_ptr().cast::<c_void>(), size_of_val(&buffer) as u32, &mut length) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call filled the buffer with a `TOKEN_USER` whose identifier points into the same buffer.
    unsafe { sid_text((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid) }
}

/// The security identifier of the user of this process. It cannot change while the process runs.
pub fn this_user_sid() -> &'static str {
    static SID: OnceLock<String> = OnceLock::new();
    // SAFETY: the pseudo handle of this process is always valid and needs no close.
    SID.get_or_init(|| user_of(unsafe { GetCurrentProcess() }).unwrap_or_default())
}

/// The user of another process, when this one may ask.
pub fn user_of_process(pid: u32) -> Option<UserId> {
    // SAFETY: the call takes plain values and answers a handle or null.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let process = Handle(process);
    user_of(process.0).ok().map(UserId::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_user_has_an_identifier_and_owns_this_process() {
        assert!(this_user_sid().starts_with("S-1-5-"), "{}", this_user_sid());
        assert_eq!(user_of_process(std::process::id()), Some(UserId::new(this_user_sid())));
        assert_eq!(user_of_process(0), None, "the idle process answers to no one");
    }
}
