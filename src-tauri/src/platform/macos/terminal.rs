//! The macOS adapter of `Terminal`: a private `.command` script that removes itself before it runs anything. The script
//! is the only place where a command line is written as text, so every value in it is quoted.

use crate::platform::{unix::user_session::Session, Code, Run, Setup, Terminal};
use std::{
    ffi::OsStr,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
    time::{Duration, SystemTime},
};

const FAILED: Code = "terminalFailed";
/// A script that Terminal never ran is removed after this long.
const STALE_AFTER: Duration = Duration::from_secs(10 * 60);
static COUNTER: AtomicU32 = AtomicU32::new(0);

pub fn adapter() -> Arc<dyn Terminal> {
    Arc::new(Scripts)
}

struct Scripts;

/// A word inside single quotes, which the shell reads back exactly. No word of a program holds a NUL.
fn quote(value: &OsStr) -> Result<String, Code> {
    let text = value.to_str().filter(|text| !text.contains('\0')).ok_or("scriptValueInvalid")?;
    Ok(format!("'{}'", text.replace('\'', r"'\''")))
}

fn line_of(run: &Run) -> Result<String, Code> {
    if !run.env.is_empty() {
        return Err("scriptValueInvalid");
    }
    let mut line = quote(run.program.as_os_str())?;
    for arg in &run.args {
        line.push(' ');
        line.push_str(&quote(arg)?);
    }
    Ok(line)
}

/// The text of the script. The file is gone before the program starts, so nothing stays on disk whether it runs or not.
fn text(script: &Path, run: &Run, setup: Setup) -> Result<String, Code> {
    let line = line_of(run)?;
    match setup {
        Setup::Bare => Ok(format!("#!/bin/sh\nrm -f -- {}\nexec {line}\n", quote(script.as_os_str())?)),
        Setup::Person => person_text(script, &format!("exec {line}")),
        // It does not `exec`, because it must print after the program ends.
        Setup::Held => Ok(format!(
            "#!/bin/bash\nrm -f -- {}\n{line}\nstatus=$?\nprintf '\\n[exit code %s] Press any key to close ' \"$status\"\nIFS= read -r -s -n 1 _\n",
            quote(script.as_os_str())?
        )),
    }
}

/// The interactive login shell gives the line the `PATH` that the person has in a terminal. Clearing the screen first
/// leaves only the interface of the tool in the window.
fn person_text(script: &Path, line: &str) -> Result<String, Code> {
    let shell = Session::of_this_user().assigning_shell();
    Ok(format!("#!{} -il\nrm -f -- {}\nprintf '\\033[3J\\033[H\\033[2J'\n{line}\n", shell.display(), quote(script.as_os_str())?))
}

/// A new path for a script in `folder`. The title is the name of the file, which Terminal shows.
fn new_path(folder: &Path, title: &str) -> PathBuf {
    let title: String = title.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(80).collect();
    folder.join(format!("{title}-{}-{}.command", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)))
}

/// Writes a script in `folder`, a private directory, as a new file with mode 0700.
fn write(folder: &Path, title: &str, text: impl FnOnce(&Path) -> Result<String, Code>) -> Result<PathBuf, Code> {
    crate::platform::ensure_private_dir(folder)?;
    sweep(folder);
    let path = new_path(folder, title);
    let text = text(&path)?;
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o700).open(&path).map_err(|_| FAILED)?;
    file.write_all(text.as_bytes()).map_err(|_| {
        let _ = fs::remove_file(&path);
        FAILED
    })?;
    Ok(path)
}

/// Removes the scripts that are older than `STALE_AFTER`.
fn sweep(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let ours = entry.path().extension().is_some_and(|ending| ending == "command");
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| SystemTime::now().duration_since(time).ok())
            .is_some_and(|age| age > STALE_AFTER);
        if ours && old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// The temporary folder of macOS belongs to the user alone.
fn folder() -> PathBuf {
    std::env::temp_dir().join("lazy-worker-terminal")
}

/// Opens the script with `app`, or with the app that macOS uses for `.command` files, which is the default terminal.
fn show(script: &Path, app: Option<&str>) -> Result<(), Code> {
    let mut command = crate::spawn::command("/usr/bin/open");
    if let Some(app) = app {
        command.args(["-a", app]);
    }
    match command.arg(script).stdin(Stdio::null()).status() {
        Ok(status) if status.success() => Ok(()),
        _ => {
            let _ = fs::remove_file(script);
            Err(FAILED)
        }
    }
}

impl Terminal for Scripts {
    fn open(&self, title: &str, run: &Run, setup: Setup) -> Result<(), Code> {
        let script = write(&folder(), title, |script| text(script, run, setup))?;
        show(&script, (setup == Setup::Person).then_some("Terminal"))
    }

    fn open_line(&self, title: &str, line: &str) -> Result<(), Code> {
        // `open` starts an app by itself. Any other line needs a terminal to show its interface.
        if line.starts_with("open ") {
            let opened = crate::spawn::command("/bin/sh").args(["-c", line]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
            return opened.is_ok_and(|status| status.success()).then_some(()).ok_or(FAILED);
        }
        let script = write(&folder(), title, |script| person_text(script, line))?;
        show(&script, Some("Terminal"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{platform::{Io, SHELL_TRICKS}, remote::testing::scratch};

    fn run(program: &str, args: &[&str]) -> Run {
        Run { program: program.into(), args: args.iter().map(Into::into).collect(), env: Vec::new(), cwd: None, io: Io::Inherit }
    }

    #[test]
    fn a_bare_script_removes_itself_and_becomes_the_program() {
        assert_eq!(
            text(Path::new("/s/shell-ab.command"), &run("/A b/lazy-worker", &["shell", "it's"]), Setup::Bare).unwrap(),
            "#!/bin/sh\nrm -f -- '/s/shell-ab.command'\nexec '/A b/lazy-worker' 'shell' 'it'\\''s'\n"
        );
    }

    #[test]
    fn a_held_script_says_the_code_and_waits_for_a_key() {
        assert_eq!(
            text(Path::new("/s/test.command"), &run("/bin/zsh", &["-l", "-c", "echo 'x' \"$y\"\n"]), Setup::Held).unwrap(),
            "#!/bin/bash\nrm -f -- '/s/test.command'\n'/bin/zsh' '-l' '-c' 'echo '\\''x'\\'' \"$y\"\n'\n\
status=$?\nprintf '\\n[exit code %s] Press any key to close ' \"$status\"\nIFS= read -r -s -n 1 _\n"
        );
    }

    #[test]
    fn a_script_of_the_person_runs_in_their_shell_after_it_removes_itself() {
        let text = text(Path::new("/s/x.command"), &run("/A b/lazy-worker", &["provider-launch", "/t/x.sock"]), Setup::Person).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("#!/") && lines[0].ends_with(" -il"));
        assert_eq!((lines[1], *lines.last().unwrap()), ("rm -f -- '/s/x.command'", "exec '/A b/lazy-worker' 'provider-launch' '/t/x.sock'"));
    }

    #[test]
    fn a_nul_and_a_variable_are_refused() {
        assert_eq!(text(Path::new("/s/x"), &run("/bin/sh", &["a\0b"]), Setup::Bare), Err("scriptValueInvalid"));
        let with_secret = Run { env: vec![("KEY".into(), "secret".into())], ..run("/bin/sh", &[]) };
        assert_eq!(text(Path::new("/s/x"), &with_secret, Setup::Person), Err("scriptValueInvalid"));
    }

    #[test]
    fn a_script_is_private_new_and_gives_every_word_exactly() {
        let folder = scratch("terminal-script").join("scripts");
        for word in SHELL_TRICKS {
            let path = write(&folder, "a/../b c", |script| text(script, &run("/usr/bin/printf", &["%s", word]), Setup::Bare)).unwrap();
            assert_eq!(path.parent(), Some(folder.as_path()));
            assert_eq!((crate::platform::file_mode(&path).unwrap(), crate::platform::file_mode(&folder).unwrap()), (0o700, 0o700));
            let output = crate::spawn::command(&path).output().unwrap();
            assert_eq!(String::from_utf8(output.stdout).unwrap(), word);
            assert!(!path.exists(), "the script removes itself");
        }
        assert_ne!(new_path(&folder, "x"), new_path(&folder, "x"));
    }

    #[test]
    fn old_scripts_are_swept_and_other_files_stay() {
        let folder = scratch("terminal-sweep");
        let (old, other) = (folder.join("shell-x.command"), folder.join("notes.txt"));
        for path in [&old, &other] {
            fs::write(path, "x").unwrap();
            fs::File::options().write(true).open(path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        }
        sweep(&folder);
        assert!(!old.exists() && other.exists());
    }
}
