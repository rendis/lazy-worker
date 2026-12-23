//! What Linux adds to every child process: nothing. The standard library opens every descriptor close-on-exec in one
//! call here, so none reaches a child by accident.

use std::{
    io,
    process::{Command, Stdio},
    thread,
};

pub fn prepare(_: &mut Command) {}

/// Starts a program that goes on by itself. A thread waits for its end, so it leaves nothing behind.
pub fn launch(command: &mut Command) -> io::Result<()> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    thread::spawn(move || drop(child.wait()));
    Ok(())
}
