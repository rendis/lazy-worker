//! The helper beside the app that sends pointer input, draws app icons, watches for captures of the screen and shows the
//! guides beside System Settings.

use std::{io, process::Command};

pub fn command() -> io::Result<Command> {
    let executable = std::env::current_exe()?.with_file_name("activity-helper");
    Ok(crate::spawn::command(executable))
}
