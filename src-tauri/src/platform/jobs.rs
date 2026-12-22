//! Starting a program as a job: in a group of its own, which ends whole.

use super::{Code, ProcessId, ProcessIdentity};
use std::{ffi::OsString, io::Read, path::PathBuf, time::Duration};

/// What a job reads and where its output goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Io {
    /// The input and output of this process.
    Inherit,
    /// No input, and the output is dropped.
    Detached,
    /// No input. Output and errors reach `Job::output` in one stream, in the order they came.
    Captured,
}

/// A program to start, with exactly the environment it gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// The whole environment. Nothing else reaches the program.
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
    pub io: Io,
}

/// A started job.
pub trait Job: Send {
    fn id(&self) -> ProcessId;
    /// The captured output, once. Nothing unless the run asked for `Io::Captured`.
    fn output(&mut self) -> Option<Box<dyn Read + Send>>;
    /// Nothing while the program runs. Then its exit code, or none when a signal ended it.
    fn try_wait(&mut self) -> Result<Option<Option<i32>>, Code>;
    /// Ends the program and everything it started: politely, then by force after `grace`. It also ends what a program
    /// that is over left running.
    fn end(&mut self, grace: Duration);
}

pub trait Jobs: Send + Sync {
    /// Starts `run` in a group of its own that `Job::end` ends whole.
    fn start(&self, run: &Run) -> Result<Box<dyn Job>, Code>;
    /// The hand-off of a launch: this process becomes the client, or starts it, waits, and exits with its code.
    /// `report` gets the client's identity before control passes, so the app learns the real
    /// client process on a system without `exec`. Returns only on failure.
    fn become_client(&self, run: &Run, report: &mut dyn FnMut(ProcessIdentity)) -> Code;
}
