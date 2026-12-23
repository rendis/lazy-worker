//! A two-way stream between two parts of this process, kept in memory.
//!
//! Windows drops what a Unix socket still holds for its reader once the other end closes with input that nobody read,
//! and it never wakes a read of the end that was shut. The streams of this app count on both, as macOS gives them, so
//! the streams inside the process do not go through the system.

use std::{
    collections::VecDeque,
    io,
    net::Shutdown,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, MutexGuard,
    },
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// What one direction holds before its writer waits.
const ROOM: usize = 64 * 1024;

#[derive(Default)]
struct State {
    bytes: VecDeque<u8>,
    /// Its writer ended it: what is held is still read, and then the end.
    ended: bool,
    /// Its reader is gone: a write fails.
    dropped: bool,
    reader: Option<Waker>,
    writer: Option<Waker>,
}

/// One direction of a stream.
#[derive(Default)]
struct Pipe {
    state: Mutex<State>,
    changed: Condvar,
}

impl Pipe {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Changes the state and wakes both sides.
    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.lock();
        change(&mut state);
        let wakers = [state.reader.take(), state.writer.take()];
        drop(state);
        self.changed.notify_all();
        wakers.into_iter().flatten().for_each(Waker::wake);
    }

    fn end(&self) {
        self.change(|state| state.ended = true);
    }

    fn forget(&self) {
        self.change(|state| {
            state.dropped = true;
            state.bytes = VecDeque::new();
        });
    }

    /// Takes what fits in `buffer`. Nothing when a reader has to wait.
    fn take(&self, buffer: &mut [u8]) -> Option<usize> {
        let mut state = self.lock();
        if state.bytes.is_empty() {
            return (state.ended || state.dropped || buffer.is_empty()).then_some(0);
        }
        let count = state.bytes.len().min(buffer.len());
        for (slot, byte) in buffer.iter_mut().zip(state.bytes.drain(..count)) {
            *slot = byte;
        }
        drop(state);
        self.change(|_| {});
        Some(count)
    }

    /// Puts what fits of `bytes`. Nothing when a writer has to wait.
    fn put(&self, bytes: &[u8]) -> Option<io::Result<usize>> {
        let mut state = self.lock();
        if state.ended || state.dropped {
            return Some(Err(io::ErrorKind::BrokenPipe.into()));
        }
        let count = bytes.len().min(ROOM - state.bytes.len());
        if count == 0 && !bytes.is_empty() {
            return None;
        }
        state.bytes.extend(&bytes[..count]);
        drop(state);
        self.change(|_| {});
        Some(Ok(count))
    }

    /// Waits for `ready`, at most `wait`. `false` when the time ended first.
    fn wait(&self, wait: Option<Duration>, ready: impl Fn(&State) -> bool) -> bool {
        let deadline = wait.map(|wait| Instant::now() + wait);
        let mut state = self.lock();
        while !ready(&state) {
            state = match deadline.map(|deadline| deadline.saturating_duration_since(Instant::now())) {
                Some(left) if left.is_zero() => return false,
                Some(left) => self.changed.wait_timeout(state, left).unwrap_or_else(|error| error.into_inner()).0,
                None => self.changed.wait(state).unwrap_or_else(|error| error.into_inner()),
            };
        }
        true
    }
}

fn readable(state: &State) -> bool {
    !state.bytes.is_empty() || state.ended || state.dropped
}

fn writable(state: &State) -> bool {
    state.bytes.len() < ROOM || state.ended || state.dropped
}

/// One end. It ends both ways when it is dropped, and the other end still reads what this one wrote.
pub struct End {
    incoming: Arc<Pipe>,
    outgoing: Arc<Pipe>,
    nonblocking: AtomicBool,
    read_timeout: Mutex<Option<Duration>>,
    write_timeout: Mutex<Option<Duration>>,
}

pub fn pair() -> (End, End) {
    let (one, other) = (Arc::new(Pipe::default()), Arc::new(Pipe::default()));
    let end = |incoming: &Arc<Pipe>, outgoing: &Arc<Pipe>| End {
        incoming: incoming.clone(),
        outgoing: outgoing.clone(),
        nonblocking: AtomicBool::new(false),
        read_timeout: Mutex::default(),
        write_timeout: Mutex::default(),
    };
    (end(&one, &other), end(&other, &one))
}

fn get(timeout: &Mutex<Option<Duration>>) -> Option<Duration> {
    *timeout.lock().unwrap_or_else(|error| error.into_inner())
}

impl End {
    pub fn set_nonblocking(&self, on: bool) {
        self.nonblocking.store(on, Ordering::Relaxed);
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) {
        *self.read_timeout.lock().unwrap_or_else(|error| error.into_inner()) = timeout;
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) {
        *self.write_timeout.lock().unwrap_or_else(|error| error.into_inner()) = timeout;
    }

    pub fn read_timeout(&self) -> Option<Duration> {
        get(&self.read_timeout)
    }

    pub fn wait_readable(&self, wait: Duration) -> bool {
        self.incoming.wait(Some(wait), readable)
    }

    pub fn shutdown(&self, how: Shutdown) {
        if matches!(how, Shutdown::Read | Shutdown::Both) {
            self.incoming.forget();
        }
        if matches!(how, Shutdown::Write | Shutdown::Both) {
            self.outgoing.end();
        }
    }

    pub fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            if let Some(count) = self.incoming.take(buffer) {
                return Ok(count);
            }
            if self.nonblocking.load(Ordering::Relaxed) || !self.incoming.wait(self.read_timeout(), readable) {
                return Err(io::ErrorKind::WouldBlock.into());
            }
        }
    }

    pub fn write(&self, bytes: &[u8]) -> io::Result<usize> {
        loop {
            if let Some(done) = self.outgoing.put(bytes) {
                return done;
            }
            if self.nonblocking.load(Ordering::Relaxed) || !self.outgoing.wait(get(&self.write_timeout), writable) {
                return Err(io::ErrorKind::WouldBlock.into());
            }
        }
    }
}

impl Drop for End {
    fn drop(&mut self) {
        self.shutdown(Shutdown::Both);
    }
}

/// An end that the async runtime reads and writes, by one task at a time.
pub struct AsyncEnd(pub Arc<End>);

impl AsyncEnd {
    /// One half that reads and one that writes, for two tasks.
    pub fn into_split(self) -> (Self, Self) {
        (Self(self.0.clone()), self)
    }
}

impl AsyncRead for AsyncEnd {
    fn poll_read(self: Pin<&mut Self>, context: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let pipe = &self.0.incoming;
        {
            let mut state = pipe.lock();
            if !readable(&state) {
                state.reader = Some(context.waker().clone());
                return Poll::Pending;
            }
        }
        // Only this task reads, so what was there still is.
        let count = pipe.take(buffer.initialize_unfilled()).unwrap_or(0);
        buffer.advance(count);
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for AsyncEnd {
    fn poll_write(self: Pin<&mut Self>, context: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        let pipe = &self.0.outgoing;
        {
            let mut state = pipe.lock();
            if !writable(&state) {
                state.writer = Some(context.waker().clone());
                return Poll::Pending;
            }
        }
        Poll::Ready(pipe.put(bytes).unwrap_or(Ok(0)))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.0.shutdown(Shutdown::Write);
        Poll::Ready(Ok(()))
    }
}
