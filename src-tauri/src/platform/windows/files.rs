//! What the domain asks about files and folders, with the calls of Windows.

use super::secure::{check_private, wide};
use crate::platform::private::Fault;
use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io,
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::ERROR_CANT_ACCESS_FILE,
    Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetFileInformationByHandle, MoveFileExW, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, MOVEFILE_WRITE_THROUGH,
    },
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_RoamingAppData, SHGetKnownFolderPath},
};

/// Windows tells a link to a folder from one to a file, and lets an administrator or a developer make them.
#[cfg(test)]
pub fn symlink(target: impl AsRef<Path>, link: impl AsRef<Path>) -> io::Result<()> {
    if target.as_ref().is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

/// Opens a file to read it. A link in its place is refused, not followed.
pub fn open_no_follow(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new().read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)?;
    // The handle is of the entry itself, so nothing can put a link there after this check.
    if file.metadata()?.file_type().is_symlink() {
        return Err(io::Error::from_raw_os_error(ERROR_CANT_ACCESS_FILE as i32));
    }
    Ok(file)
}

/// The file that an sshd leaves for a login. Windows takes no logins of ours, so there is none to open.
pub fn open_sole_private(_: &Path) -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Whether an error says that a link stood where a file was wanted.
pub fn is_link_refusal(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_CANT_ACCESS_FILE as i32)
}

/// Windows answers a folder that its privacy rules close as any other permission.
pub fn is_privacy_denial(_: &io::Error) -> bool {
    false
}

/// The disk and the number of an entry on it.
fn entry_id(path: &Path) -> io::Result<(u32, u32, u32)> {
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut facts: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open for the whole call and `facts` is a valid out pointer.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut facts) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((facts.dwVolumeSerialNumber, facts.nFileIndexHigh, facts.nFileIndexLow))
}

/// Whether two paths name one entry of the disk, such as two spellings of a name.
pub fn same_entry(one: &Path, other: &Path) -> io::Result<bool> {
    Ok(entry_id(one)? == entry_id(other)?)
}

/// Renames, and fails when the new name exists.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    // SAFETY: both paths end with zero and live through the call.
    if unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The bytes that this user may still write on the disk of a folder.
pub fn free_space(folder: &Path) -> Option<u64> {
    let mut free = 0u64;
    // SAFETY: the path ends with zero, `free` is a valid out pointer, and the call allows null for the rest.
    (unsafe { GetDiskFreeSpaceExW(wide(folder).as_ptr(), &mut free, null_mut(), null_mut()) } != 0).then_some(free)
}

/// Creates a folder and its parents with the access that its parent gives.
pub fn create_shared_dir(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)
}

/// Whether only the system, its administrators, and this user can change the entry. An entry that others may read
/// counts as open here too, which refuses more than it must and never less.
pub fn is_trusted_entry(path: &Path) -> io::Result<bool> {
    match check_private(path) {
        Ok(()) => Ok(true),
        Err(Fault::Io) => Err(io::Error::last_os_error()),
        Err(_) => Ok(false),
    }
}

/// Whether the entry is of this user and no other user can write it. As above, one that others may read is refused.
pub fn check_ours(path: &Path) -> Result<(), Fault> {
    check_private(path)
}

/// Whether the entry belongs to this user.
pub fn owned_by_us(path: &Path) -> io::Result<bool> {
    match check_private(path) {
        Ok(()) | Err(Fault::Open) => Ok(true),
        Err(Fault::Owner) => Ok(false),
        Err(Fault::Io) => Err(io::Error::last_os_error()),
    }
}

/// Whether the entry is the socket of a local channel of this user. Windows keeps one as an entry of its own kind,
/// which is neither a file, a folder, nor a link.
pub fn is_our_channel(path: &Path) -> io::Result<bool> {
    let meta = std::fs::symlink_metadata(path)?;
    let special = meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 && !meta.file_type().is_symlink() && !meta.is_dir();
    Ok(special && owned_by_us(path)?)
}

/// Whether two absolute paths name the same program. Windows ignores case, and one may have the long prefix.
pub fn same_path(one: &Path, other: &Path) -> bool {
    let plain = |path: &Path| path.to_str().map(|text| text.strip_prefix(r"\\?\").unwrap_or(text).replace('/', r"\").to_lowercase());
    plain(one).is_some_and(|one| Some(one) == plain(other))
}

/// A private folder of this user with a short path. The temp folder is already of this user only.
pub fn short_private_dir(name: &str) -> PathBuf {
    std::env::temp_dir().join(name)
}

/// The folder that holds the settings folder of every app of this user.
pub fn config_root() -> Option<PathBuf> {
    let mut text = null_mut();
    // SAFETY: the folder id is a constant, the token may be null, and `text` is a valid out pointer.
    let failed = unsafe { SHGetKnownFolderPath(&FOLDERID_RoamingAppData, 0, null_mut(), &mut text) };
    // SAFETY: on success the system gives a text that ends with zero.
    let path = (failed == 0).then(|| unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(text, length)))
    });
    // SAFETY: the system allocated it, and it may be null.
    unsafe { CoTaskMemFree(text.cast()) };
    path
}
