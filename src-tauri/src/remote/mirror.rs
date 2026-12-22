//! Using one application of a device in a window of another.
//!
//! The device that controls (the hub) opens one stream on the link `mux:app` of a device it controls for each
//! application (`super::stream::Service::UseApplication`). The device checks Use applications at the link and on
//! every stream, then speaks this protocol on the stream:
//!
//! 1. The controller writes one line, at most `MAX_HEADER` bytes: `{"bundle":"<id>","width":<n>,"height":<n>}`.
//!    The bundle id is only a name: the device takes the application from its own scanned list (`apps`), never a
//!    path from the wire, and the size is checked as any display is (`MirrorSize::valid`).
//! 2. The device starts the program of its platform that shares the application (`platform::AppMirror::share`),
//!    waits until it gives its first byte or ends, and answers one line: `ok`, or a code (`appMirrorUnsupported`,
//!    `appMirrorNotAllowed`, `appMirrorFailed`, `appNotFound`). The program checks the permissions before it
//!    writes anything, so a refusal always comes before the first byte.
//! 3. After `ok` the two directions are copied raw between the stream and the pipes of the program on each end:
//!    the pictures one way, the pointer and keys the other. The core never reads either. The one exception is the
//!    copy into the viewer on the controller, which writes whole frames, so that `Live::front` can slip its own
//!    frame between two of them and never inside one.
//!
//! Everything ends together: the stream, and the program at each end. The viewer ending (the person closed its
//! window) ends the stream, the stream ending ends both programs, and the device ending the link (the capability
//! went, the device was removed, the app quits) ends the stream. No program is left running.

use crate::{
    platform::{AppMirror, Code, MirrorProcess, MirrorSession, MirrorSize, MirrorWords, MIRROR_FAILED, MIRROR_NEEDS_SHELL, MIRROR_NOT_ALLOWED, MIRROR_UNSUPPORTED},
    providers::DeviceStream,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::{Read, Write},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};

/// The Tauri event that says the list of live mirrors changed.
pub const CHANGED_EVENT: &str = "app-mirrors-changed";
/// The device has no such application in its list.
pub const APP_NOT_FOUND: Code = "appNotFound";

/// The longest request line.
pub const MAX_HEADER: usize = 512;
/// The longest status or answer line.
const MAX_LINE: usize = 256;
/// The most a frame of the program may carry (`maxFrame` in `native/mirror/Wire.swift`).
const MAX_FRAME: usize = 8 << 20;
/// How long the controller has to send its request line.
const HEADER_WAIT: Duration = Duration::from_secs(10);
/// How long the device waits for the program to give a first byte or end: the application may need to open first.
pub const READY_WAIT: Duration = Duration::from_secs(40);
/// How long the controller waits for the status of the link, then for the answer (which includes the device's wait).
const STATUS_WAIT: Duration = Duration::from_secs(20);
const ANSWER_WAIT: Duration = Duration::from_secs(50);
/// The frame that asks the viewer to bring its window forward: kind 7, no payload (`native/mirror/Wire.swift`).
const FRONT: [u8; 5] = [7, 0, 0, 0, 0];
/// The frame that tells a live viewer its new auto-close limit in minutes: kind 13, 2-byte BE u16 (`native/mirror/Wire.swift`).
fn close_after_frame(minutes: u32) -> [u8; 7] {
    let clamped = u16::try_from(minutes).unwrap_or(u16::MAX).to_be_bytes();
    [13, 0, 0, 0, 2, clamped[0], clamped[1]]
}

/// What a refusal of the link or the stream can say. Another word becomes `streamFailed`.
const REFUSALS: [Code; 9] = [
    "useApplicationsNotAllowed",
    "notPermitted",
    "busy",
    "streamInvalid",
    "streamCaller",
    "remoteUnavailable",
    "badHello",
    "streamsFull",
    MIRROR_UNSUPPORTED,
];
/// What the answer line may carry besides `ok`.
const ANSWERS: [Code; 7] = [
    MIRROR_UNSUPPORTED,
    MIRROR_NOT_ALLOWED,
    MIRROR_FAILED,
    APP_NOT_FOUND,
    MIRROR_NEEDS_SHELL,
    super::app_route::APP_ROUTE_OFF,
    super::app_route::APP_ROUTE_FAILED,
];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    bundle: String,
    width: u32,
    height: u32,
}

/// The request line of the controller, with its newline.
pub fn header_line(bundle_id: &str, size: MirrorSize) -> Vec<u8> {
    let header = Header { bundle: bundle_id.to_owned(), width: size.width, height: size.height };
    let mut line = serde_json::to_vec(&header).unwrap_or_default();
    line.push(b'\n');
    line
}

/// Reads a request line (without its newline): a plain bundle id and a size that a display can have.
pub fn parse_header(line: &[u8]) -> Result<(String, MirrorSize), Code> {
    if line.len() > MAX_HEADER {
        return Err(MIRROR_FAILED);
    }
    let header: Header = serde_json::from_slice(line).map_err(|_| MIRROR_FAILED)?;
    let size = MirrorSize { width: header.width, height: header.height };
    if !crate::platform::valid_bundle_id(&header.bundle) || !size.valid() {
        return Err(MIRROR_FAILED);
    }
    Ok((header.bundle, size))
}

/// The answer line of the device, with its newline.
pub fn answer_line(result: Result<(), Code>) -> Vec<u8> {
    format!("{}\n", result.err().unwrap_or("ok")).into_bytes()
}

/// Reads the answer line (without its newline): `ok`, or one of the codes above.
pub fn parse_answer(line: &[u8]) -> Result<(), Code> {
    if line == b"ok" {
        return Ok(());
    }
    Err(ANSWERS.into_iter().find(|code| code.as_bytes() == line).unwrap_or(MIRROR_FAILED))
}

/// Reads the status line that every stream on a link starts with: `{"ok":"stream"}`, or the refusal.
fn parse_status(line: &[u8]) -> Result<(), Code> {
    let value: serde_json::Value = serde_json::from_slice(line).map_err(|_| "streamFailed")?;
    if value.get("ok").and_then(|ok| ok.as_str()) == Some("stream") {
        return Ok(());
    }
    let code = value.get("error").and_then(|code| code.as_str()).unwrap_or_default();
    Err(REFUSALS.into_iter().find(|known| *known == code).unwrap_or("streamFailed"))
}

/// Reads up to the next newline, one byte at a time so nothing after it is taken, and gives the line without it.
/// `None` when the stream ended, failed, or the line is longer than `max`.
fn read_line(reader: &mut dyn Read, max: usize) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match reader.read(&mut byte) {
            Ok(1) if byte[0] == b'\n' => return Some(line),
            Ok(1) if line.len() < max => line.push(byte[0]),
            _ => return None,
        }
    }
}

/// Runs `work`, and `cancel` when it takes longer than `wait`, so a read that nothing answers is cut.
fn within<R>(wait: Duration, cancel: impl FnOnce() + Send + 'static, work: impl FnOnce() -> R) -> R {
    let (done, waiting) = mpsc::channel::<()>();
    let _ = thread::Builder::new().name("app-mirror-wait".into()).spawn(move || {
        if waiting.recv_timeout(wait) == Err(mpsc::RecvTimeoutError::Timeout) {
            cancel();
        }
    });
    let result = work();
    let _ = done.send(());
    result
}

/// What ends one mirror: the stream (through `side`) and the program behind it. Ending twice does nothing more.
pub struct Ends {
    side: Box<dyn Fn() + Send + Sync>,
    process: Mutex<Box<dyn MirrorProcess>>,
}

impl Ends {
    pub fn new(side: Box<dyn Fn() + Send + Sync>, process: Box<dyn MirrorProcess>) -> Arc<Self> {
        Arc::new(Self { side, process: Mutex::new(process) })
    }

    /// How the program ended, once it has (`code 0`, `signal 15`).
    pub fn exit(&self) -> Option<String> {
        self.process.lock().ok().and_then(|process| process.exit())
    }

    pub fn end(&self) {
        (self.side)();
        if let Ok(mut process) = self.process.lock() {
            process.end();
        }
    }
}

type Input = Arc<Mutex<Box<dyn Write + Send>>>;

/// The pieces of one mirror that `run` copies between.
pub struct Splice {
    /// What the other device sends, and where what the program gives goes.
    pub from_side: Box<dyn Read + Send>,
    pub to_side: Box<dyn Write + Send>,
    /// The pipes of the program: what it takes (shared, so a frame is never written inside another), and what it gives.
    pub input: Input,
    pub output: Box<dyn Read + Send>,
    pub ends: Arc<Ends>,
    /// Bytes for `to_side` before the program's first, such as the answer line.
    pub prefix: Vec<u8>,
    /// Write what comes from the side to the program as whole frames (the viewer), not as it comes.
    pub whole_frames: bool,
}

fn write_all(writer: &mut dyn Write, bytes: &[u8]) -> bool {
    writer.write_all(bytes).and_then(|()| writer.flush()).is_ok()
}

/// Copies what arrives to the program as it comes.
fn copy_raw(from: &mut dyn Read, to: &Mutex<Box<dyn Write + Send>>) {
    let mut chunk = vec![0u8; 32 * 1024];
    while let Ok(read) = from.read(&mut chunk) {
        let Ok(mut writer) = to.lock() else { return };
        if read == 0 || !write_all(&mut **writer, &chunk[..read]) {
            return;
        }
    }
}

/// Copies what arrives to the program one frame at a time (`[kind u8][length u32 BE][payload]`), each written
/// whole while the writer is held. A length over the bound ends it.
fn copy_frames(from: &mut dyn Read, to: &Mutex<Box<dyn Write + Send>>) {
    let (mut head, mut frame) = ([0u8; 5], Vec::new());
    loop {
        if from.read_exact(&mut head).is_err() {
            return;
        }
        let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        if length > MAX_FRAME {
            return;
        }
        frame.clear();
        frame.extend_from_slice(&head);
        frame.resize(5 + length, 0);
        if from.read_exact(&mut frame[5..]).is_err() {
            return;
        }
        let Ok(mut writer) = to.lock() else { return };
        if !write_all(&mut **writer, &frame) {
            return;
        }
    }
}

/// Copies a mirror both ways until one end stops, then ends both and waits for the copy back. It runs on the
/// thread that calls it.
pub fn run(parts: Splice) {
    let Splice { mut from_side, mut to_side, input, mut output, ends, prefix, whole_frames } = parts;
    let toward_program = {
        let ends = ends.clone();
        thread::Builder::new().name("app-mirror-in".into()).spawn(move || {
            if whole_frames {
                copy_frames(&mut *from_side, &input);
            } else {
                copy_raw(&mut *from_side, &input);
            }
            ends.end();
        })
    };
    let mut open = prefix.is_empty() || write_all(&mut *to_side, &prefix);
    let mut chunk = vec![0u8; 32 * 1024];
    while open {
        match output.read(&mut chunk) {
            Ok(read) if read > 0 => open = write_all(&mut *to_side, &chunk[..read]),
            _ => break,
        }
    }
    ends.end();
    if let Ok(thread) = toward_program {
        let _ = thread.join();
    }
}

/// A program that shared its application and gave its first bytes.
struct Ready {
    session: MirrorSession,
    first: Vec<u8>,
}

/// Waits until the program gives its first bytes or ends, for at most `wait`. A program that ends says why by its
/// exit code. One that gives nothing in time is ended.
fn ready(session: MirrorSession, wait: Duration) -> Result<Ready, Code> {
    let MirrorSession { input, output, mut process } = session;
    let (first, waiting) = mpsc::channel();
    let reading = thread::Builder::new().name("app-mirror-first".into()).spawn(move || {
        let mut output = output;
        let mut chunk = vec![0u8; 32 * 1024];
        let read = output.read(&mut chunk).unwrap_or(0);
        chunk.truncate(read);
        let _ = first.send((output, chunk));
    });
    if reading.is_err() {
        process.end();
        return Err(MIRROR_FAILED);
    }
    match waiting.recv_timeout(wait) {
        Ok((output, first)) if !first.is_empty() => Ok(Ready { session: MirrorSession { input, output, process }, first }),
        // It ended before it gave anything: its exit code says why, and a clean end is still no mirror.
        Ok(_) => process.wait().and(Err(MIRROR_FAILED)),
        // Ending it ends the read that waits, so the thread of the read goes too.
        Err(_) => {
            process.end();
            Err(MIRROR_FAILED)
        }
    }
}

/// Where the scan of this device found an application, or why this device does not share it.
pub type Find<'a> = &'a dyn Fn(&str) -> Result<std::path::PathBuf, Code>;

/// Serves one stream of a device that uses an application here, after the status line of the link. `find` gives
/// where the scan of this device found the application, or the refusal. `started` hears the application once it is
/// shared, before the first picture goes. The stream is ended when it returns.
pub fn serve(stream: crate::platform::Duplex, mirror: &dyn AppMirror, find: Find, started: &dyn Fn(&str)) -> Option<String> {
    serve_within(stream, mirror, find, started, READY_WAIT)
}

/// Gives how the program ended, once it has, for the log.
fn serve_within(stream: crate::platform::Duplex, mirror: &dyn AppMirror, find: Find, started: &dyn Fn(&str), wait: Duration) -> Option<String> {
    let _ = stream.set_read_timeout(Some(HEADER_WAIT));
    let line = read_line(&mut &stream, MAX_HEADER);
    let _ = stream.set_read_timeout(None);
    let prepared = line.ok_or(MIRROR_FAILED).and_then(|line| parse_header(&line)).and_then(|(bundle, size)| {
        let path = find(&bundle)?;
        let ready = ready(mirror.share(&bundle, &path, size)?, wait)?;
        started(&bundle);
        Ok(ready)
    });
    let (Ok(from_side), Ok(to_side), Ok(closing)) = (stream.try_clone(), stream.try_clone(), stream.try_clone()) else {
        stream.end();
        return None;
    };
    let Ready { session, first } = match prepared {
        Ok(ready) => ready,
        Err(code) => {
            let mut writer = &stream;
            let _ = writer.write_all(&answer_line(Err(code)));
            stream.end();
            return None;
        }
    };
    let MirrorSession { input, output, process } = session;
    let mut prefix = answer_line(Ok(()));
    prefix.extend_from_slice(&first);
    let ends = Ends::new(Box::new(move || closing.end()), process);
    run(Splice {
        from_side: Box::new(from_side),
        to_side: Box::new(to_side),
        input: Arc::new(Mutex::new(input)),
        output,
        ends: ends.clone(),
        prefix,
        whole_frames: false,
    });
    ends.exit()
}

/// Whether this device shares an application that its scan found at `path`. One that runs commands (a terminal)
/// is the shell: it is shared only while the person here keeps the shell on for that device. Its place is marked
/// before the grant is read, so a grant that ends meanwhile still ends it.
pub fn admit(path: Option<std::path::PathBuf>, runs_commands: bool, slot: &Slot, shell: impl FnOnce() -> bool) -> Result<std::path::PathBuf, Code> {
    let path = path.ok_or(APP_NOT_FOUND)?;
    if runs_commands {
        slot.runs_commands();
        if !shell() {
            return Err(MIRROR_NEEDS_SHELL);
        }
    }
    Ok(path)
}

/// The applications of one device that are shown at once, so a device cannot start more programs here than this.
#[derive(Default)]
pub struct Served(Mutex<HashMap<String, Shown>>);

/// Ends one served application, from any thread.
type Closer = Arc<dyn Fn() + Send + Sync>;

/// What one device is shown: how many applications, and the way to end each one that runs commands (a terminal).
#[derive(Default)]
struct Shown {
    all: usize,
    commands: Vec<(u64, Closer)>,
}

/// One place in `Served`, given back when it drops.
pub struct Slot {
    served: Arc<Served>,
    peer: String,
    id: u64,
    closer: Mutex<Option<Closer>>,
    commands: std::sync::atomic::AtomicBool,
}

impl Slot {
    /// How this place's application is ended, given before it is shared.
    pub fn closes(&self, close: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut closer) = self.closer.lock() {
            *closer = Some(Arc::new(close));
        }
    }

    /// This place shows an application that runs commands, so it ends with the shell grant of its device
    /// (`Served::end_commands`), and only it.
    pub fn runs_commands(&self) {
        if !self.commands.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let closer = self.closer.lock().ok().and_then(|closer| closer.clone()).unwrap_or_else(|| Arc::new(|| {}));
            if let Ok(mut counts) = self.served.0.lock() {
                counts.entry(self.peer.clone()).or_default().commands.push((self.id, closer));
            }
        }
    }
}

impl Served {
    /// How many applications of this device are shown now, over every device.
    pub fn total(&self) -> usize {
        self.0.lock().map(|counts| counts.values().map(|shown| shown.all).sum()).unwrap_or_default()
    }

    /// Whether `peer` is shown an application that runs commands now.
    #[cfg(test)]
    pub fn commands(&self, peer: &str) -> bool {
        self.0.lock().is_ok_and(|counts| counts.get(peer).is_some_and(|shown| !shown.commands.is_empty()))
    }

    /// Ends the applications of `peer` that run commands, and leaves its other ones. Each one gives its place
    /// back when its stream has ended.
    pub fn end_commands(&self, peer: &str) {
        let closers: Vec<Closer> =
            self.0.lock().map(|counts| counts.get(peer).map(|shown| shown.commands.iter().map(|(_, close)| close.clone()).collect()).unwrap_or_default()).unwrap_or_default();
        for close in closers {
            close();
        }
    }

    /// A place for `peer`, or `busy` when it already shows `max`.
    pub fn take(served: &Arc<Self>, peer: &str, max: usize) -> Result<Slot, Code> {
        let mut counts = served.0.lock().map_err(|_| "busy")?;
        let shown = counts.entry(peer.to_owned()).or_default();
        if shown.all >= max {
            return Err("busy");
        }
        shown.all += 1;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(Slot { served: served.clone(), peer: peer.to_owned(), id, closer: Mutex::default(), commands: false.into() })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Ok(mut counts) = self.served.0.lock() {
            if let Some(shown) = counts.get_mut(&self.peer) {
                shown.all = shown.all.saturating_sub(1);
                shown.commands.retain(|(id, _)| *id != self.id);
                if shown.all == 0 {
                    counts.remove(&self.peer);
                }
            }
        }
    }
}

/// A mirror that this device shows now: the application of a device it controls.
pub struct Live {
    pub device: String,
    pub bundle: String,
    input: Input,
    ends: Arc<Ends>,
}

impl Live {
    /// Asks the window to come forward. It is written between two frames, never inside one. False when the
    /// window cannot be reached any more.
    pub fn front(&self) -> bool {
        self.input.lock().is_ok_and(|mut writer| write_all(&mut **writer, &FRONT))
    }

    /// Tells the live viewer the updated idle auto-close minutes (`0` = never).
    pub fn set_close_after(&self, minutes: u32) -> bool {
        let frame = close_after_frame(minutes);
        self.input.lock().is_ok_and(|mut writer| write_all(&mut **writer, &frame))
    }

    /// Ends the window, the stream and the program of the other device behind it.
    pub fn end(&self) {
        self.ends.end();
    }
}

/// A mirror that connected: what lists and ends it, and what `run` copies.
pub struct Connected {
    pub live: Arc<Live>,
    pub splice: Splice,
}

/// Asks the device for `bundle` on a new stream and, when it answers `ok`, starts the window with `title`.
/// It waits for the device (up to its own wait for the application to open), so call it off the main thread.
pub fn connect(stream: DeviceStream, device: &str, bundle: &str, title: &str, words: MirrorWords, mirror: &dyn AppMirror) -> Result<Connected, Code> {
    let DeviceStream { mut reader, mut writer, end } = stream;
    let canceller = || {
        let end = end.clone();
        move || end.close()
    };
    let refused = |code: Code| {
        end.close();
        code
    };
    let status = within(STATUS_WAIT, canceller(), || read_line(&mut *reader, MAX_LINE));
    parse_status(&status.ok_or_else(|| refused("streamFailed"))?).map_err(refused)?;
    if !write_all(&mut *writer, &header_line(bundle, MirrorSize::DEFAULT)) {
        return Err(refused("streamFailed"));
    }
    let answer = within(ANSWER_WAIT, canceller(), || read_line(&mut *reader, MAX_LINE));
    parse_answer(&answer.ok_or_else(|| refused(MIRROR_FAILED))?).map_err(refused)?;
    let MirrorSession { input, output, process } = mirror.show(title, words).map_err(refused)?;
    let input: Input = Arc::new(Mutex::new(input));
    let closing = end.clone();
    let ends = Ends::new(Box::new(move || closing.close()), process);
    let live = Arc::new(Live { device: device.to_owned(), bundle: bundle.to_owned(), input: input.clone(), ends: ends.clone() });
    Ok(Connected { live, splice: Splice { from_side: reader, to_side: writer, input, output, ends, prefix: Vec::new(), whole_frames: true } })
}

/// The mirrors that this device shows, by device and application, and the ones it is opening.
#[derive(Default)]
pub struct Mirrors {
    live: Mutex<HashMap<(String, String), Arc<Live>>>,
    opening: Mutex<HashSet<(String, String)>>,
    close_after: std::sync::atomic::AtomicU32,
}

/// The right to open one mirror, which nobody else has for the same device and application until it drops.
pub struct Opening<'a> {
    mirrors: &'a Mirrors,
    key: (String, String),
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        if let Ok(mut opening) = self.mirrors.opening.lock() {
            opening.remove(&self.key);
        }
    }
}

impl Mirrors {
    pub fn get(&self, device: &str, bundle: &str) -> Option<Arc<Live>> {
        self.live.lock().ok()?.get(&(device.to_owned(), bundle.to_owned())).cloned()
    }

    /// The right to open it, or `busy` when it is being opened already.
    pub fn opening(&self, device: &str, bundle: &str) -> Result<Opening<'_>, Code> {
        let key = (device.to_owned(), bundle.to_owned());
        if !self.opening.lock().map_err(|_| "busy")?.insert(key.clone()) {
            return Err("busy");
        }
        Ok(Opening { mirrors: self, key })
    }

    /// Inserts `live` and pushes the current `close_after` if it changed while `live` was connecting.
    pub fn insert(&self, live: Arc<Live>, opened_minutes: u32) {
        let latest = {
            let Ok(mut map) = self.live.lock() else { return };
            map.insert((live.device.clone(), live.bundle.clone()), live.clone());
            self.close_after.load(std::sync::atomic::Ordering::SeqCst)
        };
        if latest != opened_minutes {
            let _ = live.set_close_after(latest);
        }
    }

    /// Takes `live` out of the list, if it is still the one listed. True when it was.
    pub fn remove(&self, live: &Arc<Live>) -> bool {
        let Ok(mut map) = self.live.lock() else { return false };
        let key = (live.device.clone(), live.bundle.clone());
        if map.get(&key).is_some_and(|listed| Arc::ptr_eq(listed, live)) {
            map.remove(&key);
            return true;
        }
        false
    }

    /// How many mirrors this device shows now.
    pub fn len(&self) -> usize {
        self.live.lock().map(|map| map.len()).unwrap_or_default()
    }

    /// The device and application of each mirror, in a stable order.
    pub fn list(&self) -> Vec<(String, String)> {
        let mut list: Vec<_> = self.live.lock().map(|map| map.keys().cloned().collect()).unwrap_or_default();
        list.sort();
        list
    }

    /// Records `minutes` (`0` = never) and updates every live mirror viewer on this device.
    pub fn set_close_after(&self, minutes: u32) {
        self.close_after.store(minutes, std::sync::atomic::Ordering::SeqCst);
        let active: Vec<Arc<Live>> = self.live.lock().map(|map| map.values().cloned().collect()).unwrap_or_default();
        for live in active {
            let _ = live.set_close_after(minutes);
        }
    }

    /// Ends one mirror, and gives it back if it was there.
    pub fn end(&self, device: &str, bundle: &str) -> bool {
        let found = self.live.lock().ok().and_then(|mut map| map.remove(&(device.to_owned(), bundle.to_owned())));
        found.map(|live| live.end()).is_some()
    }

    /// Ends every mirror of a device, or every mirror when none is named.
    pub fn end_all(&self, device: Option<&str>) {
        let gone: Vec<Arc<Live>> = self
            .live
            .lock()
            .map(|mut map| {
                let keys: Vec<_> = map.keys().filter(|(owner, _)| device.is_none_or(|device| owner == device)).cloned().collect();
                keys.iter().filter_map(|key| map.remove(key)).collect()
            })
            .unwrap_or_default();
        for live in gone {
            live.end();
        }
    }
}

/// A mirror with no stream and no program, for the tests of what counts mirrors.
#[cfg(test)]
pub fn idle_live(device: &str, bundle: &str) -> Arc<Live> {
    struct Nothing;
    impl MirrorProcess for Nothing {
        fn end(&mut self) {}

        fn wait(&mut self) -> Result<(), Code> {
            Ok(())
        }
    }
    let input: Input = Arc::new(Mutex::new(Box::new(std::io::sink())));
    Arc::new(Live { device: device.to_owned(), bundle: bundle.to_owned(), input, ends: Ends::new(Box::new(|| {}), Box::new(Nothing)) })
}

#[cfg(test)]
mod tests {
    use crate::platform::LocalStream;
    use super::*;
    use crate::{
        platform::{fake, Duplex},
        providers::StreamEnd,
        test_support::WAIT_BOUND,
    };
    use std::{io::Cursor, time::Instant};

    const BUNDLE: &str = "com.apple.TextEdit";

    fn fake_mirror() -> Arc<fake::AppMirror> {
        Arc::new(fake::AppMirror::default())
    }

    /// Waits until `done` holds, and fails with `what` when it never does.
    fn wait_for(what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < WAIT_BOUND, "never came: {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Reads the answer line and then everything up to the end.
    fn read_all(stream: &mut LocalStream) -> Vec<u8> {
        let mut bytes = Vec::new();
        let _ = stream.read_to_end(&mut bytes);
        bytes
    }

    #[test]
    fn the_request_line_names_a_plain_bundle_id_and_a_size_a_display_can_have() {
        let line = header_line(BUNDLE, MirrorSize { width: 1440, height: 900 });
        assert_eq!(line, b"{\"bundle\":\"com.apple.TextEdit\",\"width\":1440,\"height\":900}\n");
        let bare = &line[..line.len() - 1];
        assert_eq!(parse_header(bare), Ok((BUNDLE.to_owned(), MirrorSize { width: 1440, height: 900 })));
        for bad in [
            &b"junk"[..],
            br#"{"bundle":"com.a","width":1440}"#,
            br#"{"bundle":"com.a","width":1440,"height":900,"path":"/x"}"#,
            br#"{"bundle":"../x","width":1440,"height":900}"#,
            br#"{"bundle":"--bundle","width":1440,"height":900}"#,
            br#"{"bundle":"com.a b","width":1440,"height":900}"#,
            br#"{"bundle":"com.a","width":10,"height":900}"#,
            br#"{"bundle":"com.a","width":1440,"height":99999}"#,
            br#"{"bundle":"com.a","width":-1,"height":900}"#,
            br#"{"bundle":"com.a","width":"1440","height":900}"#,
        ] {
            assert_eq!(parse_header(bad), Err(MIRROR_FAILED), "{}", String::from_utf8_lossy(bad));
        }
        assert_eq!(parse_header(&vec![b' '; MAX_HEADER + 1]), Err(MIRROR_FAILED));
    }

    #[test]
    fn the_answer_is_ok_or_one_known_code() {
        assert_eq!(answer_line(Ok(())), b"ok\n");
        assert_eq!(answer_line(Err(MIRROR_NOT_ALLOWED)), b"appMirrorNotAllowed\n");
        assert_eq!(parse_answer(b"ok"), Ok(()));
        for code in ANSWERS {
            assert_eq!(parse_answer(code.as_bytes()), Err(code));
        }
        for unknown in [&b""[..], b"OK", b"ok ", b"nope", b"appMirrorFailed\n", b"<b>x</b>"] {
            assert_eq!(parse_answer(unknown), Err(MIRROR_FAILED));
        }
    }

    #[test]
    fn a_refusal_of_the_link_keeps_only_a_known_word() {
        assert_eq!(parse_status(br#"{"ok":"stream"}"#), Ok(()));
        assert_eq!(parse_status(br#"{"error":"useApplicationsNotAllowed"}"#), Err("useApplicationsNotAllowed"));
        assert_eq!(parse_status(br#"{"error":"busy","x":"y"}"#), Err("busy"));
        assert_eq!(parse_status(br#"{"error":"<b>"}"#), Err("streamFailed"));
        assert_eq!(parse_status(br#"{"ok":"shell"}"#), Err("streamFailed"));
        assert_eq!(parse_status(b"junk"), Err("streamFailed"));
    }

    #[test]
    fn a_line_is_read_exactly_and_never_past_its_newline() {
        let mut input = Cursor::new(b"abc\ndef".to_vec());
        assert_eq!(read_line(&mut input, 8), Some(b"abc".to_vec()));
        let mut rest = Vec::new();
        input.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, b"def");
        assert_eq!(read_line(&mut Cursor::new(b"no end".to_vec()), 8), None);
        assert_eq!(read_line(&mut Cursor::new(b"123456789\n".to_vec()), 8), None);
        assert_eq!(read_line(&mut Cursor::new(b"12345678\n".to_vec()), 8), Some(b"12345678".to_vec()));
    }

    #[test]
    fn close_after_frame_encodes_kind_and_big_endian_minutes() {
        assert_eq!(close_after_frame(0), [13, 0, 0, 0, 2, 0, 0]);
        assert_eq!(close_after_frame(10), [13, 0, 0, 0, 2, 0, 10]);
        assert_eq!(close_after_frame(60), [13, 0, 0, 0, 2, 0, 60]);
    }

    #[test]
    fn mirrors_push_close_after_to_live_and_in_flight_viewers() {
        struct Recording(Arc<Mutex<Vec<u8>>>);
        impl Write for Recording {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        struct Nothing;
        impl MirrorProcess for Nothing {
            fn end(&mut self) {}
            fn wait(&mut self) -> Result<(), Code> {
                Ok(())
            }
        }
        let make_live = |device: &str, bundle: &str| {
            let written = Arc::new(Mutex::new(Vec::<u8>::new()));
            let input: Input = Arc::new(Mutex::new(Box::new(Recording(written.clone()))));
            let live = Arc::new(Live { device: device.into(), bundle: bundle.into(), input, ends: Ends::new(Box::new(|| {}), Box::new(Nothing)) });
            (live, written)
        };

        let mirrors = Mirrors::default();
        let (first, first_bytes) = make_live("d1", BUNDLE);
        mirrors.insert(first, 0);
        assert!(first_bytes.lock().unwrap().is_empty(), "matching initial value sends no extra frame");

        mirrors.set_close_after(30);
        assert_eq!(*first_bytes.lock().unwrap(), close_after_frame(30));

        // A mirror that opened with stale 0 while `set_close_after(30)` ran gets synced on insert.
        let (in_flight, in_flight_bytes) = make_live("d2", BUNDLE);
        mirrors.insert(in_flight, 0);
        assert_eq!(*in_flight_bytes.lock().unwrap(), close_after_frame(30));
    }

    #[test]
    fn a_program_that_ends_before_its_first_byte_says_why_and_one_that_stays_silent_is_ended() {
        let mirror = fake_mirror();
        let session = || platform_session(&mirror);
        // It ends with a permission code, with a clean end, and with nothing but silence.
        *mirror.exit.lock().unwrap() = Err(MIRROR_NOT_ALLOWED);
        assert_eq!(ready(session(), WAIT_BOUND).err(), Some(MIRROR_NOT_ALLOWED));
        *mirror.exit.lock().unwrap() = Ok(());
        assert_eq!(ready(session(), WAIT_BOUND).err(), Some(MIRROR_FAILED));
        *mirror.hold.lock().unwrap() = true;
        // Nothing can ever arrive here, so this wait always runs out.
        assert_eq!(ready(session(), Duration::from_millis(50)).err(), Some(MIRROR_FAILED));
        wait_for("the silent program is ended", || *mirror.ended.lock().unwrap() == 1);
        *mirror.frames.lock().unwrap() = vec![2, 0, 0, 0, 1, 9];
        *mirror.hold.lock().unwrap() = false;
        assert_eq!(ready(session(), WAIT_BOUND).map(|ready| ready.first).ok(), Some(vec![2, 0, 0, 0, 1, 9]));
    }

    fn platform_session(mirror: &Arc<fake::AppMirror>) -> MirrorSession {
        use crate::platform::AppMirror as _;
        mirror.show("x", crate::platform::MirrorWords::ENGLISH).unwrap()
    }

    /// Runs `serve` on one end of a socket pair, with `find` knowing only `BUNDLE`, and gives the other end.
    fn device_stream(mirror: &Arc<fake::AppMirror>) -> (LocalStream, thread::JoinHandle<()>) {
        let (ours, theirs) = LocalStream::pair().unwrap();
        let mirror = mirror.clone();
        let serving = thread::spawn(move || { serve(Duplex::new(theirs), &*mirror, &|bundle| (bundle == BUNDLE).then(|| "/Applications/TextEdit.app".into()).ok_or(APP_NOT_FOUND), &|_| {}); });
        (ours, serving)
    }

    #[test]
    fn the_device_answers_a_code_and_starts_nothing_for_what_it_cannot_share() {
        for (request, setup, code) in [
            (header_line(BUNDLE, MirrorSize::DEFAULT), "refuse-unsupported", MIRROR_UNSUPPORTED),
            (header_line(BUNDLE, MirrorSize::DEFAULT), "not-allowed", MIRROR_NOT_ALLOWED),
            (header_line("com.other.App", MirrorSize::DEFAULT), "", APP_NOT_FOUND),
            (b"{\"bundle\":\"../etc\",\"width\":1440,\"height\":900}\n".to_vec(), "", MIRROR_FAILED),
            (b"not json\n".to_vec(), "", MIRROR_FAILED),
            (header_line(BUNDLE, MirrorSize::DEFAULT), "exit-permission", MIRROR_NOT_ALLOWED),
            (header_line(BUNDLE, MirrorSize::DEFAULT), "exit-failed", MIRROR_FAILED),
        ] {
            let mirror = fake_mirror();
            match setup {
                "refuse-unsupported" => *mirror.refusal.lock().unwrap() = Some(MIRROR_UNSUPPORTED),
                "not-allowed" => mirror.status.lock().unwrap().accessibility = false,
                "exit-permission" => *mirror.exit.lock().unwrap() = Err(MIRROR_NOT_ALLOWED),
                "exit-failed" => *mirror.exit.lock().unwrap() = Err(MIRROR_FAILED),
                _ => {}
            }
            let (mut stream, serving) = device_stream(&mirror);
            stream.write_all(&request).unwrap();
            assert_eq!(read_all(&mut stream), format!("{code}\n").into_bytes(), "{setup}");
            serving.join().unwrap();
            // Nothing was shared that the person did not ask for, and nothing outside the list.
            assert!(mirror.shared.all().is_empty() || setup.starts_with("exit"), "{setup}");
        }
    }

    #[test]
    fn the_device_shares_only_an_application_of_its_list_and_gives_ok_before_the_first_picture() {
        let mirror = fake_mirror();
        let frames = vec![2, 0, 0, 0, 3, 1, 2, 3];
        *mirror.frames.lock().unwrap() = frames.clone();
        let (mut stream, serving) = device_stream(&mirror);
        stream.write_all(&header_line(BUNDLE, MirrorSize { width: 1600, height: 1000 })).unwrap();
        let mut expected = b"ok\n".to_vec();
        expected.extend_from_slice(&frames);
        assert_eq!(read_all(&mut stream), expected);
        serving.join().unwrap();
        assert_eq!(mirror.shared.all(), vec![(BUNDLE.to_owned(), MirrorSize { width: 1600, height: 1000 })]);
    }

    #[test]
    fn a_request_line_over_the_bound_is_refused() {
        let mirror = fake_mirror();
        let (mut stream, serving) = device_stream(&mirror);
        stream.write_all(&vec![b'a'; MAX_HEADER + 10]).unwrap();
        assert_eq!(read_all(&mut stream), b"appMirrorFailed\n");
        serving.join().unwrap();
        assert!(mirror.shared.all().is_empty());
    }

    #[test]
    fn what_arrives_goes_to_the_program_and_the_end_of_either_side_ends_everything() {
        for side_first in [false, true] {
            let mirror = fake_mirror();
            *mirror.hold.lock().unwrap() = true;
            *mirror.frames.lock().unwrap() = vec![9, 9];
            let (mut stream, serving) = device_stream(&mirror);
            stream.write_all(&header_line(BUNDLE, MirrorSize::DEFAULT)).unwrap();
            let mut got = [0u8; 5];
            stream.read_exact(&mut got).unwrap();
            assert_eq!(&got, b"ok\n\x09\x09");
            // Bytes from the other device reach the program, in the order they were sent.
            stream.write_all(&[1, 2, 3]).unwrap();
            stream.write_all(&[4, 5]).unwrap();
            wait_for("the bytes reach the program", || mirror.sent.lock().unwrap().len() == 5);
            assert_eq!(*mirror.sent.lock().unwrap(), vec![1, 2, 3, 4, 5]);
            if side_first {
                // The other device leaves: the program must be ended, and the serving ends.
                drop(stream);
            } else {
                // The device is told to end (as the link does when a capability is lost).
                stream.shutdown(std::net::Shutdown::Both).unwrap();
            }
            serving.join().unwrap();
            assert_eq!(*mirror.ended.lock().unwrap(), 1);
        }
    }

    #[test]
    fn a_frame_asking_for_the_front_is_never_written_inside_another_frame() {
        // A reader that gives bytes it is sent, and waits for more.
        struct Fed(mpsc::Receiver<Vec<u8>>, Vec<u8>);
        impl Read for Fed {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                if self.1.is_empty() {
                    match self.0.recv() {
                        Ok(more) => self.1 = more,
                        Err(_) => return Ok(0),
                    }
                }
                let count = self.1.len().min(buffer.len());
                buffer[..count].copy_from_slice(&self.1[..count]);
                self.1.drain(..count);
                Ok(count)
            }
        }
        struct Recorded(Arc<Mutex<Vec<Vec<u8>>>>);
        impl Write for Recorded {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().push(bytes.to_vec());
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let writes = Arc::new(Mutex::new(Vec::new()));
        let input: Input = Arc::new(Mutex::new(Box::new(Recorded(writes.clone()))));
        let live = Live {
            device: "d".into(),
            bundle: "b".into(),
            input: input.clone(),
            ends: Ends::new(Box::new(|| {}), Box::new(NoProcess)),
        };
        let (feed, fed) = mpsc::channel();
        let copying = thread::spawn(move || copy_frames(&mut Fed(fed, Vec::new()), &input));
        // The first frame arrives in pieces, with the front asked for in the middle of it.
        feed.send(vec![2, 0, 0, 0, 4, 1, 2]).unwrap();
        thread::sleep(Duration::from_millis(30));
        assert!(live.front());
        feed.send(vec![3, 4, 10, 0, 0, 0, 1, 7]).unwrap();
        drop(feed);
        copying.join().unwrap();
        let writes = writes.lock().unwrap();
        // Each write is one whole frame, and the front is one of them.
        assert_eq!(*writes, vec![FRONT.to_vec(), vec![2, 0, 0, 0, 4, 1, 2, 3, 4], vec![10, 0, 0, 0, 1, 7]]);
    }

    struct NoProcess;

    impl MirrorProcess for NoProcess {
        fn end(&mut self) {}

        fn wait(&mut self) -> Result<(), Code> {
            Ok(())
        }
    }

    #[test]
    fn a_frame_over_the_bound_ends_the_copy_to_the_viewer() {
        let writes = Arc::new(Mutex::new(Vec::new()));
        struct Kept(Arc<Mutex<Vec<u8>>>);
        impl Write for Kept {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let to: Mutex<Box<dyn Write + Send>> = Mutex::new(Box::new(Kept(writes.clone())));
        let too_long = [2u8, 0xff, 0xff, 0xff, 0xff, 1, 2, 3];
        copy_frames(&mut Cursor::new(too_long.to_vec()), &to);
        assert!(writes.lock().unwrap().is_empty());
    }

    #[test]
    fn a_frame_of_any_kind_is_relayed_whole_with_no_payload_or_any_payload() {
        let writes = Arc::new(Mutex::new(Vec::new()));
        struct Kept(Arc<Mutex<Vec<u8>>>);
        impl Write for Kept {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut sent = Vec::new();
        // Every kind the helper knows (1 to 12) and one that a later version may add, empty and with bytes that mean nothing.
        for kind in (1u8..=12).chain([99]) {
            for payload in [&[][..], &[0xff, 0x00, b'{'][..], &[0u8; 40][..]] {
                sent.push(kind);
                sent.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_be_bytes());
                sent.extend_from_slice(payload);
            }
        }
        let to: Mutex<Box<dyn Write + Send>> = Mutex::new(Box::new(Kept(writes.clone())));
        copy_frames(&mut Cursor::new(sent.clone()), &to);
        assert_eq!(*writes.lock().unwrap(), sent);
    }

    /// The end of a device stream made of one socket, for a controller in a test.
    struct Closing(Duplex);

    impl StreamEnd for Closing {
        fn close(&self) {
            self.0.end();
        }
    }

    fn controller_stream(socket: LocalStream) -> DeviceStream {
        let socket = Duplex::new(socket);
        DeviceStream {
            reader: Box::new(socket.try_clone().unwrap()),
            writer: Box::new(socket.try_clone().unwrap()),
            end: Arc::new(Closing(socket)),
        }
    }

    /// A device end that says the link's status line first, as the server does, then serves the stream.
    fn linked_device(mirror: &Arc<fake::AppMirror>, status: &'static str) -> (DeviceStream, thread::JoinHandle<()>) {
        let (ours, theirs) = LocalStream::pair().unwrap();
        let mirror = mirror.clone();
        let serving = thread::spawn(move || {
            (&theirs).write_all(status.as_bytes()).unwrap();
            if status.contains("\"ok\"") {
                serve(Duplex::new(theirs), &*mirror, &|bundle| (bundle == BUNDLE).then(|| "/Applications/TextEdit.app".into()).ok_or(APP_NOT_FOUND), &|_| {});
            }
        });
        (controller_stream(ours), serving)
    }

    #[test]
    fn the_controller_opens_a_window_only_after_the_device_says_ok_and_a_refusal_shows_none() {
        for (status, setup, code) in [
            ("{\"error\":\"useApplicationsNotAllowed\"}\n", "", "useApplicationsNotAllowed"),
            ("{\"ok\":\"stream\"}\n", "not-allowed", MIRROR_NOT_ALLOWED),
        ] {
            let device = fake_mirror();
            if setup == "not-allowed" {
                device.status.lock().unwrap().screen_recording = false;
            }
            let viewer = fake_mirror();
            let (stream, serving) = linked_device(&device, status);
            let refused = connect(stream, "d", BUNDLE, "TextEdit — Studio", crate::platform::MirrorWords::ENGLISH, &*viewer).err();
            assert_eq!(refused, Some(code));
            serving.join().unwrap();
            assert!(viewer.shown.all().is_empty(), "no window for a refusal");
        }
    }

    #[test]
    fn a_mirror_carries_pictures_and_input_between_two_programs_and_ends_with_either() {
        let device = fake_mirror();
        *device.hold.lock().unwrap() = true;
        let picture = vec![2, 0, 0, 0, 3, 1, 2, 3];
        *device.frames.lock().unwrap() = picture.clone();
        let viewer = fake_mirror();
        *viewer.hold.lock().unwrap() = true;
        // What the viewer sends back is a whole frame, so the copy into the device can be read raw there.
        let input_frame = vec![10, 0, 0, 0, 2, 7, 8];
        *viewer.frames.lock().unwrap() = input_frame.clone();
        let (stream, serving) = linked_device(&device, "{\"ok\":\"stream\"}\n");
        let Connected { live, splice } = connect(stream, "d", BUNDLE, "TextEdit — Studio", crate::platform::MirrorWords::ENGLISH, &*viewer).unwrap();
        assert_eq!(viewer.shown.all(), vec!["TextEdit — Studio".to_owned()]);
        let running = thread::spawn(move || run(splice));
        // The picture reaches the viewer as one whole frame, and what the viewer sends reaches the device.
        wait_for("the picture reaches the viewer", || *viewer.sent.lock().unwrap() == picture);
        wait_for("the input reaches the device", || *device.sent.lock().unwrap() == input_frame);
        // Asking for the front again writes one frame after the picture.
        assert!(live.front());
        let mut expected = picture.clone();
        expected.extend_from_slice(&FRONT);
        assert_eq!(*viewer.sent.lock().unwrap(), expected);
        assert_eq!(device.shared.all(), vec![(BUNDLE.to_owned(), MirrorSize::DEFAULT)]);
        // Ending it from here ends the stream, the device's program, and the viewer.
        live.end();
        running.join().unwrap();
        serving.join().unwrap();
        assert_eq!(*device.ended.lock().unwrap(), 1);
        assert_eq!(*viewer.ended.lock().unwrap(), 1);
    }

    #[test]
    fn the_viewer_closing_ends_the_stream_and_the_program_of_the_device() {
        let device = fake_mirror();
        *device.hold.lock().unwrap() = true;
        *device.frames.lock().unwrap() = vec![2, 0, 0, 0, 1, 5];
        // The viewer's program gives nothing and ends at once, as a closed window does.
        let viewer = fake_mirror();
        let (stream, serving) = linked_device(&device, "{\"ok\":\"stream\"}\n");
        let Connected { splice, .. } = connect(stream, "d", BUNDLE, "x", crate::platform::MirrorWords::ENGLISH, &*viewer).unwrap();
        run(splice);
        serving.join().unwrap();
        assert_eq!(*device.ended.lock().unwrap(), 1);
    }

    #[test]
    fn mirrors_are_listed_once_ended_by_device_and_never_opened_twice_at_once() {
        let mirrors = Mirrors::default();
        let (device, viewer) = (fake_mirror(), fake_mirror());
        *viewer.hold.lock().unwrap() = true;
        *device.hold.lock().unwrap() = true;
        *device.frames.lock().unwrap() = vec![2, 0, 0, 0, 1, 1];
        let live = |device_id: &str, bundle: &str| {
            let (stream, _serving) = linked_device(&device, "{\"ok\":\"stream\"}\n");
            let connected = connect(stream, device_id, bundle, "x", crate::platform::MirrorWords::ENGLISH, &*viewer);
            connected.map(|connected| connected.live)
        };
        // The fake device knows only one bundle, so two opened applications are two streams of the same one.
        let first = live("a", BUNDLE).unwrap();
        mirrors.insert(first.clone(), 0);
        assert!(Arc::ptr_eq(&mirrors.get("a", BUNDLE).unwrap(), &first));
        assert_eq!(mirrors.list(), vec![("a".to_owned(), BUNDLE.to_owned())]);
        let opening = mirrors.opening("a", BUNDLE).unwrap();
        assert_eq!(mirrors.opening("a", BUNDLE).err(), Some("busy"));
        assert!(mirrors.opening("b", BUNDLE).is_ok());
        drop(opening);
        assert!(mirrors.opening("a", BUNDLE).is_ok());
        assert!(mirrors.remove(&first) && !mirrors.remove(&first));
        mirrors.insert(first.clone(), 0);
        mirrors.end_all(Some("b"));
        assert_eq!(mirrors.list().len(), 1);
        mirrors.end_all(Some("a"));
        assert!(mirrors.list().is_empty());
        assert!(!mirrors.end("a", BUNDLE));
    }

    #[test]
    fn a_device_shows_at_most_its_limit_of_applications_and_a_place_returns_when_it_ends() {
        let served = Arc::new(Served::default());
        let slots: Vec<_> = (0..3).map(|_| Served::take(&served, "a", 3).unwrap()).collect();
        assert_eq!(Served::take(&served, "a", 3).err(), Some("busy"));
        assert!(Served::take(&served, "b", 3).is_ok());
        drop(slots);
        assert!(Served::take(&served, "a", 3).is_ok());
    }

    #[test]
    fn a_terminal_is_shared_only_with_the_shell_on_and_its_place_says_so_until_it_ends() {
        let served = Arc::new(Served::default());
        let path = || Some(std::path::PathBuf::from("/Applications/TextEdit.app"));
        let plain = Served::take(&served, "a", 4).unwrap();
        // An application that runs no commands never asks for the grant.
        assert_eq!(admit(path(), false, &plain, || unreachable!()), Ok(path().unwrap()));
        assert_eq!(admit(None, true, &plain, || true), Err(APP_NOT_FOUND));
        assert!(!served.commands("a"));
        let refused = Served::take(&served, "a", 4).unwrap();
        assert_eq!(admit(path(), true, &refused, || false), Err(MIRROR_NEEDS_SHELL));
        drop(refused);
        assert!(!served.commands("a"));
        let terminal = Served::take(&served, "a", 4).unwrap();
        assert_eq!(admit(path(), true, &terminal, || true), Ok(path().unwrap()));
        assert!(served.commands("a") && !served.commands("b"));
        // The shell ending ends the terminal, by the way it gave, and nothing else of that device.
        let closed = Arc::new(Mutex::new(Vec::new()));
        let second = Served::take(&served, "a", 4).unwrap();
        let heard = closed.clone();
        second.closes(move || heard.lock().unwrap().push("second"));
        assert_eq!(admit(path(), true, &second, || true), Ok(path().unwrap()));
        served.end_commands("b");
        assert!(closed.lock().unwrap().is_empty());
        served.end_commands("a");
        assert_eq!(*closed.lock().unwrap(), vec!["second"]);
        drop(second);
        drop(terminal);
        assert!(!served.commands("a"));
        assert_eq!(served.total(), 1);
    }

    #[test]
    fn the_device_hears_which_application_started_and_a_refused_terminal_starts_nothing() {
        for (shell, answer) in [(false, MIRROR_NEEDS_SHELL), (true, "ok")] {
            let mirror = fake_mirror();
            *mirror.frames.lock().unwrap() = vec![2, 0, 0, 0, 1, 9];
            let (mut ours, theirs) = LocalStream::pair().unwrap();
            let started = Arc::new(Mutex::new(Vec::<String>::new()));
            let (shared, heard) = (mirror.clone(), started.clone());
            let serving = thread::spawn(move || {
                let served = Arc::new(Served::default());
                let slot = Served::take(&served, "a", 4).unwrap();
                let find = |bundle: &str| admit(Some("/Applications/Terminal.app".into()), bundle == fake::TERMINAL, &slot, || shell);
                serve(Duplex::new(theirs), &*shared, &find, &|bundle| heard.lock().unwrap().push(bundle.to_owned()));
            });
            ours.write_all(&header_line(fake::TERMINAL, MirrorSize::DEFAULT)).unwrap();
            assert_eq!(read_line(&mut &ours, 64).as_deref(), Some(answer.as_bytes()));
            drop(ours);
            serving.join().unwrap();
            assert_eq!(started.lock().unwrap().len(), usize::from(shell));
            assert_eq!(mirror.shared.all().len(), usize::from(shell));
        }
    }
}
