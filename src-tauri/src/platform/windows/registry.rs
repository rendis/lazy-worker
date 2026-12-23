//! The values of the registry that the adapters read, and the few of this user that the app writes.

use std::{ffi::OsString, io, os::windows::ffi::OsStringExt, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::{
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD,
        RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    },
};

pub use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER as USER, HKEY_LOCAL_MACHINE as MACHINE};

/// The longest value that is read, in bytes. `Path` is the longest one there is, and Windows caps it at this.
const MAX_VALUE: usize = 64 * 1024;

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The units of a value of one of `kinds`, and its size in bytes.
fn read(root: HKEY, key: &str, name: &str, kinds: u32) -> Option<(Vec<u16>, usize)> {
    let (key, name) = (wide(key), wide(name));
    let mut buffer = vec![0u16; MAX_VALUE / 2];
    let mut size = MAX_VALUE as u32;
    // SAFETY: the names end with a zero and the buffer is valid for the size that the call is told.
    let status = unsafe { RegGetValueW(root, key.as_ptr(), name.as_ptr(), kinds, null_mut(), buffer.as_mut_ptr().cast(), &mut size) };
    (status == ERROR_SUCCESS).then_some((buffer, size as usize))
}

/// A text, with the variables in it expanded.
pub fn read_text(root: HKEY, key: &str, name: &str) -> Option<OsString> {
    let (units, _) = read(root, key, name, RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ)?;
    // The text ends at its zero: for one with variables, the size that comes back counts more than the text.
    Some(OsString::from_wide(units.split(|unit| *unit == 0).next()?))
}

/// A number of this user.
pub fn read_number(key: &str, name: &str) -> Option<u32> {
    let (units, size) = read(USER, key, name, RRF_RT_REG_DWORD)?;
    (size == 4).then(|| u32::from(units[0]) | u32::from(units[1]) << 16)
}

/// The bytes of a value of this user.
pub fn read_bytes(key: &str, name: &str) -> Option<Vec<u8>> {
    let (units, size) = read(USER, key, name, RRF_RT_REG_BINARY)?;
    Some(units.into_iter().flat_map(u16::to_le_bytes).take(size).collect())
}

/// Writes a text of this user, and makes its key when there is none.
pub fn write_text(key: &str, name: &str, text: &str) -> io::Result<()> {
    let (key, name, text) = (wide(key), wide(name), wide(text));
    // SAFETY: the three texts end with a zero and live for the whole call, and the size is the one of the last.
    answer(unsafe { RegSetKeyValueW(USER, key.as_ptr(), name.as_ptr(), REG_SZ, text.as_ptr().cast(), (text.len() * 2) as u32) })
}

/// Deletes a value of this user. One that is not there is already deleted.
pub fn delete(key: &str, name: &str) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: both names end with a zero and live for the whole call.
    match unsafe { RegDeleteKeyValueW(USER, key.as_ptr(), name.as_ptr()) } {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
        status => answer(status),
    }
}

/// Deletes a key of this user with all that is in it.
#[cfg(test)]
pub fn delete_key(key: &str) -> io::Result<()> {
    use windows_sys::Win32::System::Registry::RegDeleteTreeW;
    let key = wide(key);
    // SAFETY: the name ends with a zero and lives for the whole call.
    answer(unsafe { RegDeleteTreeW(USER, key.as_ptr()) })
}

fn answer(status: u32) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_written_read_and_deleted() {
        let key = format!(r"Software\Lazy Worker tests\{}", std::process::id());
        assert_eq!(read_text(USER, &key, "name"), None);
        write_text(&key, "name", "caf\u{e9} \u{65e5}").unwrap();
        assert_eq!(read_text(USER, &key, "name").unwrap(), "caf\u{e9} \u{65e5}");
        assert_eq!(read_number(&key, "name"), None, "another kind is not read as a number");
        write_text(&key, "empty", "").unwrap();
        assert_eq!(read_text(USER, &key, "empty").unwrap(), "");
        delete(&key, "name").unwrap();
        delete(&key, "name").unwrap();
        assert_eq!(read_text(USER, &key, "name"), None);
        delete_key(&key).unwrap();
    }
}
