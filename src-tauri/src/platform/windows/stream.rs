//! The local two-way streams of Windows: its Unix sockets (Windows 10 1803 and later) between processes, which have a
//! path like those of Unix and whose other end the system names, and `memory_stream` inside this one.
//!
//! The standard library has no type for these sockets. `Socket` keeps one inside a `TcpStream`, whose reads, writes, and
//! timeouts are the calls of any stream socket of Windows.
//!
//! Windows resets a stream whose end closes with input that nobody read, and the reset takes with it what that end
//! wrote before. So a socket is closed only once the other end is done, or after `LINGER`.

use super::{
    identity::user_of_process,
    memory_stream::{self, AsyncEnd, End},
};
use crate::platform::{this_user, Peer, ProcessId};
use std::{
    io::{self, Read, Write},
    mem::zeroed,
    net::{Shutdown, TcpStream},
    os::windows::io::{AsRawSocket, FromRawSocket, RawSocket},
    path::Path,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Networking::WinSock::{
        accept, bind, connect, listen, WSAGetLastError, WSAIoctl, WSAPoll, WSASocketW, WSAStartup, AF_UNIX, INVALID_SOCKET, POLLRDNORM,
        SOCKADDR, SOCKET, SOCK_STREAM, WSADATA, WSAPOLLFD, WSA_FLAG_NO_HANDLE_INHERIT, WSA_FLAG_OVERLAPPED,
    },
    System::IO::CancelIoEx,
};

pub use super::memory_stream::AsyncEnd as AsyncLocalStream;

/// `SIO_AF_UNIX_GETPEERPID` of `afunix.h`: the process at the other end.
const GET_PEER_PID: u32 = 0x5800_0100;
/// The room for a path in `sockaddr_un`, with its end mark.
const PATH_ROOM: usize = 108;
/// Connections that wait for `accept`.
const BACKLOG: i32 = 128;
/// How long a closed socket waits for the other end to finish.
const LINGER: Duration = Duration::from_secs(5);

/// `sockaddr_un` of `afunix.h`.
#[repr(C)]
struct Address {
    family: u16,
    path: [u8; PATH_ROOM],
}

fn last_error() -> io::Error {
    // SAFETY: the call reads the last error of this thread.
    io::Error::from_raw_os_error(unsafe { WSAGetLastError() })
}

/// Windows needs one call before the first socket of a process.
fn start() -> io::Result<()> {
    static STARTED: OnceLock<i32> = OnceLock::new();
    let code = *STARTED.get_or_init(|| {
        // SAFETY: `data` is a valid out pointer, and all zeros is a valid value of it.
        let mut data: WSADATA = unsafe { zeroed() };
        // SAFETY: as above. The version is 2.2.
        unsafe { WSAStartup(0x0202, &mut data) }
    });
    if code == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code)) }
}

/// The address of a path. Windows takes it in UTF-8.
fn address(path: &Path) -> io::Result<Address> {
    let text = path.to_str().filter(|text| text.len() < PATH_ROOM && !text.contains('\0')).ok_or(io::ErrorKind::InvalidInput)?;
    let mut address = Address { family: AF_UNIX, path: [0; PATH_ROOM] };
    address.path[..text.len()].copy_from_slice(text.as_bytes());
    Ok(address)
}

/// A new socket that no child process inherits, inside a type that closes it.
fn socket() -> io::Result<TcpStream> {
    start()?;
    // SAFETY: plain values, and a null protocol is allowed.
    let socket = unsafe { WSASocketW(AF_UNIX.into(), SOCK_STREAM, 0, null(), 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT) };
    if socket == INVALID_SOCKET {
        return Err(last_error());
    }
    // SAFETY: the call above opened this socket, and only the new value owns it.
    Ok(unsafe { TcpStream::from_raw_socket(socket as RawSocket) })
}

fn raw(stream: &TcpStream) -> SOCKET {
    stream.as_raw_socket() as SOCKET
}

/// A socket to another process.
struct Socket {
    stream: TcpStream,
    /// This end was shut for reading. Windows neither wakes a read for that nor tells `WSAPoll`.
    shut: AtomicBool,
}

impl Socket {
    fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        if matches!(how, Shutdown::Read | Shutdown::Both) {
            self.shut.store(true, Ordering::Release);
            // Only the calls end, not the socket: see `LINGER`.
            wake(&self.stream);
        }
        if matches!(how, Shutdown::Write | Shutdown::Both) {
            self.stream.shutdown(Shutdown::Write)?;
        }
        Ok(())
    }

    fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.shut.load(Ordering::Acquire) {
            return Ok(0);
        }
        match (&self.stream).read(buffer) {
            Err(_) if self.shut.load(Ordering::Acquire) => Ok(0),
            read => read.map_err(like_unix),
        }
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let Ok(stream) = self.stream.try_clone() else { return };
        if stream.shutdown(Shutdown::Write).is_err() {
            return;
        }
        let _ = std::thread::Builder::new().name("local-close".into()).spawn(move || {
            let until = Instant::now() + LINGER;
            let mut stream = stream;
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(LINGER));
            while Instant::now() < until && stream.read(&mut [0u8; 4096]).is_ok_and(|count| count > 0) {}
        });
    }
}

#[derive(Clone)]
enum Kind {
    Socket(Arc<Socket>),
    Memory(Arc<End>),
}

/// One end of a local stream.
pub struct LocalStream(Kind);

impl std::fmt::Debug for LocalStream {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self.0 {
            Kind::Socket(_) => "LocalStream(socket)",
            Kind::Memory(_) => "LocalStream(memory)",
        })
    }
}

impl LocalStream {
    fn of(stream: TcpStream) -> Self {
        Self(Kind::Socket(Arc::new(Socket { stream, shut: AtomicBool::new(false) })))
    }

    pub fn connect(path: impl AsRef<Path>) -> io::Result<Self> {
        let (stream, address) = (socket()?, address(path.as_ref())?);
        // SAFETY: the address is valid for its size through the call.
        if unsafe { connect(raw(&stream), (&raw const address).cast::<SOCKADDR>(), size_of::<Address>() as i32) } != 0 {
            return Err(last_error());
        }
        Ok(Self::of(stream))
    }

    /// Two ends of one stream, both of this process.
    pub fn pair() -> io::Result<(Self, Self)> {
        let (one, other) = memory_stream::pair();
        Ok((Self(Kind::Memory(Arc::new(one))), Self(Kind::Memory(Arc::new(other)))))
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self(self.0.clone()))
    }

    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        match &self.0 {
            Kind::Socket(socket) => socket.shutdown(how),
            Kind::Memory(end) => {
                end.shutdown(how);
                Ok(())
            }
        }
    }

    pub fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        match &self.0 {
            Kind::Socket(socket) => socket.stream.set_nonblocking(on),
            Kind::Memory(end) => {
                end.set_nonblocking(on);
                Ok(())
            }
        }
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        match &self.0 {
            Kind::Socket(socket) => socket.stream.set_read_timeout(timeout),
            Kind::Memory(end) => {
                end.set_read_timeout(timeout);
                Ok(())
            }
        }
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        match &self.0 {
            Kind::Socket(socket) => socket.stream.set_write_timeout(timeout),
            Kind::Memory(end) => {
                end.set_write_timeout(timeout);
                Ok(())
            }
        }
    }

    pub fn read_timeout(&self) -> io::Result<Option<Duration>> {
        match &self.0 {
            Kind::Socket(socket) => socket.stream.read_timeout(),
            Kind::Memory(end) => Ok(end.read_timeout()),
        }
    }
}

/// Windows says `TimedOut` where Unix says `WouldBlock`. The callers know the second.
fn like_unix(error: io::Error) -> io::Error {
    if error.kind() == io::ErrorKind::TimedOut { io::ErrorKind::WouldBlock.into() } else { error }
}

impl Read for &LocalStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match &self.0 {
            Kind::Socket(socket) => socket.read(buffer),
            Kind::Memory(end) => end.read(buffer),
        }
    }
}

impl Read for LocalStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (&*self).read(buffer)
    }
}

impl Write for &LocalStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match &self.0 {
            Kind::Socket(socket) => (&socket.stream).write(buffer).map_err(like_unix),
            Kind::Memory(end) => end.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Write for LocalStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        (&*self).write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Listens at a path for the streams of other processes of this device.
#[derive(Debug)]
pub struct LocalListener(TcpStream);

impl LocalListener {
    pub fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        self.0.set_nonblocking(on)
    }

    /// The path must be new. Its folder says who may connect.
    pub fn bind(path: impl AsRef<Path>) -> io::Result<Self> {
        let (stream, address) = (socket()?, address(path.as_ref())?);
        // SAFETY: the address is valid for its size through the call.
        if unsafe { bind(raw(&stream), (&raw const address).cast::<SOCKADDR>(), size_of::<Address>() as i32) } != 0 {
            return Err(last_error());
        }
        // SAFETY: the socket is open and bound.
        if unsafe { listen(raw(&stream), BACKLOG) } != 0 {
            return Err(last_error());
        }
        Ok(Self(stream))
    }

    /// The next stream. The other end has no address of its own, as on Unix, where nobody reads it either.
    pub fn accept(&self) -> io::Result<(LocalStream, ())> {
        // SAFETY: the socket is open, and a null address is allowed.
        let socket = unsafe { accept(raw(&self.0), null_mut(), null_mut()) };
        if socket == INVALID_SOCKET {
            return Err(last_error());
        }
        // SAFETY: the call above opened this socket, and only the new value owns it.
        Ok((LocalStream::of(unsafe { TcpStream::from_raw_socket(socket as RawSocket) }), ()))
    }

    pub fn incoming(&self) -> impl Iterator<Item = io::Result<LocalStream>> + '_ {
        std::iter::repeat_with(|| self.accept().map(|(stream, ())| stream))
    }
}

/// Hands a stream to the async runtime. The links that it carries are all inside this process: `ssh.exe` talks to
/// this app through pipes, which threads copy into one end of a pair.
pub fn into_async(stream: LocalStream) -> io::Result<AsyncLocalStream> {
    match stream.0 {
        Kind::Memory(end) => Ok(AsyncEnd(end)),
        Kind::Socket(_) => Err(io::ErrorKind::Unsupported.into()),
    }
}

/// Ends the calls that wait on a socket in other threads, which Windows leaves waiting when the socket is shut.
fn wake(stream: &TcpStream) {
    // SAFETY: the socket is open, and a null pointer names every call that waits on it.
    unsafe { CancelIoEx(stream.as_raw_socket() as _, null()) };
}

/// Ends a TCP stream both ways, and every read and write that waits on it.
pub fn end_tcp(stream: &TcpStream) {
    let _ = stream.shutdown(Shutdown::Both);
    wake(stream);
}

/// Waits at most `wait` until a read will not block: data, the end, or an error. `false` when nothing came.
pub fn wait_readable(stream: &LocalStream, wait: Duration) -> io::Result<bool> {
    let socket = match &stream.0 {
        Kind::Socket(socket) => socket,
        Kind::Memory(end) => return Ok(end.wait_readable(wait)),
    };
    if socket.shut.load(Ordering::Acquire) {
        return Ok(true);
    }
    let mut watched = WSAPOLLFD { fd: raw(&socket.stream), events: POLLRDNORM, revents: 0 };
    let millis = wait.as_millis().clamp(1, i32::MAX as u128) as i32;
    // SAFETY: one live entry, and the count says one.
    match unsafe { WSAPoll(&mut watched, 1, millis) } {
        0 => Ok(false),
        ready if ready > 0 => Ok(true),
        _ => Err(last_error()),
    }
}

/// The user and the process at the other end, as the system says.
pub fn peer(stream: &LocalStream) -> Option<Peer> {
    let Kind::Socket(socket) = &stream.0 else {
        return Some(Peer { user: this_user(), process: Some(ProcessId(std::process::id())) });
    };
    let (mut pid, mut length) = (0u32, 0u32);
    // SAFETY: `pid` and `length` are valid for writes of the size that the call is told.
    let failed =
        unsafe { WSAIoctl(raw(&socket.stream), GET_PEER_PID, null(), 0, (&raw mut pid).cast(), size_of::<u32>() as u32, &mut length, null_mut(), None) };
    if failed != 0 || pid == 0 {
        return None;
    }
    Some(Peer { user: user_of_process(pid)?, process: Some(ProcessId(pid)) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    /// The two kinds of stream, with the folder of the socket.
    fn both(test: impl Fn(LocalStream, LocalStream)) {
        let (one, other) = LocalStream::pair().unwrap();
        test(one, other);
        let path = crate::test_support::temp_root().join(format!("s{}", thread::current().name().unwrap_or("").len()));
        let _ = std::fs::remove_file(&path);
        let listener = LocalListener::bind(&path).unwrap();
        let one = LocalStream::connect(&path).unwrap();
        test(one, listener.accept().unwrap().0);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_system_names_this_process_at_the_other_end() {
        both(|one, other| {
            for end in [&one, &other] {
                assert_eq!(peer(end), Some(Peer { user: this_user(), process: Some(ProcessId(std::process::id())) }));
            }
        });
    }

    #[test]
    fn a_shutdown_wakes_a_blocked_read_of_the_same_end() {
        both(|one, _other| {
            let reader = one.try_clone().unwrap();
            let read = thread::spawn(move || (&reader).read(&mut [0u8; 8]));
            thread::sleep(Duration::from_millis(100));
            one.shutdown(Shutdown::Both).unwrap();
            assert_eq!(read.join().unwrap().unwrap(), 0);
            assert!(wait_readable(&one, Duration::from_millis(1)).unwrap());
        });
    }

    #[test]
    fn what_an_end_wrote_is_read_after_it_closed_with_input_that_nobody_read() {
        both(|one, other| {
            (&one).write_all(b"a request with a body").unwrap();
            (&other).write_all(b"403").unwrap();
            drop(other);
            thread::sleep(Duration::from_millis(50));
            let mut answer = Vec::new();
            (&one).read_to_end(&mut answer).unwrap();
            assert_eq!(answer, b"403");
        });
    }

    #[test]
    fn the_end_of_a_tcp_stream_wakes_a_blocked_read_of_the_same_end() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let one = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let _other = listener.accept().unwrap();
        let mut reader = one.try_clone().unwrap();
        let read = thread::spawn(move || reader.read(&mut [0u8; 8]));
        thread::sleep(Duration::from_millis(100));
        end_tcp(&one);
        assert!(!matches!(read.join().unwrap(), Ok(1..)));
        assert_eq!((&one).read(&mut [0u8; 8]).unwrap(), 0);
    }

    #[test]
    fn a_full_stream_makes_its_writer_wait_and_a_reader_that_goes_ends_the_wait() {
        let (one, other) = LocalStream::pair().unwrap();
        let sent = vec![7u8; 300 * 1024];
        let writer = thread::spawn({
            let sent = sent.clone();
            move || (&one).write_all(&sent)
        });
        let mut got = Vec::new();
        (&other).read_to_end(&mut got).unwrap();
        assert!(writer.join().unwrap().is_ok() && got == sent);
        let (one, other) = LocalStream::pair().unwrap();
        let writer = thread::spawn(move || (&one).write_all(&sent));
        thread::sleep(Duration::from_millis(50));
        drop(other);
        assert_eq!(writer.join().unwrap().unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    }
}
