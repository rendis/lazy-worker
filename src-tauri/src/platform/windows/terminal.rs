//! The Windows adapter of `Terminal`: a program in a new console, in the terminal app that the person chose in Windows.

use super::{console, user_session::{line_arguments, Session}};
use crate::platform::{Code, Run, Setup, Terminal, UserSession, UNSUPPORTED};
use std::{ffi::OsString, os::windows::process::CommandExt, path::Path, sync::Arc};
use windows_sys::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_UNICODE_ENVIRONMENT};

const FAILED: Code = "terminalFailed";

pub fn adapter() -> Arc<dyn Terminal> {
    Arc::new(Console)
}

struct Console;

fn open(program: &Path, args: &[OsString]) -> Result<(), Code> {
    let mut command = crate::spawn::command(program);
    command.args(args).creation_flags(CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT);
    if let Some(home) = Session.home() {
        command.current_dir(home);
    }
    if let Ok(path) = std::env::join_paths(Session.command_path()) {
        command.env("PATH", path);
    }
    command.env(console::OWN_WINDOW, "1");
    // A program of a console that has standard streams of its own would not use the console.
    command.spawn().map(|_| ()).map_err(|_| FAILED)
}

/// Whether a program is this app, however its path is written.
fn is_own(program: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().ok();
    std::env::current_exe().is_ok_and(|own| real(&own).is_some_and(|own| real(program) == Some(own)))
}

/// Runs a mode of this app. Windows gives a terminal only to a program of a console, and the installed app is a program
/// with windows, so PowerShell gets the terminal and the app joins it.
fn open_own(run: &Run) -> Result<(), Code> {
    open(&Session.login_shell(), &line_arguments(&Session.render_own_line(run)?))
}

impl Terminal for Console {
    /// The title of the window is the one that the program sets.
    fn open(&self, _: &str, run: &Run, setup: Setup) -> Result<(), Code> {
        match setup {
            Setup::Bare | Setup::Person if is_own(&run.program) => open_own(run),
            Setup::Bare | Setup::Person => open(&run.program, &run.args),
            Setup::Held => Err(UNSUPPORTED),
        }
    }

    /// PowerShell with the profile of the person. It stays after the line, so what the line printed can be read.
    fn open_line(&self, _: &str, line: &str) -> Result<(), Code> {
        open(&Session.login_shell(), &["-NoLogo", "-NoExit", "-Command", line].map(OsString::from))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_app_is_known_by_its_plain_and_its_resolved_path() {
        let own = std::env::current_exe().unwrap();
        assert!(is_own(&own) && is_own(&own.canonicalize().unwrap()));
        assert!(!is_own(&Session.login_shell()));
    }
}
