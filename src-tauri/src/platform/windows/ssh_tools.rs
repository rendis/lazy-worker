//! The OpenSSH programs that come with Windows, in a folder that only the system writes.

use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::{Path, PathBuf}, sync::OnceLock};
use windows_sys::Win32::System::SystemInformation::{GetSystemDirectoryW, GetSystemWindowsDirectoryW};

pub const NO_FILE: &str = "NUL";
/// The OpenSSH of Windows has no `ControlMaster`.
pub const SHARES_CONNECTIONS: bool = false;

/// The folder that a call of the system names. The environment could name another one.
fn folder(ask: unsafe extern "system" fn(*mut u16, u32) -> u32) -> PathBuf {
    let mut buffer = [0u16; 260];
    // SAFETY: the buffer is valid for the length that the call is told.
    let length = unsafe { ask(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    PathBuf::from(OsString::from_wide(&buffer[..length.min(buffer.len())]))
}

/// The folder of the programs of Windows, which only the system writes.
pub fn system_folder() -> PathBuf {
    folder(GetSystemDirectoryW)
}

fn program(name: &str) -> String {
    system_folder().join("OpenSSH").join(name).to_string_lossy().into_owned()
}

pub fn client() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| program("ssh.exe"))
}

pub fn keygen() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| program("ssh-keygen.exe"))
}

pub fn keyscan() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| program("ssh-keyscan.exe"))
}

/// The whole environment of these programs. Without `SystemRoot` no program of Windows opens a socket.
pub fn environment() -> Vec<(&'static str, OsString)> {
    let mut list = vec![("SystemRoot", folder(GetSystemWindowsDirectoryW).into_os_string()), ("PATH", system_folder().into_os_string())];
    for name in ["USERPROFILE", "ProgramData", "TEMP"] {
        list.extend(std::env::var_os(name).map(|value| (name, value)));
    }
    list
}

/// A path as a config file of ssh and its prompts write it: with `/`, because `\` starts an escape there.
pub fn path_text(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    Some(text.strip_prefix(r"\\?\").unwrap_or(text).replace('\\', "/"))
}
