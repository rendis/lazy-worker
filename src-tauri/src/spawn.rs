//! Builds every child process, so it inherits no file descriptor but its standard input, output, and error, and shows no
//! window by accident. Each system does its part in `platform::child`.

use std::{ffi::OsStr, process::Command};

/// `Command::new`, with nothing that the child gets by accident.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    crate::platform::child::prepare(&mut command);
    command
}
