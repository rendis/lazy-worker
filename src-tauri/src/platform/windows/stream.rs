//! The local two-way streams of Windows: its Unix sockets (Windows 10 1803 and later), which have a path like those of
//! Unix, and whose other end the system names.
//!
//! The standard library has no type for them. `LocalStream` keeps one inside a `TcpStream`, whose reads, writes, and
//! timeouts are the calls of any stream socket of Windows. Windows has no `socketpair`, so a pair is a connection to a
//! listener of this process.

use super::identity::user_of_process;
use crate::platform::{Peer, ProcessId};
use std::{
    io::{self, Read, Write},
    mem::zeroed,
    net::{Shutdown, TcpStream},
    os::windows::io::{AsRawSocket, FromRawSocket, RawSocket},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{Mutex, OnceLock},
    time::Duration,
};
use windows_sys::Win32::Networking::WinSock::{
    accept, bind, connect, listen, WSAGetLastError, WSAIoctl, WSAPoll, WSASocketW, WSAStartup, AF_UNIX, INVALID_SOCKET, POLLRDNORM, SOCKADDR,
    SOCKET, SOCK_STREAM, WSADATA, WSAPOLLFD, WSA_FLAG_NO_HANDLE_INHERIT, WSA_FLAG_OVERLAPPED,
};

pub use tokio::net::TcpStream as AsyncLocalStream;

/// `SIO_AF_UNIX_GETPEERPID` of `afunix.h`: the process at the other end.
const GET_PEER_PID: u32 = 0x5800_0100;
/// The room for a path in `sockaddr_un`, with its end mark.
const PATH_ROOM: usize = 108;
/// Connections that wait for `accept`.
const BACKLOG: i32 = 128;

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

/// One end of a local stream.
#[derive(Debug)]
pub struct LocalStream(TcpStream);

impl LocalStream {
    pub fn connect(path: impl AsRef<Path>) -> io::Result<Self> {
        let (stream, address) = (socket()?, address(path.as_ref())?);
        // SAFETY: the address is valid for its size through the call.
        if unsafe { connect(raw(&stream), (&raw const address).cast::<SOCKADDR>(), size_of::<Address>() as i32) } != 0 {
            return Err(last_error());
        }
        Ok(Self(stream))
    }

    /// Two ends of one stream, both of this process.
    pub fn pair() -> io::Result<(Self, Self)> {
        static LISTENER: Mutex<Option<(LocalListener, PathBuf)>> = Mutex::new(None);
        let mut listener = LISTENER.lock().unwrap_or_else(|error| error.into_inner());
        if listener.is_none() {
            let path = pair_path()?;
            *listener = Some((LocalListener::bind(&path)?, path));
        }
        let Some((listener, path)) = listener.as_ref() else { return Err(io::ErrorKind::NotFound.into()) };
        let ours = Self::connect(path)?;
        loop {
            // Another process of this user could reach the path. The system says who connected, and only this process
            // holds an end of a pair. The lock lets one thread of it connect at a time.
            let (theirs, ()) = listener.accept()?;
            if peer(&theirs).and_then(|peer| peer.process) == Some(ProcessId(std::process::id())) {
                return Ok((ours, theirs));
            }
        }
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        self.0.try_clone().map(Self)
    }

    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        self.0.shutdown(how)
    }

    pub fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        self.0.set_nonblocking(on)
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(timeout)
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_write_timeout(timeout)
    }

    pub fn read_timeout(&self) -> io::Result<Option<Duration>> {
        self.0.read_timeout()
    }
}

/// Where the listener of the pairs is: a private folder of this user, with a name of this process.
fn pair_path() -> io::Result<PathBuf> {
    let folder = std::env::temp_dir().join("lw-pairs");
    super::secure::create_private_dir(&folder)?;
    for entry in std::fs::read_dir(&folder)?.flatten() {
        let ended = entry.file_name().to_str().and_then(|name| name.parse().ok()).is_some_and(|pid: u32| user_of_process(pid).is_none());
        if ended {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let path = folder.join(std::process::id().to_string());
    let _ = std::fs::remove_file(&path);
    Ok(path)
}

/// Windows says `TimedOut` where Unix says `WouldBlock`. The callers know the second.
fn like_unix(error: io::Error) -> io::Error {
    if error.kind() == io::ErrorKind::TimedOut { io::ErrorKind::WouldBlock.into() } else { error }
}

impl Read for &LocalStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (&self.0).read(buffer).map_err(like_unix)
    }
}

impl Read for LocalStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (&*self).read(buffer)
    }
}

impl Write for &LocalStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        (&self.0).write(buffer).map_err(like_unix)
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
        Ok((LocalStream(unsafe { TcpStream::from_raw_socket(socket as RawSocket) }), ()))
    }

    pub fn incoming(&self) -> impl Iterator<Item = io::Result<LocalStream>> + '_ {
        std::iter::repeat_with(|| self.accept().map(|(stream, ())| stream))
    }
}

/// Hands a stream that does not block to the async runtime, which takes any stream socket of Windows as this type.
pub fn into_async(stream: LocalStream) -> io::Result<AsyncLocalStream> {
    AsyncLocalStream::from_std(stream.0)
}

/// Waits at most `wait` until a read will not block: data, the end, or an error. `false` when nothing came.
pub fn wait_readable(stream: &LocalStream, wait: Duration) -> io::Result<bool> {
    let mut watched = WSAPOLLFD { fd: raw(&stream.0), events: POLLRDNORM, revents: 0 };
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
    let (mut pid, mut length) = (0u32, 0u32);
    // SAFETY: `pid` and `length` are valid for writes of the size that the call is told.
    let failed = unsafe { WSAIoctl(raw(&stream.0), GET_PEER_PID, null(), 0, (&raw mut pid).cast(), size_of::<u32>() as u32, &mut length, null_mut(), None) };
    if failed != 0 || pid == 0 {
        return None;
    }
    Some(Peer { user: user_of_process(pid)?, process: Some(ProcessId(pid)) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::this_user;

    #[test]
    fn the_system_names_this_process_at_the_other_end() {
        let (one, other) = LocalStream::pair().unwrap();
        for end in [&one, &other] {
            assert_eq!(peer(end), Some(Peer { user: this_user(), process: Some(ProcessId(std::process::id())) }));
        }
    }

    #[test]
    fn a_shutdown_wakes_a_blocked_read_of_the_same_end() {
        let (one, _other) = LocalStream::pair().unwrap();
        let reader = one.try_clone().unwrap();
        let read = std::thread::spawn(move || (&reader).read(&mut [0u8; 8]));
        std::thread::sleep(Duration::from_millis(100));
        one.shutdown(Shutdown::Both).unwrap();
        assert!(matches!(read.join().unwrap(), Ok(0) | Err(_)));
    }

    #[test]
    fn many_threads_make_pairs_that_never_mix() {
        let threads: Vec<_> = (0..16u8)
            .map(|id| {
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        let (mut one, mut other) = LocalStream::pair().unwrap();
                        one.write_all(&[id; 32]).unwrap();
                        let mut got = [0u8; 32];
                        other.read_exact(&mut got).unwrap();
                        assert_eq!(got, [id; 32]);
                    }
                })
            })
            .collect();
        threads.into_iter().for_each(|thread| thread.join().unwrap());
    }
}
