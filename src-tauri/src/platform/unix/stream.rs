//! The local two-way streams of Unix: its own sockets.

use crate::platform::Duplex;
use std::{
    io,
    net::{Shutdown, TcpStream},
    os::fd::{AsFd, AsRawFd, BorrowedFd, RawFd},
    time::Duration,
};

pub use std::os::unix::net::{UnixListener as LocalListener, UnixStream as LocalStream};
pub use tokio::net::UnixStream as AsyncLocalStream;

/// Hands a stream that does not block to the async runtime.
pub fn into_async(stream: LocalStream) -> io::Result<AsyncLocalStream> {
    AsyncLocalStream::from_std(stream)
}

/// Ends a TCP stream both ways, and every read and write that waits on it.
pub fn end_tcp(stream: &TcpStream) {
    let _ = stream.shutdown(Shutdown::Both);
}

/// Waits at most `wait` until a read will not block: data, the end, or an error. `false` when nothing came.
pub fn wait_readable(stream: &LocalStream, wait: Duration) -> io::Result<bool> {
    let mut watched = libc::pollfd { fd: stream.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let millis = wait.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
    // SAFETY: one live `pollfd`, and the count says one.
    match unsafe { libc::poll(&mut watched, 1, millis) } {
        0 => Ok(false),
        ready if ready > 0 => Ok(true),
        _ => match io::Error::last_os_error() {
            error if error.kind() == io::ErrorKind::Interrupted => Ok(false),
            error => Err(error),
        },
    }
}

impl AsRawFd for Duplex {
    fn as_raw_fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }
}

impl AsFd for Duplex {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

