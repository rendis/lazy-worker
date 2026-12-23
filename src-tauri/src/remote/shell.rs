//! The full shell, on both sides.
//!
//! On the target, a `Watch` follows the shell sessions and compares `~/.ssh/authorized_keys` before
//! and after, because a shell can leave a key behind; the helper there runs the shell in a terminal
//! of its own (`helper::shell_session`). On the controller, our program runs in a terminal
//! with a token that works once. The program runs no ssh: the app opens the shell on a connection of
//! its own and relays it (see `attach`).

use crate::{
    devices::KeysWarning,
    platform::{self, Io, Run, Setup, UserSession},
};
use std::{collections::HashMap, path::Path, sync::Mutex, time::Duration};

/// How often the file is compared while a shell is open.
pub const CHECK_EVERY: Duration = Duration::from_secs(60);
/// The warnings that are kept. Older ones go first.
const MAX_WARNINGS: usize = 20;

struct Session {
    name: String,
    count: usize,
}

#[derive(Default)]
struct State {
    sessions: HashMap<String, Session>,
    /// The hash of the lines that are not ours, when the first shell began or the last change was seen.
    baseline: Option<String>,
    warnings: Vec<KeysWarning>,
    next: u64,
}

/// Follows the open shell sessions and the changes of the foreign lines of `authorized_keys`.
#[derive(Default)]
pub struct Watch(Mutex<State>);

impl Watch {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Notes a change since the baseline: one warning for each device that has a shell now.
    /// Returns who was warned. `digest` is nothing when the file could not be read.
    fn compare(state: &mut State, digest: Option<&str>, time: u64) -> Vec<(String, String)> {
        let Some(digest) = digest else { return Vec::new() };
        if state.baseline.as_deref() == Some(digest) {
            return Vec::new();
        }
        let had = state.baseline.replace(digest.to_owned()).is_some();
        if !had || state.sessions.is_empty() {
            return Vec::new();
        }
        let mut warned: Vec<(String, String)> = state
            .sessions
            .iter()
            .map(|(peer, session)| (peer.clone(), session.name.clone()))
            .collect();
        warned.sort();
        for (peer, name) in &warned {
            state.next += 1;
            let id = state.next;
            state.warnings.push(KeysWarning {
                id,
                peer: peer.clone(),
                name: name.clone(),
                time,
            });
        }
        if state.warnings.len() > MAX_WARNINGS {
            let extra = state.warnings.len() - MAX_WARNINGS;
            state.warnings.drain(..extra);
        }
        warned
    }

    /// A shell session began. The first one takes the baseline. Returns who was warned by a change that came before it.
    pub fn started(&self, peer: &str, name: &str, digest: Option<&str>, time: u64) -> Vec<(String, String)> {
        let mut state = self.lock();
        let warned = Self::compare(&mut state, digest, time);
        if state.sessions.is_empty() {
            state.baseline = digest.map(str::to_owned);
        }
        let session = state.sessions.entry(peer.to_owned()).or_insert(Session {
            name: name.to_owned(),
            count: 0,
        });
        session.count += 1;
        warned
    }

    /// The periodic check. Returns who was warned.
    pub fn check(&self, digest: Option<&str>, time: u64) -> Vec<(String, String)> {
        let mut state = self.lock();
        Self::compare(&mut state, digest, time)
    }

    /// A shell session ended. The file is compared before the session is dropped. Returns who was warned.
    pub fn ended(&self, peer: &str, digest: Option<&str>, time: u64) -> Vec<(String, String)> {
        let mut state = self.lock();
        let warned = Self::compare(&mut state, digest, time);
        if let Some(session) = state.sessions.get_mut(peer) {
            session.count = session.count.saturating_sub(1);
            if session.count == 0 {
                state.sessions.remove(peer);
            }
        }
        if state.sessions.is_empty() {
            state.baseline = None;
        }
        warned
    }

    pub fn active(&self) -> bool {
        !self.lock().sessions.is_empty()
    }

    pub fn warnings(&self) -> Vec<KeysWarning> {
        self.lock().warnings.clone()
    }

    pub fn dismiss(&self, id: u64) {
        self.lock().warnings.retain(|warning| warning.id != id);
    }
}

/// What a terminal runs for a shell: this app's program, `shell`, the device, and a token that works once. See `attach`.
fn shell_launch(program: &Path, peer: &super::identity::DeviceId, token: &str) -> Run {
    Run { program: program.to_owned(), args: [super::attach::WORD, peer.as_str(), token].map(Into::into).to_vec(), env: Vec::new(), cwd: None, io: Io::Inherit }
}

/// The single line that a person can paste in any terminal to open the same shell. It holds our
/// program, the device, and a token that works once and for `attach::COPY_FOR`. No key, passphrase,
/// or ssh option is in it.
pub fn copy_command(program: &Path, peer: &super::identity::DeviceId, token: &str) -> Result<String, &'static str> {
    platform::user_session().render_own_line(&shell_launch(program, peer, token))
}

/// Opens the shell of one device in a terminal, which runs our program with a token that works once. The app opens
/// the connection for it.
pub fn open(program: &Path, peer: &super::identity::DeviceId, token: &str) -> Result<(), &'static str> {
    platform::terminal().open(&format!("shell-{}", peer.as_str()), &shell_launch(program, peer, token), Setup::Bare)
}

/// The command of an action as a terminal runs it: the login shell of the person and the command as one argument. It
/// has no variables, because a terminal has those of the person.
fn action_run(session: &dyn UserSession, command: &str) -> Result<Run, &'static str> {
    crate::actions::validate_command(command)?;
    Ok(Run { env: Vec::new(), io: Io::Inherit, ..session.shell_command(command, true) })
}

/// The line that runs an action's command the way an action runs. The command is the text the user typed.
/// It is local, never from a remote origin.
pub fn action_line(command: &str) -> Result<String, &'static str> {
    let session = platform::user_session();
    session.render_line(&action_run(&*session, command)?)
}

/// Opens a test of `command` in the terminal of the user, which stays open until a key.
pub fn test_in_terminal(command: &str) -> Result<(), &'static str> {
    platform::terminal().open("test", &action_run(&*platform::user_session(), command)?, Setup::Held)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::identity::DeviceId;

    #[test]
    fn a_test_and_a_line_of_an_action_run_its_command_as_an_action_does() {
        let session = crate::platform::fake::UserSession::default();
        let run = action_run(&session, "echo $HOME").unwrap();
        assert_eq!((run.args, run.env), (vec!["login".into(), "echo $HOME".into()], Vec::new()));
        // The same limits as the store.
        for bad in ["", "  \n", "a\0b", &"a".repeat(4 * 1024 + 1)] {
            assert_eq!(action_run(&session, bad), Err("actionInvalid"));
        }
        assert!(action_run(&session, &"a".repeat(4 * 1024)).is_ok());
    }

    #[test]
    fn the_copied_command_is_one_line_with_no_key_material() {
        let id = DeviceId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let program = Path::new("/Applications/Lazy Worker.app/Contents/MacOS/lazy-worker");
        let token = "cd".repeat(16);
        let line = copy_command(program, &id, &token).unwrap();
        assert!(line.contains("'/Applications/Lazy Worker.app/Contents/MacOS/lazy-worker'"), "{line}");
        assert!(line.trim_end_matches('\'').ends_with(&format!("shell {} {token}", id.as_str())), "{line}");
        assert!(!line.contains('\n') && !line.contains("rm -f") && !line.contains("exec"));
        // No key text, no ssh option, and the key file is never named.
        for word in ["PRIVATE KEY", "BEGIN", "ssh-ed25519", "id_", "-o", "ssh_config"] {
            assert!(!line.contains(word), "{word}");
        }
    }

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn a_change_while_a_shell_is_open_warns_once_and_names_the_device() {
        let watch = Watch::default();
        assert!(watch.started(A, "Studio", Some("h1"), 10).is_empty());
        assert!(watch.active());
        assert!(watch.check(Some("h1"), 20).is_empty());
        assert_eq!(watch.check(Some("h2"), 30), vec![(A.to_owned(), "Studio".to_owned())]);
        // The same file does not warn again.
        assert!(watch.check(Some("h2"), 40).is_empty());
        let warnings = watch.warnings();
        assert_eq!((warnings.len(), warnings[0].peer.as_str(), warnings[0].name.as_str(), warnings[0].time), (1, A, "Studio", 30));
        // A change that is found at the end counts too.
        assert_eq!(watch.ended(A, Some("h3"), 50).len(), 1);
        assert!(!watch.active());
        assert_eq!(watch.warnings().len(), 2);
        let id = watch.warnings()[0].id;
        watch.dismiss(id);
        assert_eq!(watch.warnings().len(), 1);
        // With no shell open, a change is not a finding, and a read that failed is never one.
        assert!(watch.check(Some("h9"), 60).is_empty());
        assert!(watch.started(B, "Mini", None, 70).is_empty());
        assert!(watch.check(None, 80).is_empty());
        assert_eq!(watch.warnings().len(), 1);
    }

    #[test]
    fn two_shells_share_one_baseline_and_both_devices_are_named() {
        let watch = Watch::default();
        watch.started(A, "Studio", Some("h1"), 1);
        // A change before the second shell starts is found first, for the first device only.
        assert_eq!(watch.started(B, "Mini", Some("h2"), 2), vec![(A.to_owned(), "Studio".to_owned())]);
        assert_eq!(watch.check(Some("h3"), 3).len(), 2);
        assert!(watch.ended(A, Some("h3"), 4).is_empty());
        assert!(watch.active());
        assert!(watch.ended(B, Some("h3"), 5).is_empty());
        assert!(!watch.active());
    }

    #[test]
    fn the_warnings_are_limited() {
        let watch = Watch::default();
        watch.started(A, "Studio", Some("0"), 0);
        for index in 1..=(MAX_WARNINGS + 5) {
            watch.check(Some(&index.to_string()), index as u64);
        }
        let warnings = watch.warnings();
        assert_eq!(warnings.len(), MAX_WARNINGS);
        assert_eq!(warnings.last().unwrap().time, (MAX_WARNINGS + 5) as u64);
    }
}
