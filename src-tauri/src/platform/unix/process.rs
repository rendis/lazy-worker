//! Whether a process runs, for code that only has its id.

/// Whether a process with this id runs. A process of another user, which this one may not signal, runs too.
pub fn exists(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists; EPERM still means it does.
    unsafe { libc::kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
}
