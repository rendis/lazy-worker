use crate::platform::{self, Code, Io, Run};
use std::path::PathBuf;

/// A session with a fixed home and shell. Its lines join the program and arguments with spaces.
pub struct UserSession {
    pub home: PathBuf,
    pub shell: PathBuf,
    pub path: Vec<PathBuf>,
}

impl Default for UserSession {
    fn default() -> Self {
        Self { home: PathBuf::from("home"), shell: PathBuf::from("shell"), path: Vec::new() }
    }
}

impl platform::UserSession for UserSession {
    fn home(&self) -> Option<PathBuf> {
        Some(self.home.clone())
    }

    fn login_shell(&self) -> PathBuf {
        self.shell.clone()
    }

    fn shell_command(&self, line: &str, login: bool) -> Run {
        let mut args = Vec::new();
        if login {
            args.push("login".into());
        }
        args.push(line.into());
        Run { program: self.shell.clone(), args, env: Vec::new(), cwd: Some(self.home.clone()), io: Io::Detached }
    }

    fn keeps(&self, name: &str) -> bool {
        name == "HOME"
    }

    fn command_path(&self) -> Vec<PathBuf> {
        self.path.clone()
    }

    fn find_command(&self, name: &str) -> Option<PathBuf> {
        self.path.iter().map(|folder| folder.join(name)).find(|path| path.is_file())
    }

    fn render_line(&self, run: &Run) -> Result<String, Code> {
        let mut words = vec![run.program.to_string_lossy().into_owned()];
        words.extend(run.args.iter().map(|arg| arg.to_string_lossy().into_owned()));
        Ok(words.join(" "))
    }
}
