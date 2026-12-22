//! Files and folders that only this user reads, and memory that stays off the disk, with POSIX calls.

use crate::platform::{private::Fault, Code, UNSUPPORTED};
use std::{
    fs::{File, OpenOptions},
    io,
    os::unix::{
        fs::{DirBuilderExt, FileExt, OpenOptionsExt},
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

/// Opens a file or folder to every user, for the tests of the checks.
#[cfg(test)]
pub fn open_to_everyone(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let bits = if std::fs::metadata(path)?.is_dir() { 0o755 } else { 0o644 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits))
}

/// Closes a file (`0600`) or folder (`0700`) of this user to everyone else.
pub fn make_private(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let bits = if std::fs::metadata(path)?.is_dir() { 0o700 } else { 0o600 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits))
}

/// Whether the file or folder belongs to this user and is closed to every other one.
pub fn check_private(path: &Path) -> Result<(), Fault> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).map_err(|_| Fault::Io)?;
    // SAFETY: `geteuid` takes no arguments, cannot fail, and touches no memory.
    if meta.uid() != unsafe { libc::geteuid() } {
        return Err(Fault::Owner);
    }
    if meta.mode() & 0o077 != 0 {
        return Err(Fault::Open);
    }
    Ok(())
}

/// Creates `path` (and missing parents) and restricts it to this user (`0700`).
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // A new folder is closed from its first moment, not after a second call.
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

/// Opens a file that only this user reads, to write at its end. It is created when it is missing.
pub fn append_private(path: &Path) -> io::Result<File> {
    OpenOptions::new().append(true).create(true).mode(0o600).open(path)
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

/// Flushes what changed in a folder: a new file, or a rename.
pub fn sync_dir(dir: &Path, durable: bool) -> io::Result<()> {
    sync(&File::open(dir)?, durable)
}

/// Keeps `length` bytes at `pointer` out of swap. Returns whether the system did it.
pub fn lock_memory(pointer: *const u8, length: usize) -> bool {
    // SAFETY: the caller passes a region that it owns and that does not move while it is locked.
    unsafe { libc::mlock(pointer.cast(), length) == 0 }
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
