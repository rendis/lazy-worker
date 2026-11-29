//! Running a program in a new terminal session that the person sees.

use super::{Code, Run};

pub trait Terminal: Send + Sync {
    /// Runs `run` in a new terminal session under `title`. It takes values, never a script text.
    fn open(&self, title: &str, run: &Run) -> Result<(), Code>;
}
