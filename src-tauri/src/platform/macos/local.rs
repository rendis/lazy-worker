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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_names_this_process_at_the_other_end_of_a_pair() {
        let (one, _other) = LocalStream::pair().unwrap();
        let found = peer(&one).unwrap();
        assert_eq!(found.user, unix::local::this_user());
        assert_eq!(found.process, Some(ProcessId(std::process::id())));
    }
}
