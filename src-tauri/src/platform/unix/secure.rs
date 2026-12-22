//! POSIX file and memory calls for the vault of Meetings.

use super::super::{Code, UNSUPPORTED};
use std::{
    fs::{File, OpenOptions},
    io,
    os::unix::{
        fs::{FileExt, OpenOptionsExt},
        io::AsRawFd,
    },
    path::Path,
};

/// The permission bits of a file or folder, for the tests that check `0600` and `0700`.
#[cfg(test)]
pub fn mode(path: &Path) -> io::Result<u32> {
    use std::os::unix::fs::PermissionsExt;
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
}

/// Creates `path` (and missing parents) and restricts it to this user (`0700`).
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

/// Opens a file for reading and writing that only this user reads. `create_new` fails when it exists.
pub fn open_private(path: &Path, create_new: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).mode(0o600);
    if create_new {
        options.create_new(true);
    } else {
        options.create(true);
    }
    options.open(path)
}

pub fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<()> {
    file.read_exact_at(buffer, offset)
}

pub fn write_at(file: &File, buffer: &[u8], offset: u64) -> io::Result<()> {
    file.write_all_at(buffer, offset)
}

/// Flushes the file. With `durable` the drive is asked to flush too where the system can, which survives a power
/// loss and costs about 4 ms on a Mac. Without it, the data survives a process that is killed.
pub fn sync(file: &File, durable: bool) -> io::Result<()> {
    let descriptor = file.as_raw_fd();
    #[cfg(target_os = "macos")]
    if durable {
        // SAFETY: the descriptor belongs to `file`, which is open for the whole call.
        if unsafe { libc::fcntl(descriptor, libc::F_FULLFSYNC) } == 0 {
            return Ok(());
        }
    }
    let _ = durable;
    // SAFETY: the descriptor belongs to `file`, which is open for the whole call.
    if unsafe { libc::fsync(descriptor) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Keeps `length` bytes at `pointer` out of swap. Returns whether the system did it.
pub fn lock_memory(pointer: *const u8, length: usize) -> bool {
    // SAFETY: the caller passes a region that it owns and that does not move while it is locked.
    unsafe { libc::mlock(pointer.cast(), length) == 0 }
}

pub fn unlock_memory(pointer: *const u8, length: usize) {
    // SAFETY: the same region that `lock_memory` locked.
    unsafe { libc::munlock(pointer.cast(), length) };
}

/// Sets the core dump limit of this process to zero.
pub fn disable_core_dumps() -> Result<(), Code> {
    let zero = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `zero` is a valid limit.
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &zero) } == 0 {
        Ok(())
    } else {
        Err(UNSUPPORTED)
    }
}

/// The soft and the hard core dump limit of this process.
pub fn core_dump_limit() -> (u64, u64) {
    let mut limit = libc::rlimit { rlim_cur: u64::MAX, rlim_max: u64::MAX };
    // SAFETY: `limit` is a valid out pointer.
    unsafe { libc::getrlimit(libc::RLIMIT_CORE, &mut limit) };
    (limit.rlim_cur, limit.rlim_max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_private_file_is_made_for_this_user_only_and_a_second_new_one_fails() {
        let path = crate::test_support::temp_root().join(format!("lw-private-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let file = open_private(&path, true).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(open_private(&path, true).is_err());
        write_at(&file, b"abc", 4).unwrap();
        let mut buffer = [0u8; 3];
        read_at(&file, &mut buffer, 4).unwrap();
        assert_eq!(&buffer, b"abc");
        sync(&file, true).unwrap();
        std::fs::remove_file(&path).unwrap();
    }
}
