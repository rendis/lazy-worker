//! One multiplexed link: many byte streams inside one SSH session between two Lazy Workers.
//!
//! The hub opens one SSH session for each device and each service, and every connection of that
//! service travels inside it as a yamux stream (the `yamux` crate of libp2p, the protocol of
//! HashiCorp's yamux). Each stream has a buffer and a window of its own, so a stream whose reader is
//! slow, such as a big download, never stalls the other streams. The SSH session finds a link whose
//! other side is gone (`ServerAliveInterval` of our config), and a new link of the same device and
//! service replaces the old one.
//!
//! One side opens streams: the side that has the connection of an app. The other side accepts them
//! and serves each one (`Accept`). A side that only opens refuses every stream that the other side
//! opens. A link carries at most `MAX_STREAMS` streams at once: the opener refuses the next one with
//! `streamsFull`. yamux itself ends a link past `HARD_STREAMS`, which only a broken or hostile other
//! side reaches.
//!
//! The code around a link is blocking, so each stream reaches it as one end of a socket pair
//! (`platform::Duplex`, whose reads see a half close even when macOS loses its wake). The runtime of
//! the links copies the other end to the yamux stream, with half-close in both directions, so an HTTP
//! request and its answer, or a tunnel, work as they do on a socket.

use crate::platform::Duplex;
use std::{
    io::{Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Condvar, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

/// Streams that one link carries at once, at most.
pub const MAX_STREAMS: usize = 512;
/// The bound of yamux, past which it ends the link. A stream that ended on one side may still count
/// on the other for a moment, so it has room above `MAX_STREAMS`.
const HARD_STREAMS: usize = 2 * MAX_STREAMS;
/// The receive buffers of all streams of a link together, at most: each stream gets the window of
/// the protocol (256 KiB), and one that moves much data may grow its own.
const RECEIVE_WINDOW: usize = 256 * 1024 * 1024;
/// How long opening one stream may take.
const OPEN_WAIT: Duration = Duration::from_secs(10);

/// Open files that the app asks for. Each stream holds several: its two ends, their copies, and the
/// socket of its target.
const OPEN_FILES: libc::rlim_t = 8192;

/// The test process raises the limit before its first test, as the app does before its first link.
/// The limit belongs to the whole process, so without this a test that opens hundreds of sockets
/// passes or fails by whether another test raised it first: a terminal of macOS starts with 256.
#[cfg(all(test, target_os = "macos"))]
#[used]
#[link_section = "__DATA,__mod_init_func"]
static RAISE_BEFORE_TESTS: extern "C" fn() = {
    extern "C" fn raise() {
        raise_open_files();
    }
    raise
};

/// Raises how many files this process may hold open, once, before any stream. macOS starts an app with
/// 256, which a desktop app that opens dozens of connections at once uses up: past it no socket opens,
/// and every new connection fails at once. The hard limit of the system stays as it is.
pub fn raise_open_files() {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: both calls take a pointer to a live `rlimit`.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
            return;
        }
        let wanted = OPEN_FILES.min(limit.rlim_max);
        if limit.rlim_cur < wanted {
            limit.rlim_cur = wanted;
            libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
        }
    }
}

/// Serves one stream that the other side opened. It runs on a thread of its own.
pub type Accept = Arc<dyn Fn(Duplex) + Send + Sync>;

/// The runtime of every link: two threads that move the bytes of all streams.
fn runtime() -> Option<&'static tokio::runtime::Runtime> {
    static RUNTIME: OnceLock<Option<tokio::runtime::Runtime>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("mux")
                .enable_io()
                .enable_time()
                .build()
                .ok()
        })
        .as_ref()
}

fn config() -> yamux::Config {
    let mut config = yamux::Config::default();
    config.set_max_num_streams(HARD_STREAMS).set_max_connection_receive_window(Some(RECEIVE_WINDOW));
    config
}

/// A stream that `Link::open` asked for, with its place and where its end goes.
struct Opening {
    place: Place,
    answer: mpsc::Sender<Result<Duplex, &'static str>>,
}

#[derive(Default)]
struct State {
    /// Cancelled when the session ended, so every copy ends with it.
    over: tokio_util::sync::CancellationToken,
    /// Streams open now, and those being opened.
    streams: AtomicUsize,
    /// When the last stream ended, or when the link opened.
    quiet_since: Mutex<Option<Instant>>,
    ended: Mutex<bool>,
    changed: Condvar,
}

impl State {
    /// Takes a place for one stream, or none when the link is full.
    fn reserve(self: &Arc<Self>) -> Option<Place> {
        let taken = self.streams.fetch_add(1, Ordering::SeqCst);
        if taken >= MAX_STREAMS {
            self.streams.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Place(self.clone()))
    }

    fn end(&self) {
        self.over.cancel();
        *self.ended.lock().unwrap_or_else(|error| error.into_inner()) = true;
        self.changed.notify_all();
    }
}

/// The place of one stream. It is given back when its copy ends.
struct Place(Arc<State>);

impl Drop for Place {
    fn drop(&mut self) {
        if self.0.streams.fetch_sub(1, Ordering::SeqCst) == 1 {
            *self.0.quiet_since.lock().unwrap_or_else(|error| error.into_inner()) = Some(Instant::now());
        }
    }
}

/// One link. Closing it ends every stream inside it.
pub struct Link {
    commands: tokio::sync::mpsc::UnboundedSender<Opening>,
    /// The socket under the session, to end it at once.
    raw: UnixStream,
    state: Arc<State>,
    closed: AtomicBool,
}

impl Link {
    /// Starts a link on `transport`, which already carries the SSH session. With `accept`, this side
    /// serves the streams that the other side opens. Without it, this side only opens streams.
    pub fn start(transport: UnixStream, accept: Option<Accept>) -> Result<Arc<Self>, &'static str> {
        use tokio_util::compat::TokioAsyncReadCompatExt;
        let runtime = runtime().ok_or("linkDown")?;
        let raw = transport.try_clone().map_err(|_| "linkDown")?;
        transport.set_nonblocking(true).map_err(|_| "linkDown")?;
        let _entered = runtime.enter();
        let socket = tokio::net::UnixStream::from_std(transport).map_err(|_| "linkDown")?;
        // Stream ids of the two sides differ by parity, so the side that serves is the server.
        let mode = if accept.is_some() { yamux::Mode::Server } else { yamux::Mode::Client };
        let connection = yamux::Connection::new(socket.compat(), config(), mode);
        let state = Arc::new(State { quiet_since: Mutex::new(Some(Instant::now())), ..State::default() });
        let (commands, waiting) = tokio::sync::mpsc::unbounded_channel();
        runtime.spawn(drive(connection, waiting, accept, state.clone()));
        Ok(Arc::new(Self { commands, raw, state, closed: AtomicBool::new(false) }))
    }

    /// Opens one stream to the other side, which serves it. Gives this side's end of it.
    pub fn open(&self) -> Result<Duplex, &'static str> {
        if !self.is_up() {
            return Err("linkDown");
        }
        let place = self.state.reserve().ok_or("streamsFull")?;
        let (answer, opened) = mpsc::channel();
        self.commands.send(Opening { place, answer }).map_err(|_| "linkDown")?;
        opened.recv_timeout(OPEN_WAIT).unwrap_or(Err("linkDown"))
    }

    /// Whether the session is still up.
    pub fn is_up(&self) -> bool {
        !self.closed.load(Ordering::SeqCst) && !*self.state.ended.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Streams open now.
    pub fn streams(&self) -> usize {
        self.state.streams.load(Ordering::SeqCst)
    }

    /// How long the link has carried no stream. Zero while one is open.
    pub fn quiet_for(&self) -> Duration {
        match *self.state.quiet_since.lock().unwrap_or_else(|error| error.into_inner()) {
            Some(since) if self.streams() == 0 => since.elapsed(),
            _ => Duration::ZERO,
        }
    }

    /// Ends the link at once, and every stream in it.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        end(&self.raw);
    }

    /// Waits until the link ended.
    pub fn wait(&self) {
        let mut ended = self.state.ended.lock().unwrap_or_else(|error| error.into_inner());
        while !*ended {
            ended = self.state.changed.wait(ended).unwrap_or_else(|error| error.into_inner());
        }
    }

    /// Waits until the link ended, or `wait` passed. True when it ended.
    pub fn wait_timeout(&self, wait: Duration) -> bool {
        let ended = self.state.ended.lock().unwrap_or_else(|error| error.into_inner());
        let (ended, _) = self.state.changed.wait_timeout_while(ended, wait, |ended| !*ended).unwrap_or_else(|error| error.into_inner());
        *ended
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.close();
    }
}

/// Runs one session, as yamux asks: one task polls the connection, which moves the frames of every
/// stream, opens the streams that were asked for, and takes those that the other side opens.
async fn drive(
    mut connection: yamux::Connection<tokio_util::compat::Compat<tokio::net::UnixStream>>,
    mut waiting: tokio::sync::mpsc::UnboundedReceiver<Opening>,
    accept: Option<Accept>,
    state: Arc<State>,
) {
    use std::task::Poll;
    let mut queued: std::collections::VecDeque<Opening> = std::collections::VecDeque::new();
    std::future::poll_fn(|cx| loop {
        while let Poll::Ready(Some(opening)) = waiting.poll_recv(cx) {
            queued.push_back(opening);
        }
        if !queued.is_empty() {
            match connection.poll_new_outbound(cx) {
                Poll::Ready(Ok(stream)) => {
                    if let Some(Opening { place, answer }) = queued.pop_front() {
                        let _ = answer.send(bridge(stream, place, true, &state).map_err(|_| "linkDown"));
                    }
                    continue;
                }
                Poll::Ready(Err(_)) => return Poll::Ready(()),
                Poll::Pending => {}
            }
        }
        match connection.poll_next_inbound(cx) {
            Poll::Ready(Some(Ok(stream))) => {
                // A side that only opens refuses the stream: dropping it resets it.
                let (Some(accept), Some(place)) = (&accept, state.reserve()) else { continue };
                if let Ok(local) = bridge(stream, place, false, &state) {
                    let accept = accept.clone();
                    let _ = thread::Builder::new().name("mux-stream".into()).spawn(move || accept(local));
                }
            }
            Poll::Ready(Some(Err(_)) | None) => return Poll::Ready(()),
            Poll::Pending => return Poll::Pending,
        }
    })
    .await;
    // Dropping the connection ends every stream, and the waiting opens fail.
    drop(connection);
    state.end();
}

/// Gives a blocking end for one yamux stream, and copies the other end to it until both directions
/// ended or the session did. It runs on the runtime of the links. The two directions end apart: a
/// side that answers and closes without reading the rest, as a refused proxy request does, still
/// gets its answer through. A stream that this side opened is announced at once: yamux sends its
/// first flag with its first frame, and a stream closed before it sent anything would never reach
/// the other side.
fn bridge(stream: yamux::Stream, place: Place, announce: bool, state: &Arc<State>) -> std::io::Result<Duplex> {
    use std::{future::Future, task::Poll};
    use tokio::io::AsyncWriteExt;
    use tokio_util::compat::FuturesAsyncReadCompatExt;
    let (ours, theirs) = UnixStream::pair()?;
    ours.set_nonblocking(true)?;
    let ours = tokio::net::UnixStream::from_std(ours)?;
    let over = state.over.clone();
    tokio::spawn(async move {
        let _place = place;
        let mut stream = stream.compat();
        if announce && stream.write(&[]).await.is_err() {
            return;
        }
        let (mut local_in, mut local_out) = ours.into_split();
        let (mut remote_in, mut remote_out) = tokio::io::split(stream);
        let outgoing = async {
            let _ = tokio::io::copy(&mut local_in, &mut remote_out).await;
            let _ = remote_out.shutdown().await;
        };
        let incoming = async {
            let _ = tokio::io::copy(&mut remote_in, &mut local_out).await;
            let _ = local_out.shutdown().await;
        };
        let ended = over.cancelled();
        tokio::pin!(outgoing, incoming, ended);
        let (mut sent, mut received) = (false, false);
        std::future::poll_fn(|cx| {
            sent = sent || outgoing.as_mut().poll(cx).is_ready();
            received = received || incoming.as_mut().poll(cx).is_ready();
            if (sent && received) || ended.as_mut().poll(cx).is_ready() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    });
    Ok(Duplex::new(theirs))
}

/// One socket for the pipes of a program, such as ssh: what it prints comes out of the socket, and
/// what goes in reaches its input. Two threads copy. When the socket ends, the input of the program
/// closes.
pub fn join_pipes(reader: Box<dyn Read + Send>, writer: Box<dyn Write + Send>) -> std::io::Result<UnixStream> {
    let (ours, theirs) = UnixStream::pair()?;
    // The link may end the socket with a half close, so the copy out reads through `Duplex`.
    let (mut into, mut out) = (ours.try_clone()?, Duplex::new(ours));
    thread::Builder::new().name("mux-pipe-in".into()).spawn(move || {
        let mut reader = reader;
        let mut chunk = vec![0u8; 32 * 1024];
        while let Ok(read) = reader.read(&mut chunk) {
            if read == 0 || into.write_all(&chunk[..read]).is_err() {
                break;
            }
        }
        let _ = into.shutdown(Shutdown::Write);
    })?;
    thread::Builder::new().name("mux-pipe-out".into()).spawn(move || {
        let mut writer = writer;
        let mut chunk = vec![0u8; 32 * 1024];
        while let Ok(read) = out.read(&mut chunk) {
            if read == 0 || writer.write_all(&chunk[..read]).and_then(|()| writer.flush()).is_err() {
                break;
            }
        }
        out.end();
    })?;
    Ok(theirs)
}

/// Ends a socket both ways. macOS refuses `shutdown(Both)` with `ENOTCONN` once the other end has
/// ended its writing, and then ends nothing, so the writing half is ended alone in that case.
pub fn end(socket: &UnixStream) {
    crate::platform::end_local(socket);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn the_app_may_hold_thousands_of_files_open_after_the_raise() {
        raise_open_files();
        let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: a pointer to a live `rlimit`.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) }, 0);
        assert!(limit.rlim_cur >= OPEN_FILES.min(limit.rlim_max), "{}", limit.rlim_cur);
    }

    /// Two links on the two ends of one socket pair: one that opens, one that echoes each stream.
    pub fn pair(accept: Accept) -> (Arc<Link>, Arc<Link>) {
        let (a, b) = UnixStream::pair().unwrap();
        (Link::start(a, None).unwrap(), Link::start(b, Some(accept)).unwrap())
    }

    pub fn echo() -> Accept {
        Arc::new(|mut stream: Duplex| {
            let mut chunk = vec![0u8; 64 * 1024];
            while let Ok(read) = stream.read(&mut chunk) {
                if read == 0 || stream.write_all(&chunk[..read]).is_err() {
                    break;
                }
            }
            let _ = stream.shutdown(Shutdown::Write);
        })
    }

    fn until(what: &str, check: impl Fn() -> bool) {
        let deadline = Instant::now() + crate::test_support::WAIT_BOUND;
        while !check() {
            assert!(Instant::now() < deadline, "timed out: {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn two_hundred_streams_at_once_each_echo_intact() {
        let (opener, server) = pair(echo());
        let opener = &opener;
        thread::scope(|scope| {
            for index in 0..200 {
                scope.spawn(move || {
                    let mut stream = opener.open().unwrap();
                    let text = format!("stream {index} ").repeat(50 + index);
                    stream.write_all(text.as_bytes()).unwrap();
                    stream.shutdown(Shutdown::Write).unwrap();
                    let mut back = String::new();
                    stream.read_to_string(&mut back).unwrap();
                    assert_eq!(back, text, "stream {index}");
                });
            }
        });
        until("all ended", || opener.streams() == 0 && server.streams() == 0);
        assert!(opener.is_up() && server.is_up());
        assert!(!opener.wait_timeout(Duration::from_millis(10)));
        thread::sleep(Duration::from_millis(50));
        assert!(opener.quiet_for() >= Duration::from_millis(50));
        let _open = opener.open().unwrap();
        assert_eq!(opener.quiet_for(), Duration::ZERO, "a link with a stream is not quiet");
    }

    #[test]
    fn a_big_transfer_does_not_stall_a_small_one() {
        // The server sends 64 MiB on the first stream, which the opener does not read yet.
        let accept: Accept = Arc::new(|mut stream: Duplex| {
            let mut first = [0u8; 1];
            if stream.read_exact(&mut first).is_err() {
                return;
            }
            if first[0] == b'B' {
                let chunk = vec![7u8; 1024 * 1024];
                for _ in 0..64 {
                    if stream.write_all(&chunk).is_err() {
                        return;
                    }
                }
            } else {
                let _ = stream.write_all(b"small");
            }
        });
        let (opener, _server) = pair(accept);
        let mut big = opener.open().unwrap();
        big.write_all(b"B").unwrap();
        thread::sleep(Duration::from_millis(200));
        let started = Instant::now();
        let mut small = opener.open().unwrap();
        small.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        small.write_all(b"s").unwrap();
        let mut answer = [0u8; 5];
        small.read_exact(&mut answer).unwrap();
        assert_eq!(&answer, b"small");
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
        // The big one still arrives whole.
        let mut total = 0usize;
        let mut chunk = vec![0u8; 256 * 1024];
        big.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        while total < 64 * 1024 * 1024 {
            let read = big.read(&mut chunk).unwrap();
            assert!(read > 0);
            assert!(chunk[..read].iter().all(|byte| *byte == 7));
            total += read;
        }
    }

    #[test]
    fn closing_a_link_ends_every_stream_in_it_on_both_sides() {
        let (opener, server) = pair(echo());
        let mut streams: Vec<Duplex> = (0..5).map(|_| opener.open().unwrap()).collect();
        for stream in &mut streams {
            stream.write_all(b"x").unwrap();
            let mut back = [0u8; 1];
            stream.read_exact(&mut back).unwrap();
        }
        until("five", || server.streams() == 5);
        opener.close();
        for stream in &mut streams {
            // macOS refuses a timeout on a socket whose other end is gone already.
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut rest = Vec::new();
            assert!(stream.read_to_end(&mut rest).map_or(true, |_| rest.is_empty()));
        }
        server.wait();
        opener.wait();
        assert!(!opener.is_up() && !server.is_up());
        until("given back", || opener.streams() == 0 && server.streams() == 0);
        assert_eq!(opener.open().err(), Some("linkDown"));
        assert!(opener.wait_timeout(Duration::ZERO));
    }

    #[test]
    fn the_opener_refuses_past_its_bound_and_takes_one_after_a_stream_ends() {
        let (opener, _server) = pair(echo());
        // Each stream speaks once, as a real one does when the hub answers its status line. yamux holds
        // back new streams while 256 wait for the first word of the other side.
        let mut open: Vec<Duplex> = (0..MAX_STREAMS)
            .map(|_| {
                let mut stream = opener.open().unwrap();
                stream.write_all(b"a").unwrap();
                let mut back = [0u8; 1];
                stream.read_exact(&mut back).unwrap();
                stream
            })
            .collect();
        assert_eq!(opener.open().err(), Some("streamsFull"));
        drop(open.pop());
        until("a place freed", || opener.streams() < MAX_STREAMS);
        let mut next = opener.open().unwrap();
        next.write_all(b"ok").unwrap();
        let mut back = [0u8; 2];
        next.read_exact(&mut back).unwrap();
        assert_eq!(&back, b"ok");
    }

    #[test]
    fn closing_one_stream_whose_answer_ended_gives_its_place_back_on_both_sides() {
        // The server answers and closes without reading the rest, as a refused proxy request does.
        let accept: Accept = Arc::new(|mut stream: Duplex| {
            let mut head = [0u8; 4];
            let _ = stream.read_exact(&mut head);
            let _ = stream.write_all(b"403");
        });
        let (opener, server) = pair(accept);
        for _ in 0..20 {
            let mut stream = opener.open().unwrap();
            stream.write_all(b"HEAD and a body that nobody reads").unwrap();
            let mut answer = Vec::new();
            stream.read_to_end(&mut answer).unwrap();
            assert_eq!(answer, b"403", "the answer got through");
            // Closed while still held, as `StreamEnd::close` does.
            stream.end();
            until("given back", || opener.streams() == 0 && server.streams() == 0);
        }
    }

    #[test]
    fn a_side_that_only_opens_refuses_what_the_other_side_opens() {
        let (a, b) = UnixStream::pair().unwrap();
        let both_open = Link::start(a, None).unwrap();
        let _other = Link::start(b, None).unwrap();
        let mut stream = both_open.open().unwrap();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.write_all(b"x");
        let mut rest = Vec::new();
        assert!(stream.read_to_end(&mut rest).map_or(true, |_| rest.is_empty()));
    }

    #[test]
    fn a_link_over_pipes_works_and_ends_with_them() {
        let (a, b) = UnixStream::pair().unwrap();
        let joined = join_pipes(Box::new(a.try_clone().unwrap()), Box::new(a)).unwrap();
        let opener = Link::start(joined, None).unwrap();
        let server = Link::start(b, Some(echo())).unwrap();
        let mut stream = opener.open().unwrap();
        stream.write_all(b"through pipes").unwrap();
        stream.shutdown(Shutdown::Write).unwrap();
        let mut back = String::new();
        stream.read_to_string(&mut back).unwrap();
        assert_eq!(back, "through pipes");
        server.close();
        opener.wait();
    }
}
