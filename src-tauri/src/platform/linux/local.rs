//! The Linux adapter of the local channel facts: `SO_PEERCRED`.

use crate::platform::{unix, LocalStream, Peer, ProcessId};
use std::{mem::size_of, os::fd::AsRawFd};

/// The user and the process at the other end of a Unix socket, as they were when it connected. Nothing when the kernel
/// names no user.
pub fn peer(stream: &LocalStream) -> Option<Peer> {
    let mut found = libc::ucred { pid: 0, uid: u32::MAX, gid: u32::MAX };
    let mut length = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the descriptor is open for the whole call, and `found` and `length` are valid for writes.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut found as *mut libc::ucred).cast(),
            &mut length,
        )
    };
    // The kernel answers with no user (-1) for a socket that has no peer.
    if result != 0 || length as usize != size_of::<libc::ucred>() || found.uid == u32::MAX {
        return None;
    }
    let process = u32::try_from(found.pid).ok().filter(|pid| *pid > 0).map(ProcessId);
    Some(Peer { user: unix::local::user(found.uid), process })
}
