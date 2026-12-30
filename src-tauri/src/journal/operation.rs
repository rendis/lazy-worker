//! What the person, or a device, asked the app to do: its name, never what it was asked with.

use super::{event, with, Line, REPEAT_OPERATION_MS};
use crate::dispatch::Request;
use serde::{
    de::{value::MapDeserializer, Error as _},
    Deserialize,
};
use serde_json::Value;
use std::{
    fmt,
    sync::{
        atomic::{AtomicU64, Ordering},
        OnceLock,
    },
    time::Instant,
};

/// A read that takes longer than this leaves a line.
const SLOW_MS: u64 = 3_000;

/// The name of a request, out of the list that the compiler made of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Operation(&'static str);

/// Takes the list of names out of the error that serde gives for a name it does not know.
#[derive(Debug)]
struct Names(&'static [&'static str]);

impl fmt::Display for Names {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} names", self.0.len())
    }
}

impl std::error::Error for Names {}

impl serde::de::Error for Names {
    fn custom<T: fmt::Display>(_: T) -> Self {
        Self(&[])
    }

    fn unknown_variant(_: &str, names: &'static [&'static str]) -> Self {
        Self(names)
    }
}

fn names() -> &'static [&'static str] {
    static NAMES: OnceLock<&'static [&'static str]> = OnceLock::new();
    NAMES.get_or_init(|| {
        let unknown = MapDeserializer::<_, Names>::new([("command", "")].into_iter());
        Request::deserialize(unknown).err().unwrap_or_else(|| Names::custom("")).0
    })
}

impl Operation {
    /// The operation of a request, as it came, or the one that it asks of a device. A name that is not on the list is none.
    pub fn of(request: &Value) -> Option<Self> {
        let asked = request.pointer("/args/request").filter(|_| request["command"] == "remoteCall").unwrap_or(request);
        Self::named(asked.get("command")?.as_str()?)
    }

    pub fn named(name: &str) -> Option<Self> {
        names().iter().find(|known| **known == name).map(|known| Self(known))
    }

    pub fn name(self) -> &'static str {
        self.0
    }
}

/// What Meetings answers while its vault is closed.
const LOCKED: &str = "meetingsLocked";

/// An operation that runs. Its start is written before it does anything, so a crash inside it says which one it was.
pub struct Running {
    operation: Operation,
    on: &'static str,
    /// The number of its first line, or nothing when it has none: a read, or one of many in a row.
    line: Option<u64>,
    read: bool,
    started: Instant,
}

/// Starts to follow an operation. `on` is a fixed word for where it runs or who asked.
pub fn begin(operation: Operation, on: &'static str, read: bool) -> Running {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let line = (!read).then(|| {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let same = [("op", operation.0.into()), ("on", on.into())];
        with(|journal| journal.write_paced(super::now(), REPEAT_OPERATION_MS, "do", &same, &[("id", id.into())])).unwrap_or(false).then_some(id)
    });
    Running { operation, on, line: line.flatten(), read, started: Instant::now() }
}

impl Running {
    pub fn end<T>(self, result: &Result<T, &'static str>) {
        let took = self.started.elapsed().as_millis() as u64;
        let op = ("op", self.operation.0.into());
        // What is locked says so until the person opens it. It is not a failure.
        if self.read && result.as_ref().is_err_and(|code| *code == LOCKED) {
            return;
        }
        match (self.line, result) {
            (Some(id), Ok(_)) => event("ok", &[op, ("id", id.into()), ("ms", took.into())]),
            (Some(id), Err(code)) => event("fail", &[op, ("id", id.into()), ("code", (*code).into()), ("ms", took.into())]),
            (None, Err(code)) => super::event_paced("fail", &[op, ("on", self.on.into()), ("code", (*code).into())], &[("ms", took.into())]),
            (None, Ok(_)) if self.read && took > SLOW_MS => super::event_paced("slow", &[op, ("on", self.on.into())], &[("ms", took.into())]),
            (None, Ok(_)) => {}
        }
    }
}

/// When the last run ended without closing, and what it was doing then. Nothing when it closed, or when there was none.
/// The first line of a run of weeks is gone with its segment, so without one every line is of the last run.
pub(super) fn last_run(lines: &[Line]) -> Option<(u64, Vec<Operation>)> {
    let start = lines.iter().rposition(|line| line.kind == "start").unwrap_or(0);
    let run = &lines[start..];
    if run.iter().any(|line| line.kind == "end") {
        return None;
    }
    let ended = |id: &str| run.iter().any(|line| matches!(line.kind.as_str(), "ok" | "fail") && line.get("id") == Some(id));
    let during = run
        .iter()
        .filter(|line| line.kind == "do" && line.get("id").is_some_and(|id| !ended(id)))
        .filter_map(|line| Operation::named(line.get("op")?))
        .collect();
    Some((run.last()?.at, during))
}
