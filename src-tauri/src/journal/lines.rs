//! The text of a line, `<milliseconds> <kind> <name>=<value> …`, and the same read back.

use super::{Detail, Details};
use crate::platform;
use std::{collections::BTreeSet, fmt::Write, io::ErrorKind, panic::Location, sync::Mutex};

/// In the place of a text that was put together as the app ran.
pub(super) const WITHHELD: &str = "withheld";
/// No word is longer, in characters.
const MAX_WORD: usize = 120;

/// A line as the file holds it. A value has only the characters of `allowed`, so no text of a person fits, not even by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    pub kind: String,
    pub details: Vec<(String, String)>,
}

fn allowed(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '/' | ':' | '-')
}

fn is_word(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_WORD && text.chars().all(allowed)
}

impl Line {
    /// Reads a line, or nothing when any part of it is not of the shape that this program writes.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split(' ');
        let at = parts.next()?.parse().ok()?;
        let kind = parts.next().filter(|kind| kind.bytes().all(|byte| byte.is_ascii_lowercase()) && is_word(kind))?;
        let details = parts
            .map(|part| {
                let (name, value) = part.split_once('=')?;
                (is_word(name) && is_word(value)).then(|| (name.to_owned(), value.to_owned()))
            })
            .collect::<Option<_>>()?;
        Some(Self { at, kind: kind.to_owned(), details })
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.details.iter().find(|(own, _)| own == name).map(|(_, value)| value.as_str())
    }
}

pub(super) fn text(now: u64, kind: &'static str, details: &Details) -> String {
    let mut line = format!("{now} {}", clean(kind));
    for (name, detail) in details {
        let _ = match detail {
            Detail::Number(number) => write!(line, " {}={number}", clean(name)),
            Detail::Script(script) => write!(line, " {}={}", clean(name), plain(script.name())),
            Detail::Word(word) => write!(line, " {}={}", clean(name), clean(word)),
        };
    }
    line.push('\n');
    line
}

/// Whether a word is part of the program. The system takes about a millisecond to look for it, and the words are always the
/// same few, so each one is looked for once. What is part of the program stays where it is, so a yes holds for good.
fn is_ours(word: &str) -> bool {
    static OURS: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());
    let place = word.as_ptr() as usize;
    // A panic can come while this thread holds the list, so nothing waits for it.
    if OURS.try_lock().is_ok_and(|ours| ours.contains(&place)) {
        return true;
    }
    let ours = platform::in_program(word);
    if ours {
        if let Ok(mut known) = OURS.try_lock() {
            known.insert(place);
        }
    }
    ours
}

/// The line of a panic. The system lends its place for a moment only, so it does not come as a `Detail`.
pub(super) fn panic_text(now: u64, place: Option<&Location>, why: Option<&'static str>) -> String {
    let mut line = format!("{now} panic");
    if let Some(place) = place {
        let _ = write!(line, " at={} line={}", clean(panic_place(place.file())), place.line());
    }
    if let Some(why) = why {
        let _ = write!(line, " why={}", clean(why));
    }
    line.push('\n');
    line
}

/// A fixed word with spaces or signs keeps its letters. An empty one says so, and one that is not of the program stays out.
fn clean(word: &str) -> String {
    if !word.is_empty() && !is_ours(word) {
        return WITHHELD.into();
    }
    plain(word)
}

fn plain(word: &str) -> String {
    let word: String = word
        .chars()
        .take(MAX_WORD)
        .map(|character| match character {
            '\\' => '/',
            character if allowed(character) => character,
            _ => '-',
        })
        .collect();
    if word.is_empty() { "none".into() } else { word }
}

/// The type of an error without what it holds: `PoisonError<MutexGuard<…>>` is `std::sync::poison::PoisonError`.
pub(super) fn type_word(name: &'static str) -> &'static str {
    name.split('<').next().unwrap_or(name)
}

/// A file of our source, from `src/`.
pub(super) fn place_word(file: &str) -> &str {
    file.strip_prefix("src/").or_else(|| file.strip_prefix("src\\")).unwrap_or(file)
}

/// Where a panic came from. The source of a library is at a path of the machine that built the app, so only the part from
/// the library on stays.
pub(super) fn panic_place(file: &str) -> &str {
    let after = |mark: &str| file.find(mark).map(|at| &file[at + mark.len()..]);
    let library = after("registry/src/").or_else(|| after("registry\\src\\")).and_then(|rest| rest.find(['/', '\\']).map(|at| &rest[at + 1..]));
    if let Some(library) = library {
        return library;
    }
    if let Some(standard) = after("/library/") {
        return standard;
    }
    if file.starts_with('/') || file.contains(':') { "elsewhere" } else { place_word(file) }
}

pub(super) fn io_word(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::NotFound => "notFound",
        ErrorKind::PermissionDenied => "permissionDenied",
        ErrorKind::ConnectionRefused => "connectionRefused",
        ErrorKind::ConnectionReset => "connectionReset",
        ErrorKind::ConnectionAborted => "connectionAborted",
        ErrorKind::NotConnected => "notConnected",
        ErrorKind::AddrInUse => "addressInUse",
        ErrorKind::AddrNotAvailable => "addressNotAvailable",
        ErrorKind::BrokenPipe => "brokenPipe",
        ErrorKind::AlreadyExists => "alreadyExists",
        ErrorKind::WouldBlock => "wouldBlock",
        ErrorKind::InvalidInput => "invalidInput",
        ErrorKind::InvalidData => "invalidData",
        ErrorKind::TimedOut => "timedOut",
        ErrorKind::WriteZero => "writeZero",
        ErrorKind::Interrupted => "interrupted",
        ErrorKind::Unsupported => "unsupported",
        ErrorKind::UnexpectedEof => "unexpectedEnd",
        ErrorKind::OutOfMemory => "outOfMemory",
        ErrorKind::StorageFull => "storageFull",
        ErrorKind::ReadOnlyFilesystem => "readOnly",
        _ => "other",
    }
}
