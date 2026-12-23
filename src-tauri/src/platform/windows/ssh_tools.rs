//! The OpenSSH programs that come with Windows, in a folder that only the system writes.

use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::{Path, PathBuf}, sync::OnceLock};
use windows_sys::Win32::System::SystemInformation::{GetSystemDirectoryW, GetSystemWindowsDirectoryW};

pub const NO_FILE: &str = "NUL";
/// The OpenSSH of Windows has no `ControlMaster`.
pub const SHARES_CONNECTIONS: bool = false;
/// Windows asks the DNS server for a `.local` name as well, and waits about 11 s for one that does not answer.
pub const NAMES_ARE_SLOW: bool = true;
/// The least that still says why a connection failed: at `ERROR` this ssh says nothing when the port is closed.
pub const LOG_LEVEL: &str = "INFO";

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

/// The client is an optional feature of Windows, which comes with it but can be removed.
pub fn installed() -> bool {
    [client(), keygen()].iter().all(|program| Path::new(program).is_file())
}

/// Adds that feature with the tool of Windows for it, which downloads it from Windows Update. Windows asks for an
/// administrator first. It blocks until the tool ends.
pub fn install() -> Result<(), &'static str> {
    if installed() {
        return Ok(());
    }
    let tool = system_folder().join("Dism.exe");
    super::shell::run_as_administrator(&tool, "/Online /Add-Capability /CapabilityName:OpenSSH.Client~~~~0.0.1.0 /NoRestart /Quiet")
        .map_err(|code| if code == "adminCanceled" { code } else { "sshClientInstallFailed" })?;
    // What counts is that the programs are there. A restart can be pending, and the code of the tool says so too.
    if installed() { Ok(()) } else { Err("sshClientInstallFailed") }
}

pub fn keygen() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| program("ssh-keygen.exe"))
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
