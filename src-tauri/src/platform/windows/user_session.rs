//! The session of the person on Windows: PowerShell as the shell, and the `PATH` of the registry, which has what was
//! installed after this app started.

use super::{registry, ssh_tools::system_folder};
use crate::platform::{Code, Io, Run, UserSession, UNSUPPORTED};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The variables that a started program keeps: what the programs of Windows need to run, and nothing that names a key
/// or a proxy. Windows does not tell `Path` from `PATH`.
const KEPT: &[&str] = &[
    "ALLUSERSPROFILE", "APPDATA", "CommonProgramFiles", "CommonProgramFiles(x86)", "CommonProgramW6432", "COMPUTERNAME", "ComSpec",
    "HOMEDRIVE", "HOMEPATH", "LANG", "LOCALAPPDATA", "NUMBER_OF_PROCESSORS", "OS", "PATH", "PATHEXT", "PROCESSOR_ARCHITECTURE",
    "ProgramData", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "PSModulePath", "PUBLIC", "SystemDrive", "SystemRoot", "TEMP",
    "TMP", "USERDOMAIN", "USERNAME", "USERPROFILE", "windir", "WT_SESSION",
];

pub fn adapter() -> Arc<dyn UserSession> {
    Arc::new(Session)
}

pub struct Session;

/// The program that a bare `name` starts, looked for in each folder with each ending of `PATHEXT` in turn. Windows
/// itself starts a bare name only when it ends in `.exe`, and the tools that npm installs are `.cmd` files.
pub fn find_program(name: &Path, folders: &[PathBuf], endings: Option<&str>) -> Option<PathBuf> {
    if name.components().count() != 1 || name.extension().is_some() {
        return None;
    }
    let endings = endings.unwrap_or(".COM;.EXE;.BAT;.CMD").to_lowercase();
    let endings: Vec<&str> = endings.split(';').filter(|ending| ending.starts_with('.')).collect();
    folders
        .iter()
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| endings.iter().map(move |ending| folder.join(format!("{}{ending}", name.display()))))
        .find(|path| path.is_file())
}

/// PowerShell and the programs it starts write in the code page of the console, which loses every letter outside it.
const UTF8_OUTPUT: &str = "try { [Console]::OutputEncoding = [Text.UTF8Encoding]::new() } catch {}; ";

/// The arguments that give one line to the shell.
pub fn line_arguments(line: &str) -> Vec<OsString> {
    ["-NoLogo", "-NoProfile", "-Command", line].map(OsString::from).to_vec()
}

/// One word for PowerShell. It reads every character inside single quotes as it is, except the quote itself, which is
/// doubled, and it takes the curly quotes for the same.
fn word(text: &str) -> String {
    let plain = !text.is_empty() && !text.starts_with('-') && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_./:\\+=".contains(&byte));
    if plain {
        return text.to_owned();
    }
    let mut quoted = String::from("'");
    for character in text.chars() {
        quoted.push(character);
        if matches!(character, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    quoted
}

impl UserSession for Session {
    fn home(&self) -> Option<PathBuf> {
        std::env::home_dir().filter(|home| home.is_absolute())
    }

    fn login_shell(&self) -> PathBuf {
        system_folder().join(r"WindowsPowerShell\v1.0\powershell.exe")
    }

    /// PowerShell has no login shell. The profile of the person is not read, because it may print or ask.
    fn shell_command(&self, line: &str, _: bool) -> Run {
        let mut env: Vec<(String, String)> = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .filter(|(name, _)| self.keeps(name) && !name.eq_ignore_ascii_case("PATH"))
            .collect();
        if let Ok(path) = std::env::join_paths(self.command_path()) {
            env.push(("PATH".into(), path.to_string_lossy().into_owned()));
        }
        Run { program: self.login_shell(), args: line_arguments(&format!("{UTF8_OUTPUT}{line}")), env, cwd: self.home(), io: Io::Captured }
    }

    fn keeps(&self, name: &str) -> bool {
        KEPT.iter().any(|kept| kept.eq_ignore_ascii_case(name))
    }

    fn command_path(&self) -> Vec<PathBuf> {
        let mut folders: Vec<PathBuf> = [
            registry::read_text(registry::MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment", "Path"),
            registry::read_text(registry::USER, "Environment", "Path"),
            std::env::var_os("PATH"),
        ]
        .iter()
        .flatten()
        .flat_map(|path| std::env::split_paths(path).collect::<Vec<_>>())
        .filter(|folder| folder.is_absolute())
        .collect();
        let mut seen = std::collections::HashSet::new();
        folders.retain(|folder| seen.insert(folder.to_string_lossy().trim_end_matches('\\').to_lowercase()));
        folders
    }

    fn find_command(&self, name: &str) -> Option<PathBuf> {
        find_program(Path::new(name), &self.command_path(), std::env::var("PATHEXT").ok().as_deref())
    }

    /// PowerShell 5.1 and 7 give one inside a word to a program in different ways, so no line can hold it.
    fn renders_double_quotes(&self) -> bool {
        false
    }

    fn install_line(&self, _: &str, windows: &str, next: &Run) -> Result<String, Code> {
        Ok(format!("irm {windows} | iex; if ($?) {{ {} }}", self.render_line(next)?))
    }

    fn render_line(&self, run: &Run) -> Result<String, Code> {
        let program = run.program.to_string_lossy();
        let args: Vec<_> = run.args.iter().map(|arg| arg.to_string_lossy()).collect();
        if program.contains('"') || args.iter().any(|arg| arg.contains('"')) {
            return Err(UNSUPPORTED);
        }
        let mut line: String = run.env.iter().map(|(name, value)| format!("$env:{name}={}; ", quoted(value))).collect();
        let name = word(&program);
        if name.starts_with('\'') {
            line.push_str("& ");
        }
        line.push_str(&name);
        for arg in &args {
            line.push(' ');
            line.push_str(&word(arg));
        }
        Ok(line)
    }

    /// PowerShell does not wait for a program with windows, which the installed app is, and both would read the keys.
    fn render_own_line(&self, run: &Run) -> Result<String, Code> {
        // A resolved path starts with a prefix that not every program reads.
        let program = run.program.to_string_lossy();
        let program = program.strip_prefix(r"\\?\").unwrap_or(&program);
        let args: Vec<_> = run.args.iter().map(|arg| arg.to_string_lossy()).collect();
        if !run.env.is_empty() || args.iter().any(|arg| arg.contains('"') || arg.ends_with('\\')) {
            return Err(UNSUPPORTED);
        }
        // `Start-Process` gives the arguments as one text, with no quotes of its own.
        let plain = |arg: &str| !arg.is_empty() && arg.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        let args: Vec<String> = args.iter().map(|arg| if plain(arg) { arg.to_string() } else { format!("\"{arg}\"") }).collect();
        Ok(format!("Start-Process -Wait -NoNewWindow -FilePath {} -ArgumentList {}", quoted(program), quoted(&args.join(" "))))
    }
}

/// The value of an assignment, which is always in quotes: a bare word there is a command.
fn quoted(text: &str) -> String {
    let word = word(text);
    if word.starts_with('\'') { word } else { format!("'{word}'") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_of_this_program_makes_powershell_wait() {
        let run = |args: &[&str]| Run {
            program: r"\\?\C:\Users\it's me\lazy-worker.exe".into(),
            args: args.iter().map(Into::into).collect(),
            env: Vec::new(),
            cwd: None,
            io: Io::Inherit,
        };
        assert_eq!(
            Session.render_own_line(&run(&["shell", "0a1b", "2c"])).unwrap(),
            r"Start-Process -Wait -NoNewWindow -FilePath 'C:\Users\it''s me\lazy-worker.exe' -ArgumentList 'shell 0a1b 2c'"
        );
        let line = Session.render_own_line(&run(&["provider-launch", r"C:\it's me\x.sock"])).unwrap();
        assert!(line.ends_with(r#"-ArgumentList 'provider-launch "C:\it''s me\x.sock"'"#), "{line}");
        assert!(Session.render_own_line(&run(&["a\"b"])).is_err());
        assert!(Session.render_own_line(&run(&[r"C:\a b\"])).is_err());
    }

    #[test]
    fn a_line_gives_powershell_every_word_as_it_is() {
        let tricky = ["a b", "it's", "it\u{2019}s", "$env:PATH `n $(1)", "-Command", "a;b|c&d", "", "é 日本"];
        let list = tricky.map(|text| word(text)).join(",");
        let output = crate::spawn::command(Session.login_shell())
            .args(line_arguments(&format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; ({list}) -join '|#|'")))
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap().trim_end_matches("\r\n"), tricky.join("|#|"));
    }

    #[test]
    fn a_line_sets_its_variables_and_calls_a_program_with_spaces() {
        let run = Run {
            program: r"C:\Program Files\x\lazy-worker.exe".into(),
            args: vec!["shell".into(), "ab12".into()],
            env: vec![("KEY".into(), "lw_ab".into()), ("EMPTY".into(), String::new())],
            cwd: None,
            io: Io::Inherit,
        };
        assert_eq!(Session.render_line(&run).unwrap(), r"$env:KEY='lw_ab'; $env:EMPTY=''; & 'C:\Program Files\x\lazy-worker.exe' shell ab12");
        assert!(Session.render_line(&Run { args: vec!["a\"b".into()], ..run }).is_err());
    }

    #[test]
    fn the_command_path_has_the_folder_of_the_system_once() {
        let system = system_folder().to_string_lossy().to_lowercase();
        let found = Session.command_path().iter().filter(|folder| folder.to_string_lossy().trim_end_matches('\\').to_lowercase() == system).count();
        assert_eq!(found, 1);
    }

    #[test]
    fn a_command_is_found_by_its_bare_name() {
        assert!(Session.find_command("whoami").is_some_and(|path| path.is_absolute()));
        for name in ["", "no-such-command", r"..\whoami", "whoami.exe"] {
            assert_eq!(Session.find_command(name), None, "{name}");
        }
    }

    #[test]
    fn a_program_keeps_what_windows_needs_and_no_secret() {
        assert!(Session.keeps("Path") && Session.keeps("SYSTEMROOT"));
        assert!(!Session.keeps("OPENAI_API_KEY") && !Session.keeps("HTTPS_PROXY"));
    }
}
