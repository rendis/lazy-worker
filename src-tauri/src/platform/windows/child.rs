//! What Windows adds to every child process.

use std::{os::windows::process::CommandExt, process::Command};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// This app has no console, so Windows would open a window for each console program that it starts. A program for the
/// person's eyes sets flags of its own after this (`jobs`, `terminal`). A child inherits no socket: the standard library
/// makes each one with that mark in the same call.
pub fn prepare(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}
