//! Files and folders that only this user reads, and memory that stays out of the page file.
//!
//! Windows has no permission bits. A private file has a protected access list (it inherits nothing) with full access
//! for this user, for the system, and for the administrators, who can open any file anyway. That is also what
//! OpenSSH asks of a private key before it reads it.

use super::identity::{sid_text, this_user_sid, ADMINISTRATORS_SID, SYSTEM_SID};
use crate::platform::{private::Fault, Code, UNSUPPORTED};
use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::{ffi::OsStrExt, fs::{FileExt, OpenOptionsExt}, io::FromRawHandle},
    path::Path,
    ptr::null_mut,
    sync::Mutex,
};
use windows_sys::Win32::{
    Foundation::{LocalFree, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE},
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT},
        GetAce, SetFileSecurityW, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{CreateDirectoryW, CreateFileW, CREATE_NEW, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_ALWAYS, SYNCHRONIZE},
    System::{
        Memory::{VirtualLock, VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_IMAGE, PAGE_EXECUTE_READ, PAGE_READONLY},
        Threading::{GetCurrentProcess, GetProcessWorkingSetSize, SetProcessWorkingSetSize},
    },
};

/// The type of an entry that denies, from `winnt.h`. An entry that denies never opens a file to anyone.
const ACCESS_DENIED_ACE_TYPE: u8 = 1;
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
/// An entry that only the files inside a folder inherit. It says nothing about the folder itself.
const INHERIT_ONLY_ACE: u8 = 8;

pub(super) fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// A security descriptor that the system allocated.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the system allocated it with `LocalAlloc`, and nothing frees it twice.
        unsafe { LocalFree(self.0) };
    }
}

impl Descriptor {
    /// Owned by this user, closed to everyone but this user, the system, and the administrators. What a folder holds
    /// inherits the same.
    fn private() -> io::Result<Self> {
        let user = this_user_sid();
        let text: Vec<u16> = format!("O:{user}D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;{SYSTEM_SID})(A;OICI;FA;;;{ADMINISTRATORS_SID})").encode_utf16().chain([0]).collect();
        let mut descriptor = null_mut();
        // SAFETY: the text ends with zero and `descriptor` is a valid out pointer.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: self.0, bInheritHandle: 0 }
    }
}

/// Creates `path` (and missing parents) and restricts it to this user.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let descriptor = Descriptor::private()?;
    // SAFETY: the path ends with zero and the attributes point to a descriptor that lives through the call.
    if unsafe { CreateDirectoryW(wide(path).as_ptr(), &descriptor.attributes()) } == 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
        make_private(path)?;
    }
    Ok(())
}

/// Closes a file or folder of this user to everyone else.
pub fn make_private(path: &Path) -> io::Result<()> {
    let descriptor = Descriptor::private()?;
    // SAFETY: the path ends with zero and the descriptor lives through the call.
    if unsafe { SetFileSecurityW(wide(path).as_ptr(), DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, descriptor.0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Opens a file for reading and writing that only this user reads. `create_new` fails when it exists.
pub fn open_private(path: &Path, create_new: bool) -> io::Result<File> {
    open(path, GENERIC_READ | GENERIC_WRITE, if create_new { CREATE_NEW } else { OPEN_ALWAYS })
}

/// Opens a file that only this user reads, to write at its end. It is created when it is missing.
pub fn append_private(path: &Path) -> io::Result<File> {
    open(path, FILE_APPEND_DATA | SYNCHRONIZE, OPEN_ALWAYS)
}

fn open(path: &Path, access: u32, creation: u32) -> io::Result<File> {
    let descriptor = Descriptor::private()?;
    // SAFETY: the path ends with zero and the attributes point to a descriptor that lives through the call.
    let handle = unsafe {
        CreateFileW(
            wide(path).as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            &descriptor.attributes(),
            creation,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call above opened this handle, and only the file owns it.
    Ok(unsafe { File::from_raw_handle(handle) })
}

/// Whether the file or folder belongs to this user and is closed to every other one.
pub fn check_private(path: &Path) -> Result<(), Fault> {
    let mut owner = null_mut();
    let mut list: *mut ACL = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: the path ends with zero, and each out pointer is valid or null where the call allows it.
    let failed = unsafe {
        GetNamedSecurityInfoW(wide(path).as_ptr(), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, &mut owner, null_mut(), &mut list, null_mut(), &mut descriptor)
    };
    if failed != 0 {
        return Err(Fault::Io);
    }
    let _descriptor = Descriptor(descriptor);
    let trusted = |sid: &str| sid == this_user_sid() || sid == SYSTEM_SID || sid == ADMINISTRATORS_SID;
    // SAFETY: `owner` points into the descriptor, which lives until the end of this function.
    let owner = unsafe { sid_text(owner) }.map_err(|_| Fault::Io)?;
    // What an administrator makes may belong to the group, which is still this user.
    if owner != this_user_sid() && owner != ADMINISTRATORS_SID {
        return Err(Fault::Owner);
    }
    if list.is_null() {
        // No list at all means that everyone has full access.
        return Err(Fault::Open);
    }
    // SAFETY: `list` points into the descriptor.
    for index in 0..u32::from(unsafe { (*list).AceCount }) {
        let mut entry = null_mut();
        // SAFETY: the index is below the count of the list and `entry` is a valid out pointer.
        if unsafe { GetAce(list, index, &mut entry) } == 0 {
            return Err(Fault::Io);
        }
        // SAFETY: every entry starts with its header.
        let header = unsafe { &*entry.cast::<ACE_HEADER>() };
        if header.AceType == ACCESS_DENIED_ACE_TYPE || u32::from(header.AceFlags) & u32::from(INHERIT_ONLY_ACE) != 0 {
            continue;
        }
        if header.AceType != ACCESS_ALLOWED_ACE_TYPE {
            return Err(Fault::Open);
        }
        // SAFETY: an entry of this type is an `ACCESS_ALLOWED_ACE`, whose identifier starts at `SidStart`.
        let sid = unsafe { sid_text((&raw mut (*entry.cast::<ACCESS_ALLOWED_ACE>()).SidStart).cast()) }.map_err(|_| Fault::Io)?;
        if !trusted(&sid) {
            return Err(Fault::Open);
        }
    }
    Ok(())
}

/// What the permission bits would be, for the tests that check `0600` and `0700` on every system.
#[cfg(test)]
pub fn mode(path: &Path) -> io::Result<u32> {
    let folder = std::fs::metadata(path)?.is_dir();
    Ok(match (check_private(path).is_ok(), folder) {
        (true, true) => 0o700,
        (true, false) => 0o600,
        (false, true) => 0o755,
        (false, false) => 0o644,
    })
}

/// Opens a file or folder to every user, for the tests of the checks.
#[cfg(test)]
pub fn open_to_everyone(path: &Path) -> io::Result<()> {
    let text: Vec<u16> = "D:P(A;OICI;FA;;;WD)\0".encode_utf16().collect();
    let mut descriptor = null_mut();
    // SAFETY: the text ends with zero and `descriptor` is a valid out pointer.
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let descriptor = Descriptor(descriptor);
    // SAFETY: the path ends with zero and the descriptor lives through the call.
    if unsafe { SetFileSecurityW(wide(path).as_ptr(), DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, descriptor.0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn read_at(file: &File, mut buffer: &mut [u8], mut offset: u64) -> io::Result<()> {
    while !buffer.is_empty() {
        let count = file.seek_read(buffer, offset)?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buffer = &mut buffer[count..];
        offset += count as u64;
    }
    Ok(())
}

pub fn write_at(file: &File, mut buffer: &[u8], mut offset: u64) -> io::Result<()> {
    while !buffer.is_empty() {
        let count = file.seek_write(buffer, offset)?;
        if count == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        buffer = &buffer[count..];
        offset += count as u64;
    }
    Ok(())
}

/// Flushes the file. Windows has one flush, which asks the drive too, so `durable` changes nothing.
pub fn sync(file: &File, _durable: bool) -> io::Result<()> {
    file.sync_all()
}

/// Flushes what changed in a folder: a new file, or a rename. Windows opens a folder only for a backup, and flushes it
/// only through a handle that may write.
pub fn sync_dir(dir: &Path, _durable: bool) -> io::Result<()> {
    OpenOptions::new().read(true).write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir)?.sync_all()
}

/// How much more memory the process may lock each time it reaches its limit.
const LOCK_STEP: usize = 1024 * 1024;

/// Keeps `length` bytes at `pointer` out of the page file. Returns whether the system did it.
///
/// A process can lock about as many pages as its minimum working set has, which is 50 at the start. When the system
/// refuses a lock, the working set grows first, as the page of `VirtualLock` says to, and the lock is asked for again.
pub fn lock_memory(pointer: *const u8, length: usize) -> bool {
    static GROWING: Mutex<()> = Mutex::new(());
    // SAFETY: the caller passes a region that it owns and that does not move while it is locked.
    let lock = || unsafe { VirtualLock(pointer.cast(), length) != 0 };
    if lock() {
        return true;
    }
    let _one = GROWING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // Another thread may have made room while this one waited.
    lock() || (allow_more_locks(length) && lock())
}

/// Raises both limits of the working set, so `length` more bytes and some to spare can be locked.
fn allow_more_locks(length: usize) -> bool {
    let (mut least, mut most) = (0, 0);
    // SAFETY: the handle of this process needs no closing, and both sizes outlive the call.
    unsafe {
        let process = GetCurrentProcess();
        GetProcessWorkingSetSize(process, &mut least, &mut most) != 0
            && SetProcessWorkingSetSize(process, least + length + LOCK_STEP, most + length + LOCK_STEP) != 0
    }
}

/// Windows writes no dump of a process unless the person set it up, and has no limit to lower.
pub fn disable_core_dumps() -> Result<(), Code> {
    Err(UNSUPPORTED)
}

#[cfg(test)]
pub fn core_dump_limit() -> (u64, u64) {
    (u64::MAX, u64::MAX)
}

/// Whether a text is part of a program or library that is loaded, in memory that nothing writes as it runs.
pub fn in_program(text: &str) -> bool {
    let mut found = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: the address is only looked up, never read, and the size is the one of `found`.
    let size = unsafe { VirtualQuery(text.as_ptr().cast(), &mut found, size_of::<MEMORY_BASIC_INFORMATION>()) };
    size != 0 && found.Type == MEM_IMAGE && matches!(found.Protect, PAGE_READONLY | PAGE_EXECUTE_READ)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// More pages than the working set of a new process allows, which is 50.
    #[test]
    fn locks_more_memory_than_a_new_process_may() {
        const PAGE: usize = 4096;
        let memory = vec![1u8; 600 * PAGE];
        let refused = memory.chunks(PAGE).filter(|page| !lock_memory(page.as_ptr(), page.len())).count();
        assert_eq!(refused, 0);
    }
}
