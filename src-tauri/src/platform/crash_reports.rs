//! What the system itself wrote when a program of this app crashed.

/// The program of the app itself, as its bundle names it.
pub const PROGRAM: &str = "lazy-worker";

/// One crash. It holds fixed words and numbers: a report of the system also has paths, names and memory, and none of it
/// comes out of an adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crash {
    /// The program of this app that crashed.
    pub program: &'static str,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    pub kind: &'static str,
    pub signal: &'static str,
    /// The calls of the thread that crashed, the last one first.
    pub frames: Vec<Frame>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// In the program itself, and not in a library of the system.
    pub own: bool,
    /// Bytes from the start of its file, which the symbols of that version turn into a line of the source.
    pub offset: u64,
}

pub trait CrashReports: Send + Sync {
    /// The crashes of the programs of this app since `at`, in milliseconds since the Unix epoch, oldest first.
    fn since(&self, at: u64) -> Vec<Crash>;
}
