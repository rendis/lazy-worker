//! The Linux adapter of `Processes`: `/proc` for the facts, and a process descriptor (`pidfd`) for the end of one.

use super::login;
use crate::platform::{unix, Code, ExitWatch, ProcessId, ProcessIdentity, ProcessInfo, ProcessOwner, Processes, UserId};
use std::{
    ffi::{OsStr, OsString},
    fs, io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    path::{Path, PathBuf},
    sync::Arc,
};

/// The code of a process that cannot be watched, such as one that is gone.
const WATCH_UNAVAILABLE: Code = "runForProcessUnavailable";

pub fn adapter() -> Arc<dyn Processes> {
    Arc::new(Proc)
}

struct Proc;

/// How many processes above one are read to find an sshd of this user.
const MAX_ABOVE: usize = 6;

/// One file of a process under `/proc`.
fn read(pid: ProcessId, file: &str) -> Option<Vec<u8>> {
    fs::read(format!("/proc/{}/{file}", pid.0)).ok()
}

/// What `/proc/<pid>/stat` says of a process.
#[derive(Debug, PartialEq)]
struct Stat {
    name: String,
    state: u8,
    parent: u32,
    session: u32,
    /// In clock ticks since the device started.
    started: u64,
}

/// `pid (name) state parent group session ...`. The name may hold spaces and parentheses, so the last one ends it.
fn parse_stat(data: &[u8]) -> Option<Stat> {
    let open = data.iter().position(|&byte| byte == b'(')?;
    let close = data.iter().rposition(|&byte| byte == b')')?;
    let name = String::from_utf8_lossy(data.get(open + 1..close)?).into_owned();
    let rest = std::str::from_utf8(data.get(close + 1..)?).ok()?;
    // The state is field 3 of the manual (proc_pid_stat), so field n is word n - 3 here.
    let words: Vec<&str> = rest.split_ascii_whitespace().collect();
    Some(Stat {
        name,
        state: *words.first()?.as_bytes().first()?,
        parent: words.get(1)?.parse().ok()?,
        session: words.get(3)?.parse().unwrap_or(0),
        started: words.get(19)?.parse().ok()?,
    })
}

fn uid_of(pid: ProcessId) -> Option<u32> {
    fs::metadata(format!("/proc/{}", pid.0)).ok().map(|facts| facts.uid())
}

/// Words that each end with a zero.
fn words(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    data.strip_suffix(b"\0").unwrap_or(data).split(|&byte| byte == 0)
}

/// Every process of the device.
pub fn all() -> impl Iterator<Item = ProcessId> {
    let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
    entries.filter_map(|entry| entry.file_name().to_str()?.parse().ok()).map(ProcessId)
}

/// The arguments in the command line of a process. Chromium, and so the apps made with it, writes its own again as one
/// text with spaces.
fn arguments_in(line: &[u8], program: Option<&Path>) -> Vec<OsString> {
    let mut words = words(line);
    let first = words.next().unwrap_or_default();
    let rest: Vec<&[u8]> = words.collect();
    let joined = program.and_then(|program| first.strip_prefix(program.as_os_str().as_bytes())?.strip_prefix(b" "));
    let words = match joined {
        Some(joined) if rest.iter().all(|word| word.is_empty()) => joined.split(|byte| *byte == b' ').filter(|word| !word.is_empty()).collect(),
        _ => rest,
    };
    words.into_iter().map(|word| OsStr::from_bytes(word).to_os_string()).collect()
}

impl Processes for Proc {
    fn list_own(&self) -> Vec<ProcessInfo> {
        all().filter_map(|pid| self.info(pid)).collect()
    }

    /// One process of this user, or nothing when it is gone or belongs to someone else. The kernel gives the folder of a
    /// process to root while the process hides its memory, as an agent of keys does, so the user comes from `status`.
    fn info(&self, pid: ProcessId) -> Option<ProcessInfo> {
        let owner = self.owner(pid)?;
        if owner.user != unix::local::this_user() {
            return None;
        }
        // One that ended and waits for its parent runs no more.
        let stat = parse_stat(&read(pid, "stat")?).filter(|stat| !matches!(stat.state, b'Z' | b'X'))?;
        // The kernel cuts the name of `stat` at 15 bytes, so the file of the program gives it when it can be read.
        let name = self.program(pid).and_then(|program| Some(program.file_name()?.to_string_lossy().into_owned()));
        Some(ProcessInfo {
            pid,
            parent: ProcessId(stat.parent),
            session: ProcessId(stat.session),
            started: (stat.started, 0),
            name: name.unwrap_or(stat.name),
        })
    }

    fn owner(&self, pid: ProcessId) -> Option<ProcessOwner> {
        let status = read(pid, "status")?;
        let (parent, uid) = parse_status(&String::from_utf8_lossy(&status))?;
        Some(ProcessOwner { parent: ProcessId(parent), user: unix::local::user(uid) })
    }

    /// The program file of a process, as the kernel knows it. A file that an update replaced has ` (deleted)` after its
    /// name, so it is never taken for the new one.
    fn program(&self, pid: ProcessId) -> Option<PathBuf> {
        fs::read_link(format!("/proc/{}/exe", pid.0)).ok()
    }

    /// A process could change them only by writing over its own memory.
    fn arguments(&self, pid: ProcessId) -> Option<Vec<OsString>> {
        let data = read(pid, "cmdline").filter(|data| !data.is_empty())?;
        Some(arguments_in(&data, self.program(pid).as_deref()))
    }

    /// The process that started it chose that environment.
    fn environment(&self, pid: ProcessId, name: &str) -> Option<Vec<OsString>> {
        let data = read(pid, "environ")?;
        let prefix = format!("{name}=");
        Some(
            words(&data)
                .filter_map(|word| word.strip_prefix(prefix.as_bytes()))
                .map(|value| OsStr::from_bytes(value).to_os_string())
                .collect(),
        )
    }

    fn alive(&self, process: &ProcessIdentity) -> bool {
        self.info(process.pid).is_some_and(|info| info.started == process.started)
    }

    fn exists(&self, pid: ProcessId) -> bool {
        unix::process::exists(pid)
    }

    fn watch_exit(&self, pid: ProcessId) -> Result<Box<dyn ExitWatch>, Code> {
        Ok(Box::new(Exit::watch(pid)?))
    }

    /// The kernel hides the program of a process of root, so the walk up to sshd proves nothing here. The login manager
    /// does: PAM opens a session for each login that the system sshd accepts, in a control group that only root fills.
    fn ssh_servers(&self, pid: ProcessId) -> Vec<UserId> {
        let ours = unix::local::this_user();
        let mut found = Vec::new();
        let mut above = self.owner(pid).map(|owner| owner.parent);
        for _ in 0..MAX_ABOVE {
            let Some(owner) = above.filter(|pid| pid.0 > 1).and_then(|pid| self.owner(pid)).filter(|owner| owner.user == ours) else { break };
            let name = above.and_then(|pid| parse_stat(&read(pid, "stat")?)).map(|stat| stat.name);
            if name.is_some_and(|name| matches!(name.as_str(), "sshd" | "sshd-session")) {
                found.push(ours.clone());
            }
            above = Some(owner.parent);
        }
        if read(pid, "cgroup").and_then(|groups| session_of(&String::from_utf8_lossy(&groups))).is_some_and(|session| login::is_ssh(&session)) {
            found.push(unix::local::system_user());
        }
        found
    }

    fn own_session(&self) -> Option<ProcessId> {
        unix::process::own_session()
    }
}

/// The login session in `/proc/<pid>/cgroup`: `0::/user.slice/user-1000.slice/session-137.scope`. The scope must stand
/// right under the slice of the user, where only the login manager makes one. What the user starts by themselves goes
/// under `user@1000.service`, and there they may give a group any name.
fn session_of(groups: &str) -> Option<String> {
    let path = groups.lines().find_map(|line| line.strip_prefix("0::"))?;
    let mut parts = path.strip_prefix("/user.slice/")?.split('/');
    parts.next()?.strip_prefix("user-")?.strip_suffix(".slice")?;
    let id = parts.next()?.strip_prefix("session-")?.strip_suffix(".scope")?;
    (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric())).then(|| id.to_owned())
}

/// The parent and the effective user in `/proc/<pid>/status`.
fn parse_status(status: &str) -> Option<(u32, u32)> {
    let field = |name: &str| status.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'));
    let parent = field("PPid")?.trim().parse().ok()?;
    let uid = field("Uid")?.split_ascii_whitespace().nth(1)?.parse().ok()?;
    Some((parent, uid))
}

/// A descriptor of one process, which the kernel never gives to a later one. It can be read once the process ended.
struct Exit(OwnedFd);

impl Exit {
    fn watch(pid: ProcessId) -> Result<Self, Code> {
        let pid = unix::process::pid_t(pid).ok_or(WATCH_UNAVAILABLE)?;
        // SAFETY: `pidfd_open` takes a process id and no flags, and returns a new descriptor.
        let descriptor = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        let descriptor = i32::try_from(descriptor).ok().filter(|fd| *fd >= 0).ok_or(WATCH_UNAVAILABLE)?;
        // SAFETY: the descriptor is new and nothing else owns it.
        Ok(Self(unsafe { OwnedFd::from_raw_fd(descriptor) }))
    }
}

impl ExitWatch for Exit {
    fn running(&mut self) -> Result<bool, Code> {
        let mut watched = libc::pollfd { fd: self.0.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid entry, and no wait.
        match unsafe { libc::poll(&mut watched, 1, 0) } {
            0 => Ok(true),
            1 if watched.revents & libc::POLLIN != 0 => Ok(false),
            _ if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => Ok(true),
            _ => Err(WATCH_UNAVAILABLE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_name_with_spaces_and_parentheses() {
        let line = b"42 (a) (b c) S 7 42 40 0 -1 4194304 1 2 3 4 5 6 7 8 20 0 1 0 98765 1000 2\n";
        assert_eq!(parse_stat(line), Some(Stat { name: "a) (b c".into(), state: b'S', parent: 7, session: 40, started: 98765 }));
        assert_eq!(parse_stat(b"42 (a) S 7"), None);
        assert_eq!(parse_stat(b""), None);
    }

    #[test]
    fn reads_the_parent_and_the_effective_user() {
        assert_eq!(parse_status("Name:\tsu\nPPid:\t12\nTracerPid:\t0\nUid:\t1000\t0\t0\t0\n"), Some((12, 0)));
        assert_eq!(parse_status("Name:\tsu\n"), None);
    }

    #[test]
    fn only_a_session_of_the_login_manager_counts() {
        let of = |path: &str| session_of(&format!("0::{path}\n"));
        assert_eq!(of("/user.slice/user-1000.slice/session-137.scope").as_deref(), Some("137"));
        assert_eq!(of("/user.slice/user-1000.slice/session-c2.scope/below").as_deref(), Some("c2"));
        assert_eq!(of("/user.slice/user-1000.slice/user@1000.service/session-137.scope"), None);
        assert_eq!(of("/user.slice/user-1000.slice/user@1000.service/app.slice/session-137.scope"), None);
        assert_eq!(of("/system.slice/session-1.scope"), None);
        assert_eq!(of("/user.slice/user-1000.slice/session-../x.scope"), None);
    }

    #[test]
    fn the_arguments_are_found_in_a_line_that_the_app_wrote_again() {
        let read = |line: &[u8]| arguments_in(line, Some(Path::new("/usr/lib/a b/app")));
        assert_eq!(read(b"/usr/lib/a b/app\0--one=1\0two words\0"), ["--one=1", "two words"]);
        assert_eq!(read(b"/usr/lib/a b/app --one=1 --two  \0"), ["--one=1", "--two"]);
        assert!(read(b"/usr/lib/a b/app\0").is_empty());
        assert!(read(b"app --one\0").is_empty());
    }
}
