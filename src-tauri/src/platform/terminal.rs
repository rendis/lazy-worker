//! Running a program in a new terminal session that the person sees.

use super::{Code, Run};

/// What the program needs of the terminal session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setup {
    /// Nothing of the person's setup.
    Bare,
    /// The setup of the person, so it finds the commands they installed, on a clear screen.
    Person,
    /// Nothing of their setup. The session says the exit code and waits for a key, so the output can be read.
    Held,
}

/// The variables of a session are the person's own: a value of `Run::env` could stay in a file, so a run that has any
/// is refused.
pub trait Terminal: Send + Sync {
    /// Runs `run` in a new session. It takes values, never a script text. `title` is for the window, where the
    /// system lets another program name it.
    fn open(&self, title: &str, run: &Run, setup: Setup) -> Result<(), Code>;
    /// Runs a line that the person wrote, as their own shell reads it, with their setup.
    fn open_line(&self, title: &str, line: &str) -> Result<(), Code>;
}
