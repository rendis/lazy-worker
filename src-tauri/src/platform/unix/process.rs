//! What every Unix answers alike about a process.

use crate::platform::ProcessId;
use std::io;

/// A process id as the system takes it, or nothing for a number that names none.
pub fn pid_t(pid: ProcessId) -> Option<libc::pid_t> {
    libc::pid_t::try_from(pid.0).ok().filter(|pid| *pid > 0)
}

/// Signal 0 only checks that the process exists. It sends nothing, and `EPERM` still means it exists.
pub fn exists(pid: ProcessId) -> bool {
    let Some(pid) = pid_t(pid) else { return false };
    // SAFETY: signal 0 sends nothing, and the id names one process, never a group.
    let result = unsafe { libc::kill(pid, 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Asks a process to end, as the system does when it stops. The process decides how.
pub fn ask_to_end(pid: ProcessId) -> bool {
    // SAFETY: `kill` takes numbers only, and the id names one process, never a group.
    pid_t(pid).is_some_and(|pid| unsafe { libc::kill(pid, libc::SIGTERM) == 0 })
}

/// sshd makes a new session for each connection with a terminal, and the helper leads it, so every process in it belongs
/// to this connection. Anywhere else, such as a test, the session is shared, and nothing is said.
pub fn own_session() -> Option<ProcessId> {
    // SAFETY: `getsid(0)` and `getpid` take no pointers.
    let (sid, pid) = unsafe { (libc::getsid(0), libc::getpid()) };
    (sid > 1 && sid == pid).then_some(ProcessId(sid as u32))
}
