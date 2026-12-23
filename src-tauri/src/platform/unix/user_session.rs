//! The session of the person on Unix: the login shell and home of the user database.

use crate::platform::{
    imp::posix::{FALLBACK_SHELL, SESSION_VARIABLES},
    Code, Io, Run, UserSession,
};
use std::{
    ffi::OsString,
    io::Read,
    path::PathBuf,
    process::Stdio,
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

/// The variables that a started program keeps, with every `LC_*`. A secret never reaches the environment of the app,
/// and nothing else of it reaches a program.
const KEPT: &[&str] = &["PATH", "HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG"];

const PATH_MARKER: &str = "__LAZY_WORKER_PATH__";
const SHELL_TIMEOUT: Duration = Duration::from_secs(5);

/// A login shell and a home folder. A test makes one with its own.
pub struct Session {
    pub shell: PathBuf,
    pub home: PathBuf,
}

impl Session {
    pub fn of_this_user() -> Self {
        let Account { shell, home, .. } = account();
        let shell = shell
            .map(PathBuf::from)
            .filter(|shell| shell.is_absolute() && shell.is_file())
            .unwrap_or_else(|| PathBuf::from(FALLBACK_SHELL));
        let home = home
            .map(PathBuf::from)
            .filter(|home| home.is_absolute() && home.is_dir())
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from).filter(|home| home.is_absolute()))
            .unwrap_or_else(|| PathBuf::from("/"));
        Self { shell, home }
    }

    /// The shell of the person when it accepts `NAME=value command`. For any other, the fallback of the system.
    pub fn assigning_shell(&self) -> PathBuf {
        let accepts = self.shell.ends_with("zsh") || self.shell.ends_with("bash");
        if accepts { self.shell.clone() } else { FALLBACK_SHELL.into() }
    }

    /// An app that the desktop started has a short `PATH`. The login shell has the one the person sees in a terminal.
    fn shell_path(&self) -> Vec<PathBuf> {
        let Ok(mut child) = crate::spawn::command(self.assigning_shell())
            .args(["-ilc", &format!("printf '\\n{PATH_MARKER}%s\\n' \"$PATH\"")])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return Vec::new();
        };
        let mut stdout = child.stdout.take().expect("stdout is piped");
        let reader = thread::spawn(move || {
            let mut output = String::new();
            let _ = stdout.read_to_string(&mut output);
            output
        });
        let deadline = Instant::now() + SHELL_TIMEOUT;
        while matches!(child.try_wait(), Ok(None)) {
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
        let output = reader.join().unwrap_or_default();
        output
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix(PATH_MARKER))
            .map(|path| std::env::split_paths(path).collect())
            .unwrap_or_default()
    }

    /// Where a command of the person is looked for: their own `PATH`, then the folders that the installers use.
    fn search_path(&self) -> &'static [PathBuf] {
        static PATH: OnceLock<Vec<PathBuf>> = OnceLock::new();
        PATH.get_or_init(|| {
            let mut folders = self.shell_path();
            folders.extend([".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".volta/bin"].map(|folder| self.home.join(folder)));
            folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
            folders
        })
    }
}

/// What the user database says of the user of this process.
#[derive(Default)]
struct Account {
    name: Option<String>,
    shell: Option<String>,
    home: Option<String>,
}

fn account() -> Account {
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    let mut buffer = vec![0 as libc::c_char; 8192];
    // SAFETY: the entry and the buffer outlive the call, and the length is the buffer's own.
    let status = unsafe { libc::getpwuid_r(libc::geteuid(), &mut entry, buffer.as_mut_ptr(), buffer.len(), &mut found) };
    if status != 0 || found.is_null() {
        return Account::default();
    }
    let text = |pointer: *const libc::c_char| {
        // SAFETY: a non-null field of a found entry points to a text that ends with a zero inside the buffer.
        (!pointer.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr(pointer) }.to_string_lossy().into_owned())
    };
    Account { name: text(entry.pw_name), shell: text(entry.pw_shell), home: text(entry.pw_dir) }
}

/// The login name of the user of this process.
pub fn user_name() -> Option<String> {
    account().name.filter(|name| !name.is_empty())
}

/// The arguments that give one line to the shell.
pub fn line_arguments(line: &str) -> Vec<OsString> {
    vec!["-c".into(), line.into()]
}

/// Quotes a word for a POSIX shell only when it needs it, so a copied line stays readable.
fn word(text: &str) -> String {
    let plain = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_./:@,+%=".contains(&byte));
    if plain { text.to_owned() } else { format!("'{}'", text.replace('\'', r"'\''")) }
}

impl UserSession for Session {
    fn home(&self) -> Option<PathBuf> {
        Some(self.home.clone())
    }

    fn login_shell(&self) -> PathBuf {
        self.shell.clone()
    }

    fn shell_command(&self, line: &str, login: bool) -> Run {
        let mut args = Vec::new();
        if login {
            args.push("-l".into());
        }
        args.extend(line_arguments(line));
        let mut env: Vec<(String, String)> = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .filter(|(name, _)| self.keeps(name) && name != "HOME")
            .collect();
        env.push(("HOME".into(), self.home.to_string_lossy().into_owned()));
        Run { program: self.shell.clone(), args, env, cwd: Some(self.home.clone()), io: Io::Captured }
    }

    fn keeps(&self, name: &str) -> bool {
        KEPT.contains(&name) || SESSION_VARIABLES.contains(&name) || name.starts_with("LC_")
    }

    fn command_path(&self) -> Vec<PathBuf> {
        std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default()
    }

    fn find_command(&self, name: &str) -> Option<PathBuf> {
        if name.is_empty() || name.contains('/') {
            return None;
        }
        self.search_path().iter().map(|folder| folder.join(name)).find(|path| path.is_absolute() && path.is_file())
    }

    /// The variables, then the program and its arguments. An empty value stays bare.
    fn render_line(&self, run: &Run) -> Result<String, Code> {
        let mut parts: Vec<String> =
            run.env.iter().map(|(name, value)| format!("{name}={}", if value.is_empty() { String::new() } else { word(value) })).collect();
        parts.push(word(&run.program.to_string_lossy()));
        parts.extend(run.args.iter().map(|arg| word(&arg.to_string_lossy())));
        Ok(parts.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_quotes_only_what_needs_it() {
        let run = Run {
            program: "/bin/zsh".into(),
            args: vec!["-c".into(), "aider --model 'x'".into()],
            env: vec![("KEY".into(), "lw_ab".into()), ("EMPTY".into(), String::new()), ("A".into(), "x y".into())],
            cwd: None,
            io: Io::Inherit,
        };
        assert_eq!(Session::of_this_user().render_line(&run).unwrap(), r#"KEY=lw_ab EMPTY= A='x y' /bin/zsh -c 'aider --model '\''x'\'''"#);
    }
}
