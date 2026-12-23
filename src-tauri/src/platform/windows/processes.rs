//! The processes of Windows: a snapshot of the system for the list, and one handle for each fact of a process.

use super::identity::{this_user_sid, user_of_process, Handle};
use crate::platform::{Code, ExitWatch, ProcessId, ProcessIdentity, ProcessInfo, ProcessOwner, Processes, UserId};
use std::{
    ffi::{c_void, OsString},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::null_mut,
    sync::Arc,
};
use windows_sys::{
    Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation},
    Win32::{
        Foundation::{LocalFree, FILETIME, INVALID_HANDLE_VALUE, UNICODE_STRING, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
            Threading::{
                GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SYNCHRONIZE,
            },
        },
        UI::Shell::CommandLineToArgvW,
    },
};

pub fn adapter() -> Arc<dyn Processes> {
    Arc::new(Table)
}

struct Table;

/// One line of the snapshot: the process, the one that started it, and the file name of its program.
pub(super) struct Entry {
    pub pid: u32,
    parent: u32,
    pub name: String,
}

fn text(wide: &[u16]) -> OsString {
    OsString::from_wide(&wide[..wide.iter().position(|&unit| unit == 0).unwrap_or(wide.len())])
}

pub(super) fn snapshot() -> Vec<Entry> {
    // SAFETY: the call takes plain values and answers a handle or the invalid one.
    let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if list == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let list = Handle(list);
    let mut entries = Vec::new();
    // SAFETY: the struct is plain data, so all zeros is a valid value. Its size is set before the calls that fill it.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: the handle is open and `entry` is a valid struct of the size it names.
    let mut more = unsafe { Process32FirstW(list.0, &mut entry) } != 0;
    while more {
        entries.push(Entry {
            pid: entry.th32ProcessID,
            parent: entry.th32ParentProcessID,
            name: text(&entry.szExeFile).to_string_lossy().into_owned(),
        });
        // SAFETY: as above.
        more = unsafe { Process32NextW(list.0, &mut entry) } != 0;
    }
    entries
}

fn open(pid: u32, access: u32) -> Option<Handle> {
    // SAFETY: the call takes plain values and answers a handle or null.
    let process = unsafe { OpenProcess(access, 0, pid) };
    (!process.is_null()).then_some(Handle(process))
}

/// When a process started, or nothing when it is gone or not ours to ask.
pub(super) fn started(process: &Handle) -> Option<(u64, u64)> {
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut times: [FILETIME; 4] = unsafe { std::mem::zeroed() };
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: the handle is open and the four structs outlive the call.
    if unsafe { GetProcessTimes(process.0, created, exited, kernel, user) } == 0 {
        return None;
    }
    let ticks = u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime);
    // Seconds, and the hundreds of nanoseconds inside the second.
    Some((ticks / 10_000_000, ticks % 10_000_000))
}

/// Whether the process still runs. A handle outlives its process, so an open one proves nothing.
fn runs(process: &Handle) -> Result<bool, Code> {
    // SAFETY: the handle is open with the right to wait. A wait of zero only asks.
    match unsafe { WaitForSingleObject(process.0, 0) } {
        WAIT_TIMEOUT => Ok(true),
        WAIT_OBJECT_0 => Ok(false),
        _ => Err("runForProcessUnavailable"),
    }
}

const ASK: u32 = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;

/// A process of any user, to ask about it.
pub(super) fn open_to_ask(pid: u32) -> Option<Handle> {
    open(pid, ASK)
}

/// The process that started `entry`, or zero.
pub(super) fn parent(entry: &Entry) -> ProcessId {
    parent_of(entry, open_to_ask(entry.pid).as_ref().and_then(started))
}

/// The process that started `entry`, or none when it ended. Windows keeps the id after the end of the parent and may
/// give it again, so a parent that started after its child is another process.
fn parent_of(entry: &Entry, own: Option<(u64, u64)>) -> ProcessId {
    let parent = open(entry.parent, ASK).filter(|parent| runs(parent) == Ok(true));
    let older = match (parent.as_ref().and_then(started), own) {
        (Some(parent), Some(own)) => parent <= own,
        _ => false,
    };
    ProcessId(if older { entry.parent } else { 0 })
}

fn info_of(entry: &Entry) -> Option<ProcessInfo> {
    let process = open(entry.pid, ASK)?;
    if runs(&process) != Ok(true) || user_of_process(entry.pid)? != UserId::new(this_user_sid()) {
        return None;
    }
    let started = started(&process)?;
    let pid = ProcessId(entry.pid);
    // Windows has no sessions of processes: each one leads its own.
    Some(ProcessInfo { pid, parent: parent_of(entry, Some(started)), session: pid, started, name: entry.name.clone() })
}

/// The absolute path of the program of a process.
pub(super) fn program(pid: u32) -> Option<PathBuf> {
    let process = open(pid, ASK)?;
    let mut buffer = vec![0u16; 32_768];
    let mut length = buffer.len() as u32;
    // SAFETY: the handle is open and the buffer is valid for the length that the call is told.
    if unsafe { QueryFullProcessImageNameW(process.0, 0, buffer.as_mut_ptr(), &mut length) } == 0 {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&buffer[..length as usize])))
}

/// The command line a process started with, as the kernel keeps it.
fn command_line(process: &Handle) -> Option<Vec<u16>> {
    let mut length = 0;
    // SAFETY: a null buffer of zero bytes only asks for the size.
    unsafe { NtQueryInformationProcess(process.0, ProcessCommandLineInformation, null_mut(), 0, &mut length) };
    // `u64` keeps the buffer aligned for `UNICODE_STRING`.
    let mut buffer = vec![0u64; (length as usize).div_ceil(8).max(2)];
    let size = u32::try_from(buffer.len() * 8).ok()?;
    // SAFETY: the buffer is valid for the size that the call is told.
    let status = unsafe { NtQueryInformationProcess(process.0, ProcessCommandLineInformation, buffer.as_mut_ptr().cast::<c_void>(), size, &mut length) };
    if status != 0 {
        return None;
    }
    // SAFETY: the call wrote a `UNICODE_STRING` whose text is in the same buffer, and its length is in bytes.
    let mut line = unsafe {
        let text = &*buffer.as_ptr().cast::<UNICODE_STRING>();
        if text.Buffer.is_null() { Vec::new() } else { std::slice::from_raw_parts(text.Buffer, usize::from(text.Length) / 2).to_vec() }
    };
    line.push(0);
    Some(line)
}

/// A command line split as every C program of Windows splits it.
fn split(line: &[u16]) -> Option<Vec<OsString>> {
    if line.first().is_none_or(|&unit| unit == 0) {
        return Some(Vec::new());
    }
    let mut count = 0;
    // SAFETY: the line ends with a zero and `count` is a valid out pointer.
    let list = unsafe { CommandLineToArgvW(line.as_ptr(), &mut count) };
    if list.is_null() {
        return None;
    }
    let words = (0..usize::try_from(count).unwrap_or(0))
        .map(|at| {
            // SAFETY: the call answered `count` texts that end with a zero, alive until `LocalFree`.
            unsafe {
                let word = *list.add(at);
                let length = (0..).take_while(|&unit| *word.add(unit) != 0).count();
                OsString::from_wide(std::slice::from_raw_parts(word, length))
            }
        })
        .collect();
    // SAFETY: the list came from the call above and nothing uses it after this.
    unsafe { LocalFree(list.cast()) };
    Some(words)
}

struct Watch(Handle);

impl ExitWatch for Watch {
    fn running(&mut self) -> Result<bool, Code> {
        runs(&self.0)
    }
}

impl Processes for Table {
    fn list_own(&self) -> Vec<ProcessInfo> {
        snapshot().iter().filter_map(info_of).collect()
    }

    fn info(&self, pid: ProcessId) -> Option<ProcessInfo> {
        info_of(snapshot().iter().find(|entry| entry.pid == pid.0)?)
    }

    fn owner(&self, pid: ProcessId) -> Option<ProcessOwner> {
        let entry = snapshot().into_iter().find(|entry| entry.pid == pid.0)?;
        let user: UserId = user_of_process(pid.0)?;
        let own = open(pid.0, ASK).as_ref().and_then(started);
        Some(ProcessOwner { parent: parent_of(&entry, own), user })
    }

    fn program(&self, pid: ProcessId) -> Option<PathBuf> {
        program(pid.0)
    }

    fn arguments(&self, pid: ProcessId) -> Option<Vec<OsString>> {
        let words = split(&command_line(&open(pid.0, ASK)?)?)?;
        Some(words.into_iter().skip(1).collect())
    }

    /// Windows keeps no record of it that the process itself cannot change.
    fn environment(&self, _: ProcessId, _: &str) -> Option<Vec<OsString>> {
        None
    }

    fn alive(&self, process: &ProcessIdentity) -> bool {
        open(process.pid.0, ASK).is_some_and(|handle| runs(&handle) == Ok(true) && started(&handle) == Some(process.started))
    }

    fn exists(&self, pid: ProcessId) -> bool {
        match open(pid.0, ASK) {
            Some(process) => runs(&process) == Ok(true),
            // A process of another user may refuse the handle, and the snapshot still names it.
            None => snapshot().iter().any(|entry| entry.pid == pid.0),
        }
    }

    fn watch_exit(&self, pid: ProcessId) -> Result<Box<dyn ExitWatch>, Code> {
        let process = open(pid.0, ASK).ok_or("runForProcessUnavailable")?;
        if !runs(&process)? {
            return Err("runForProcessUnavailable");
        }
        Ok(Box::new(Watch(process)))
    }

    fn ssh_servers(&self, _: ProcessId) -> Vec<UserId> {
        Vec::new()
    }

    fn own_session(&self) -> Option<ProcessId> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    fn sleeper() -> std::process::Child {
        crate::spawn::command("ping.exe").args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap()
    }

    #[test]
    fn a_child_is_listed_with_its_parent_program_arguments_and_user() {
        let mut child = sleeper();
        let pid = ProcessId(child.id());
        let info = Table.info(pid).unwrap();
        assert_eq!((info.parent, info.name.to_lowercase().as_str()), (ProcessId(std::process::id()), "ping.exe"));
        assert!(Table.list_own().contains(&info));
        assert_eq!(Table.owner(pid).unwrap(), ProcessOwner { parent: ProcessId(std::process::id()), user: crate::platform::this_user() });
        assert!(Table.program(pid).unwrap().to_string_lossy().to_lowercase().ends_with("\\system32\\ping.exe"));
        assert_eq!(Table.arguments(pid).unwrap(), ["-n", "30", "127.0.0.1"]);
        let mut watch = Table.watch_exit(pid).unwrap();
        let identity = ProcessIdentity { pid, started: info.started };
        assert!(watch.running().unwrap() && Table.alive(&identity) && Table.exists(pid));
        assert!(!Table.alive(&ProcessIdentity { pid, started: (1, 1) }));
        child.kill().unwrap();
        child.wait().unwrap();
        // `child` still holds a handle, so the id is not free, and the process must read as gone anyway.
        assert!(!watch.running().unwrap() && !Table.alive(&identity) && !Table.exists(pid));
        assert!(Table.watch_exit(pid).is_err());
    }

    #[test]
    fn a_line_splits_as_the_programs_of_windows_split_it() {
        let words = |line: &str| split(&line.encode_utf16().chain([0]).collect::<Vec<_>>()).unwrap();
        assert_eq!(words(r#""C:\Program Files\x.exe" a "b c" "d\"e" """#), [r"C:\Program Files\x.exe", "a", "b c", "d\"e", ""]);
        assert!(words("").is_empty());
    }
}
