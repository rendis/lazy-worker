//! One end of a local two-way stream whose reads always see the end of the other side.
//!
//! It is a socket of this device only: a Unix socket on macOS and on Windows.
//!
//! macOS can lose the wake of a thread blocked in `read` on a Unix socket when the other end calls
//! `shutdown(SHUT_WR)` at that moment: the end is marked on the socket, a later read returns 0, but
//! the blocked read sleeps on. A test program saw it 12 times in 640 000 half closes under load,
//! and never with `poll` before the read, nor with `close`. A read here waits with `poll`, and looks
//! again every `RECHECK`, so a lost wake costs at most that long and never a stream.

use super::{channel::wait_readable, LocalStream};
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    time::{Duration, Instant},
};

/// How long a read waits before it looks at the socket again.
const RECHECK: Duration = Duration::from_secs(1);

/// One end of a local stream. Read it through this type only: its reads see a half close at once,
/// or after `RECHECK` at most when the system lost the wake.
#[derive(Debug)]
pub struct Duplex(pub(super) LocalStream);

impl Duplex {
    pub fn new(stream: LocalStream) -> Self {
        Self(stream)
    }

    /// The socket, for code that reads it without blocking, such as an async runtime.
    pub fn into_inner(self) -> LocalStream {
        self.0
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        self.0.try_clone().map(Self)
    }

    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        self.0.shutdown(how)
    }

    /// Ends the stream both ways. macOS refuses `shutdown(Both)` with `ENOTCONN` once the other end
    /// has ended its writing, and then ends nothing, so the writing half is ended alone in that case.
    pub fn end(&self) {
        end(&self.0);
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(timeout)
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_write_timeout(timeout)
    }

    /// Waits until a read will not block: data, the end, or an error. A read timeout of the socket
    /// still holds, and ends the wait as a blocked read would end, with `WouldBlock`.
    fn wait(&self) -> io::Result<()> {
        let deadline = self.0.read_timeout()?.map(|timeout| Instant::now() + timeout);
        loop {
            let slice = match deadline {
                None => RECHECK,
                Some(deadline) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(io::ErrorKind::WouldBlock.into());
                    }
                    left.min(RECHECK)
                }
            };
            if wait_readable(&self.0, slice)? {
                return Ok(());
            }
        }
    }
}

/// Ends a socket both ways, as `Duplex::end` does.
pub fn end(socket: &LocalStream) {
    if socket.shutdown(Shutdown::Both).is_err() {
        let _ = socket.shutdown(Shutdown::Write);
    }
}

impl Read for &Duplex {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        self.wait()?;
        (&self.0).read(buffer)
    }
}

impl Read for Duplex {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (&*self).read(buffer)
    }
}

impl Write for &Duplex {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        (&self.0).write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Write for Duplex {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        (&*self).write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    fn pair() -> (Duplex, LocalStream) {
        let (ours, theirs) = LocalStream::pair().unwrap();
        (Duplex::new(ours), theirs)
    }

    #[test]
    fn a_read_gets_the_data_and_then_the_end_of_a_half_close() {
        let (mut duplex, mut other) = pair();
        let reader = thread::spawn(move || {
            let mut got = Vec::new();
            duplex.read_to_end(&mut got).unwrap();
            duplex.write_all(b"answer").unwrap();
            got
        });
        other.write_all(b"request").unwrap();
        other.shutdown(Shutdown::Write).unwrap();
        assert_eq!(reader.join().unwrap(), b"request");
        let mut answer = Vec::new();
        other.read_to_end(&mut answer).unwrap();
        assert_eq!(answer, b"answer");
    }

    #[test]
    fn a_read_timeout_still_ends_a_read_that_gets_nothing() {
        let (duplex, _other) = pair();
        duplex.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
        let error = (&duplex).read(&mut [0u8; 8]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }

    #[test]
    fn a_read_after_the_end_returns_at_once() {
        let (duplex, other) = pair();
        drop(other);
        assert_eq!((&duplex).read(&mut [0u8; 8]).unwrap(), 0);
    }
}
