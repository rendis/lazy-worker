//! Running the person's own shell in a new terminal that only this app reads and writes, for a device
//! that the person let in.

use super::Code;
use std::{
    io::{Read, Write},
    sync::Arc,
    time::Duration,
};

pub trait ShellHost: Send + Sync {
    /// Starts the shell of the person, interactive, in their home folder. It takes nothing of the request
    /// but the size of the window, so no text of the other device reaches a command line.
    fn open(&self, rows: u16, cols: u16) -> Result<HostedShell, Code>;
}

/// A shell in its terminal.
pub struct HostedShell {
    /// What the person types.
    pub keys: Box<dyn Write + Send>,
    /// What the terminal shows. Read it until it ends, also when nobody listens any more: a terminal that
    /// nobody reads can hold the end of its shell.
    pub screen: Box<dyn Read + Send>,
    pub control: Arc<dyn ShellControl>,
}

pub trait ShellControl: Send + Sync {
    fn resize(&self, rows: u16, cols: u16);
    /// Waits at most `wait` for the shell to exit, and answers its code, 0 to 255.
    fn exited(&self, wait: Duration) -> Option<i32>;
    /// Ends the shell and everything it started, and then the terminal, which ends `screen`.
    fn end(&self);
}
