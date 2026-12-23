//! What the domain asks about files and folders, with POSIX calls.

use crate::platform::private::Fault;
use std::{
    ffi::CString,
    fs::{File, Metadata, OpenOptions},
    io,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

/// The group of the administrators on macOS. They can become root, so a directory of root that
/// they can write is as safe as one that root alone can write.
const ADMIN_GID: u32 = 80;

fn text(path: &Path) -> io::Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}

fn our_uid() -> u32 {
    // SAFETY: `geteuid` takes no arguments, cannot fail, and touches no memory.
    unsafe { libc::geteuid() }
}

/// Opens a file to read it. A link in its place is refused, not followed.
pub fn open_no_follow(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)
}

/// Opens a regular file of this user that no one else reads and that has one name. A link in its place is refused, and
/// a pipe there never blocks.
pub fn open_sole_private(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    let meta = file.metadata()?;
    let sole = meta.is_file() && is_ours(&meta) && meta.mode() & 0o077 == 0 && meta.nlink() == 1;
    if sole { Ok(file) } else { Err(io::ErrorKind::PermissionDenied.into()) }
}

/// Whether an error says that a link stood where a file was wanted.
pub fn is_link_refusal(error: &io::Error) -> bool {
    error.raw_os_error() == Some(libc::ELOOP)
}

/// Whether an error is the answer of the privacy rules of the system, not an ordinary permission: macOS says `EPERM`.
pub fn is_privacy_denial(error: &io::Error) -> bool {
    error.raw_os_error() == Some(libc::EPERM)
}

/// Whether two paths name one entry of the disk, such as two spellings of a name on a disk that ignores case.
pub fn same_entry(one: &Path, other: &Path) -> io::Result<bool> {
    let id = |path: &Path| std::fs::symlink_metadata(path).map(|meta| (meta.dev(), meta.ino()));
    Ok(id(one)? == id(other)?)
}

/// Renames, and fails when the new name exists.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let (from, to) = (text(from)?, text(to)?);
        // SAFETY: both are valid NUL-terminated paths that live for the call.
        let status = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
        if status == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        if std::fs::symlink_metadata(to).is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        std::fs::rename(from, to)
    }
}

/// The bytes that this user may still write on the disk of a folder.
pub fn free_space(folder: &Path) -> Option<u64> {
    let path = text(folder).ok()?;
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: the path ends with a zero, and `stats` outlives the call.
    if unsafe { libc::statvfs(path.as_ptr(), &mut stats) } != 0 {
        return None;
    }
    u64::from(stats.f_bavail).checked_mul(stats.f_frsize)
}

/// Creates a folder and its parents with the usual access of a folder of the person: others may read it.
pub fn create_shared_dir(path: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o755).create(path)
}

/// Whether the entry belongs to the system or to `ours`, and no one else can change it.
fn entry_safe(uid: u32, gid: u32, mode: u32, ours: u32) -> bool {
    let owner = uid == 0 || uid == ours;
    // `/Applications` belongs to the system, and only administrators write there.
    let group_only_admin = uid == 0 && gid == ADMIN_GID;
    let others = mode & 0o002 == 0;
    let group = mode & 0o020 == 0 || group_only_admin;
    owner && others && group
}

/// Whether only the system, its administrators, and this user can change the entry.
pub fn is_trusted_entry(path: &Path) -> io::Result<bool> {
    let meta = std::fs::symlink_metadata(path)?;
    Ok(entry_safe(meta.uid(), meta.gid(), meta.mode(), our_uid()))
}

/// Whether the entry is of this user and no other user can write it. Others may read it.
pub fn check_ours(path: &Path) -> Result<(), Fault> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| Fault::Io)?;
    if !is_ours(&meta) {
        return Err(Fault::Owner);
    }
    if meta.mode() & 0o022 != 0 { Err(Fault::Open) } else { Ok(()) }
}

fn is_ours(meta: &Metadata) -> bool {
    meta.uid() == our_uid()
}

/// Whether the entry belongs to this user.
pub fn owned_by_us(path: &Path) -> io::Result<bool> {
    std::fs::symlink_metadata(path).map(|meta| is_ours(&meta))
}

/// Whether the entry is the socket of a local channel of this user.
pub fn is_our_channel(path: &Path) -> io::Result<bool> {
    std::fs::symlink_metadata(path).map(|meta| meta.file_type().is_socket() && is_ours(&meta))
}

/// Whether two absolute paths name the same program.
pub fn same_path(one: &Path, other: &Path) -> bool {
    one == other
}

/// A private folder of this user with a path short enough for any socket. Its sticky parent stops other users from
/// replacing ours.
pub fn short_private_dir(name: &str) -> PathBuf {
    PathBuf::from(format!("/tmp/{name}-{}", our_uid()))
}

/// The folder that holds the settings folder of every app of this user.
pub fn config_root() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|home| home.is_absolute())?;
    Some(home.join("Library/Application Support"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_system_its_administrators_and_we_may_change_a_trusted_entry() {
        assert!(entry_safe(0, 0, 0o755, 501));
        assert!(entry_safe(501, 20, 0o755, 501));
        assert!(entry_safe(0, ADMIN_GID, 0o775, 501), "/Applications");
        assert!(!entry_safe(501, 20, 0o775, 501), "group write on ours");
        assert!(!entry_safe(0, 0, 0o775, 501), "group write on root, not admin");
        assert!(!entry_safe(501, 20, 0o757, 501), "others write");
        assert!(!entry_safe(0, 0, 0o777, 501));
        assert!(!entry_safe(502, 20, 0o755, 501), "someone else owns it");
    }
}
