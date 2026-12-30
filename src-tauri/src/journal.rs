//! What the app did, for a report that the person may send (`report`): the operations that failed, the changes of the
//! tools, and how each run ended. It stays on this device, and nothing here sends it.
//!
//! **What it can hold is decided by its types.** A line is a time, fixed words of this program (`&'static str`) and
//! numbers (`Detail`). There is no way to give it a `String`, so a name, a path, an address, a key or a word of a meeting
//! cannot enter, not even inside the text of an error: a failure leaves its code, its place in our source and the type of
//! the error. A text of the person can still be made to pass for a `&'static str` (`leak`, a static that keeps it), so each
//! word is written only when it is part of the program itself, in memory that never changes (`platform::in_program`). What is read
//! back goes through `lines::Line::parse`, which drops every line that is not of that shape.
//!
//! `journal.log` and `journal.old.log` live in the app's folder, 0600. Together they hold at most `MAX_AGE` and twice
//! `SEGMENT_BYTES`. Each line goes to the system at once, so what came before a crash is there after it.

mod crashes;
mod lines;
mod operation;
pub mod page;
pub mod report;

pub use crashes::{follow, note as note_crashes};
pub use operation::{begin, Operation};
pub use lines::Line;

use crate::platform;
use std::{
    any::type_name,
    collections::HashMap,
    fs::{self, File},
    io::{self, Write},
    panic::Location,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, TryLockError},
    time::{SystemTime, UNIX_EPOCH},
};

const NOW: &str = "journal.log";
const BEFORE: &str = "journal.old.log";
const SEGMENT_BYTES: u64 = 1024 * 1024;
/// No line is older than this, in milliseconds (7 days). A segment holds half of it.
pub const MAX_AGE: u64 = 7 * 24 * 60 * 60 * 1000;
/// The same line again within this time is counted, not written.
const REPEAT_MS: u64 = 60_000;
/// The same for the start of an operation: a drag or a file sends hundreds, and one that the person tries again is news.
const REPEAT_OPERATION_MS: u64 = 10_000;

/// What a line may say: a fixed word of this program, or a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Detail {
    Word(&'static str),
    Number(u64),
    /// A script of the pages. Only `page` makes one, from the list of the files inside the app.
    Script(page::Script),
}

impl From<&'static str> for Detail {
    fn from(word: &'static str) -> Self {
        Self::Word(word)
    }
}

impl From<u64> for Detail {
    fn from(number: u64) -> Self {
        Self::Number(number)
    }
}

impl From<u32> for Detail {
    fn from(number: u32) -> Self {
        Self::Number(number.into())
    }
}

type Details = [(&'static str, Detail)];

/// The two files, and what was written lately.
struct Journal {
    folder: PathBuf,
    file: File,
    bytes: u64,
    /// When the first line of the current segment was written.
    born: u64,
    /// When each line was last written, and how many times it came again since.
    recent: HashMap<Vec<(&'static str, Detail)>, (u64, u64)>,
}

impl Journal {
    fn open(folder: &Path, now: u64) -> io::Result<Self> {
        let path = folder.join(NOW);
        let born = fs::read_to_string(&path).ok().and_then(|text| text.lines().find_map(Line::parse)).map_or(now, |line| line.at);
        let file = platform::append_private(&path)?;
        let bytes = file.metadata()?.len();
        let mut journal = Self { folder: folder.to_owned(), file, bytes, born, recent: HashMap::new() };
        journal.turn(now)?;
        // The app may have been closed for days.
        let before = folder.join(BEFORE);
        let first = Self::read(&before).first().map(|line| line.at);
        if first.is_some_and(|first| now.saturating_sub(first) > MAX_AGE) {
            fs::remove_file(before)?;
        }
        Ok(journal)
    }

    /// Starts a new segment when this one is full or holds half of `MAX_AGE`. The one before it goes.
    fn turn(&mut self, now: u64) -> io::Result<()> {
        if self.bytes < SEGMENT_BYTES && now.saturating_sub(self.born) < MAX_AGE / 2 {
            return Ok(());
        }
        let path = self.folder.join(NOW);
        fs::rename(&path, self.folder.join(BEFORE))?;
        self.file = platform::append_private(&path)?;
        (self.bytes, self.born) = (0, now);
        Ok(())
    }

    fn write(&mut self, now: u64, kind: &'static str, details: &Details) {
        let _ = self.turn(now);
        self.put(&lines::text(now, kind, details));
    }

    fn put(&mut self, line: &str) {
        if self.file.write_all(line.as_bytes()).is_ok() {
            self.bytes += line.len() as u64;
        }
    }

    /// Writes a line that may come many times, such as the failure of something that is asked for each second.
    /// Says whether it wrote it.
    fn write_paced(&mut self, now: u64, every: u64, kind: &'static str, same: &Details, more: &Details) -> bool {
        if self.recent.len() > 512 {
            self.recent.retain(|_, (at, _)| now.saturating_sub(*at) < REPEAT_MS);
        }
        let mut key = vec![("", Detail::Word(kind))];
        key.extend_from_slice(same);
        let (at, again) = self.recent.get(&key).copied().unwrap_or_default();
        if at != 0 && now.saturating_sub(at) < every {
            self.recent.insert(key, (at, again + 1));
            return false;
        }
        self.recent.insert(key, (now, 0));
        let mut all = [same, more].concat();
        if again > 0 {
            all.push(("again", again.into()));
        }
        self.write(now, kind, &all);
        true
    }

    fn read(path: &Path) -> Vec<Line> {
        fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).lines().filter_map(Line::parse).collect()).unwrap_or_default()
    }

    /// Every line of the last `MAX_AGE`, oldest first.
    fn lines(folder: &Path, now: u64) -> Vec<Line> {
        let mut lines = Self::read(&folder.join(BEFORE));
        lines.extend(Self::read(&folder.join(NOW)));
        lines.retain(|line| now.saturating_sub(line.at) <= MAX_AGE);
        lines
    }
}

static JOURNAL: OnceLock<Mutex<Journal>> = OnceLock::new();
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as u64)
}

/// Runs with the journal, or not at all in a process that has none, such as a test or a part of the app.
fn with<T>(run: impl FnOnce(&mut Journal) -> T) -> Option<T> {
    JOURNAL.get()?.lock().ok().map(|mut journal| run(&mut journal))
}

/// How the run before this one ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastRun {
    /// There was none, or it closed as it should.
    Closed,
    /// It ended without closing at about this time, in milliseconds: a crash, a kill, or a device that lost its power.
    Cut { at: u64 },
}

/// Opens the journal in the app's folder and says how the last run ended. Once per process, before the tools start.
pub fn start(folder: &Path) -> LastRun {
    let at = now();
    let last = operation::last_run(&Journal::lines(folder, at));
    let Ok(journal) = Journal::open(folder, at) else { return LastRun::Closed };
    let _ = FOLDER.set(folder.to_owned());
    if JOURNAL.set(Mutex::new(journal)).is_err() {
        return LastRun::Closed;
    }
    if let Some((cut, during)) = &last {
        event("cut", &[("ago_s", (at.saturating_sub(*cut) / 1000).into())]);
        for operation in during {
            event("cut", &[("during", operation.name().into())]);
        }
    }
    event("start", &[("version", env!("CARGO_PKG_VERSION").into())]);
    last.map_or(LastRun::Closed, |(at, _)| LastRun::Cut { at })
}

/// The app closed as it should. The last line of a run.
pub fn end() {
    event("end", &[]);
}

/// Something that happened, in fixed words and numbers.
pub fn event(kind: &'static str, details: &Details) {
    with(|journal| journal.write(now(), kind, details));
}

/// The same for what may come many times in a row: `same` says which line it is, and `more` goes with the first one.
pub fn event_paced(kind: &'static str, same: &Details, more: &Details) {
    with(|journal| journal.write_paced(now(), REPEAT_MS, kind, same, more));
}

/// For `map_err`: gives the code and leaves in the journal where it happened and the type of the error, never its text.
#[track_caller]
pub fn because<E>(code: &'static str) -> impl FnOnce(E) -> &'static str {
    let place = Location::caller();
    move |_| {
        fault(code, place, &[("error", lines::type_word(type_name::<E>()).into())]);
        code
    }
}

/// `because` for a failure of the system, which also says its kind and number.
#[track_caller]
pub fn because_io(code: &'static str) -> impl FnOnce(io::Error) -> &'static str {
    let place = Location::caller();
    move |error| {
        let number = error.raw_os_error().map_or(0, |number| u64::from(number.unsigned_abs()));
        fault(code, place, &[("error", lines::io_word(error.kind()).into()), ("os", number.into())]);
        code
    }
}

/// For `ok_or_else`: the same when something that should be there is not.
#[track_caller]
pub fn missing(code: &'static str) -> impl FnOnce() -> &'static str {
    let place = Location::caller();
    move || {
        fault(code, place, &[]);
        code
    }
}

fn fault(code: &'static str, place: &'static Location<'static>, more: &Details) {
    event_paced("fault", &[("code", code.into()), ("at", lines::place_word(place.file()).into()), ("line", place.line().into())], more);
}

/// Leaves a line for each panic, on any thread, and then does what was done before. A message that was put together at run
/// time can hold anything, so only a fixed one is kept.
pub fn watch_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let why = panic.payload().downcast_ref::<&'static str>().copied();
        write_in_panic(&lines::panic_text(now(), panic.location(), why));
        before(panic);
    }));
}

/// The panic may have come while this thread held the journal, so this never waits for it.
fn write_in_panic(line: &str) {
    match JOURNAL.get().map(Mutex::try_lock) {
        Some(Ok(mut journal)) => journal.put(line),
        Some(Err(TryLockError::Poisoned(journal))) => journal.into_inner().put(line),
        Some(Err(TryLockError::WouldBlock)) => {
            let file = FOLDER.get().and_then(|folder| platform::append_private(&folder.join(NOW)).ok());
            if let Some(mut file) = file {
                let _ = file.write_all(line.as_bytes());
            }
        }
        None => {}
    }
}

/// Every line of the last days, oldest first, and the time now.
pub fn read() -> (Vec<Line>, u64) {
    let at = now();
    (FOLDER.get().map(|folder| Journal::lines(folder, at)).unwrap_or_default(), at)
}

#[cfg(test)]
mod tests;
