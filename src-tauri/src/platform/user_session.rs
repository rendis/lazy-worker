//! The session of the person who runs the app: home, shell, environment, and command search path.

use super::{Code, Run};
use std::path::PathBuf;

pub trait UserSession: Send + Sync {
    fn home(&self) -> Option<PathBuf>;
    /// The shell the person logs in with.
    fn login_shell(&self) -> PathBuf;
    /// A run of one command line in that shell. `login` reads the person's startup files first.
    fn shell_command(&self, line: &str, login: bool) -> Run;
    /// Whether a started program keeps the variable `name` of this process.
    fn keeps(&self, name: &str) -> bool;
    /// Where the login shell looks for commands.
    fn command_path(&self) -> Vec<PathBuf>;
    /// The program that a command of this name starts in a terminal of the person.
    fn find_command(&self, name: &str) -> Option<PathBuf>;
    /// Whether `render_line` can give a program a word that holds a double quote.
    fn renders_double_quotes(&self) -> bool {
        true
    }
    /// The line a person pastes into a terminal of this system to start `run`.
    fn render_line(&self, run: &Run) -> Result<String, Code>;
    /// The line that runs the installer script of a program, which its maker publishes for a Unix shell and for PowerShell,
    /// and then `next`.
    fn install_line(&self, unix: &str, _windows: &str, next: &Run) -> Result<String, Code> {
        Ok(format!("curl -fsSL {unix} | bash && {}", self.render_line(next)?))
    }
    /// The same for a mode of this app's own program. The shell must wait for it as for any program of a terminal.
    fn render_own_line(&self, run: &Run) -> Result<String, Code> {
        self.render_line(run)
    }
}
