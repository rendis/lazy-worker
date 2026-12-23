//! The macOS adapter of the local channel facts: `getpeereid` and `LOCAL_PEERPID`.

use crate::platform::{unix, LocalStream, Peer, ProcessId};
use std::os::fd::AsRawFd;

/// The user and the process at the other end of a Unix socket. Nothing when the kernel names no user.
pub fn peer(stream: &LocalStream) -> Option<Peer> {
    let (mut uid, mut gid) = (0u32, 0u32);
    // SAFETY: the descriptor is open for the whole call, and both pointers are valid for writes.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return None;
    }
    let mut pid: libc::pid_t = 0;
    let mut length = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
    // SAFETY: the descriptor is open for the whole call, and `pid` and `length` are valid for writes.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&mut pid as *mut libc::pid_t).cast(),
            &mut length,
        )
    };
    let process = u32::try_from(pid).ok().filter(|pid| result == 0 && *pid > 0).map(ProcessId);
    Some(Peer { user: unix::local::user(uid), process })
}
