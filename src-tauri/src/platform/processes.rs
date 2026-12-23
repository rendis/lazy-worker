//! Facts about the processes of this system, and a watch for the end of one.

use super::{Code, ProcessId, UserId};
use std::{ffi::OsString, path::PathBuf};

/// When a process started, as the system counts it. With the process id it names one process,
/// so an id that the system gives again is not taken for the old one.
pub type Started = (u64, u64);

/// One process of this user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: ProcessId,
    pub parent: ProcessId,
    /// The session the process belongs to, named by the process that leads it.
    pub session: ProcessId,
    pub started: Started,
    /// The base name of its program.
    pub name: String,
}

/// One process, named so that a later id of the same number is not mistaken for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessIdentity {
    pub pid: ProcessId,
    pub started: Started,
}

/// The parent and the user of any process, also one of another user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessOwner {
    pub parent: ProcessId,
    pub user: UserId,
}

/// Says whether a watched process still runs.
pub trait ExitWatch: Send {
    fn running(&mut self) -> Result<bool, Code>;
}

pub trait Processes: Send + Sync {
    /// The processes of this user, now. Empty where the system gives no list.
    fn list_own(&self) -> Vec<ProcessInfo>;
    /// One process of this user.
    fn info(&self, pid: ProcessId) -> Option<ProcessInfo>;
    fn owner(&self, pid: ProcessId) -> Option<ProcessOwner>;
    /// The absolute path of the program a process of this user runs.
    fn program(&self, pid: ProcessId) -> Option<PathBuf>;
    /// The arguments a process of this user started with, after its program name.
    fn arguments(&self, pid: ProcessId) -> Option<Vec<OsString>>;
    /// Each value of the variable `name` in the environment a process of this user started with.
    fn environment(&self, pid: ProcessId, name: &str) -> Option<Vec<OsString>>;
    /// True while this process runs, with the same start.
    fn alive(&self, process: &ProcessIdentity) -> bool;
    /// True while a process with this id exists, of any user.
    fn exists(&self, pid: ProcessId) -> bool;
    /// Watches a process of this system, without signaling it. `runForProcessUnavailable` when it
    /// cannot be watched, such as one that is gone.
    fn watch_exit(&self, pid: ProcessId) -> Result<Box<dyn ExitWatch>, Code>;
    /// The users that run the SSH servers whose login this process runs in, as the system says: the system user for its
    /// own sshd, and this user for one of theirs, as a test runs it. Empty outside a login. No process of this user can
    /// add the system user to its own answer.
    fn ssh_servers(&self, pid: ProcessId) -> Vec<UserId>;
    /// The session of this process, only when this process leads it.
    fn own_session(&self) -> Option<ProcessId>;
}
