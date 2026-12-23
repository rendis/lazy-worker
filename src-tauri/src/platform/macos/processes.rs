//! The macOS adapter of `Processes`: libproc for the facts, `KERN_PROCARGS2` for the arguments and
//! the environment a process started with, and a kqueue (`EVFILT_PROC`) for the end of one.

use crate::platform::{unix::{self, process::pid_t}, Code, ExitWatch, ProcessId, ProcessIdentity, ProcessInfo, ProcessOwner, Processes, UserId};
use std::{
    ffi::{OsStr, OsString},
    io,
    mem::{size_of, zeroed},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
    ptr,
    sync::Arc,
};

/// The code of a process that cannot be watched, such as one that is gone.
const WATCH_UNAVAILABLE: Code = "runForProcessUnavailable";

pub fn adapter() -> Arc<dyn Processes> {
    Arc::new(Libproc)
}

struct Libproc;

/// The programs of sshd. It runs a forced command under its session process: `sshd-session` from OpenSSH 9.8, `sshd`
/// itself before (macOS 12 to 14).
const SSHD: [&str; 2] = ["/usr/libexec/sshd-session", "/usr/sbin/sshd"];
/// How many processes above one are read to find its sshd. The helper sits at most a shell and a session process below
/// the sshd of the system.
const MAX_ABOVE: usize = 6;

/// The users of the sshd processes in `above`, from the nearest process up. Each process on the way must be ours: a
/// process of this user cannot put itself under a root one, so only a login that sshd accepted gets to it.
fn ssh_servers(above: impl Iterator<Item = (UserId, PathBuf)>, ours: &UserId) -> Vec<UserId> {
    let mut found = Vec::new();
    for (user, program) in above {
        let foreign = user != *ours;
        if SSHD.iter().any(|sshd| program == Path::new(sshd)) {
            found.push(user);
        }
        if foreign {
            break;
        }
    }
    found
}

/// A C string in a fixed buffer, up to its end mark.
fn text(chars: &[libc::c_char]) -> String {
    let bytes: Vec<u8> = chars.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Processes for Libproc {
    fn list_own(&self) -> Vec<ProcessInfo> {
        // SAFETY: a null buffer asks only for the count.
        let count = unsafe { libc::proc_listallpids(ptr::null_mut(), 0) };
        let Ok(count) = usize::try_from(count) else { return Vec::new() };
        // Room for processes that start between the two calls.
        let mut pids: Vec<libc::pid_t> = vec![0; count + 64];
        let Ok(bytes) = libc::c_int::try_from(pids.len() * size_of::<libc::pid_t>()) else { return Vec::new() };
        // SAFETY: the buffer holds `bytes` bytes and outlives the call.
        let found = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
        pids.truncate(usize::try_from(found).unwrap_or(0).min(pids.len()));
        pids.into_iter()
            .filter_map(|pid| u32::try_from(pid).ok().filter(|pid| *pid > 0))
            .filter_map(|pid| self.info(ProcessId(pid)))
            .collect()
    }

    /// One process of this user, or nothing when it is gone or belongs to someone else.
    fn info(&self, pid: ProcessId) -> Option<ProcessInfo> {
        let pid = pid_t(pid)?;
        // SAFETY: `geteuid` takes no arguments.
        let uid = unsafe { libc::geteuid() };
        let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // SAFETY: the struct is plain data, so all zeros is a valid value.
        let mut info: libc::proc_bsdinfo = unsafe { zeroed() };
        // SAFETY: the buffer is one `proc_bsdinfo` and outlives the call.
        let got = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size)
        };
        if got != size || info.pbi_uid != uid {
            return None;
        }
        // SAFETY: `getsid` takes a process id.
        let sid = unsafe { libc::getsid(pid) };
        Some(ProcessInfo {
            pid: ProcessId(pid as u32),
            parent: ProcessId(info.pbi_ppid),
            // A process that ended between the two calls has no session (-1).
            session: ProcessId(u32::try_from(sid).unwrap_or(0)),
            started: (info.pbi_start_tvsec, info.pbi_start_tvusec),
            name: text(&info.pbi_name),
        })
    }

    /// The kernel gives this short record for every process, where the full one (`info`) is only
    /// for our own.
    fn owner(&self, pid: ProcessId) -> Option<ProcessOwner> {
        let pid = pid_t(pid)?;
        let size = size_of::<libc::proc_bsdshortinfo>() as libc::c_int;
        // SAFETY: the struct is plain data, so all zeros is a valid value.
        let mut info: libc::proc_bsdshortinfo = unsafe { zeroed() };
        // SAFETY: the buffer is one `proc_bsdshortinfo` and outlives the call.
        let got = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDT_SHORTBSDINFO, 0, (&mut info as *mut libc::proc_bsdshortinfo).cast(), size)
        };
        (got == size).then(|| ProcessOwner { parent: ProcessId(info.pbsi_ppid), user: unix::local::user(info.pbsi_uid) })
    }

    /// The program file of a process, as the kernel knows it.
    fn program(&self, pid: ProcessId) -> Option<PathBuf> {
        let pid = pid_t(pid)?;
        let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: the buffer holds the size given, and outlives the call.
        let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
        let length = usize::try_from(length).ok().filter(|length| *length > 0)?;
        Some(PathBuf::from(OsStr::from_bytes(&buffer[..length])))
    }

    /// The kernel keeps them from the start; a process could only change them by writing over its
    /// own memory.
    fn arguments(&self, pid: ProcessId) -> Option<Vec<OsString>> {
        parse_arguments(&procargs(pid_t(pid)?)?)
    }

    /// The process that started it chose that environment.
    fn environment(&self, pid: ProcessId, name: &str) -> Option<Vec<OsString>> {
        parse_environment(&procargs(pid_t(pid)?)?, name)
    }

    fn alive(&self, process: &ProcessIdentity) -> bool {
        self.info(process.pid).is_some_and(|info| info.started == process.started)
    }

    fn exists(&self, pid: ProcessId) -> bool {
        unix::process::exists(pid)
    }

    fn watch_exit(&self, pid: ProcessId) -> Result<Box<dyn ExitWatch>, Code> {
        Ok(Box::new(Exit::watch(pid.0)?))
    }

    fn ssh_servers(&self, pid: ProcessId) -> Vec<UserId> {
        let mut parent = self.owner(pid).map(|owner| owner.parent);
        let above = std::iter::from_fn(|| {
            let pid = parent.filter(|pid| pid.0 > 1)?;
            // A process above that is gone or hidden ends the walk.
            let (owner, program) = (self.owner(pid)?, self.program(pid)?);
            parent = Some(owner.parent);
            Some((owner.user, program))
        });
        ssh_servers(above.take(MAX_ABOVE), &unix::local::this_user())
    }

    fn own_session(&self) -> Option<ProcessId> {
        unix::process::own_session()
    }
}

/// What `KERN_PROCARGS2` keeps of a process: its argument count, program path, arguments, and
/// environment, as it started.
fn procargs(pid: libc::pid_t) -> Option<Vec<u8>> {
    let mut max: libc::c_int = 0;
    let mut length = size_of::<libc::c_int>();
    let mut name = [libc::CTL_KERN, libc::KERN_ARGMAX];
    // SAFETY: `max` and `length` are valid for writes, and no new value is set.
    let got = unsafe { libc::sysctl(name.as_mut_ptr(), 2, (&mut max as *mut libc::c_int).cast(), &mut length, ptr::null_mut(), 0) };
    let size = usize::try_from(max).ok().filter(|_| got == 0)?;
    let mut buffer = vec![0u8; size];
    let mut length = size;
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    // SAFETY: the buffer holds `length` bytes and outlives the call, and no new value is set.
    let got = unsafe { libc::sysctl(name.as_mut_ptr(), 3, buffer.as_mut_ptr().cast(), &mut length, ptr::null_mut(), 0) };
    if got != 0 {
        return None;
    }
    buffer.truncate(length);
    Some(buffer)
}

/// The count of the arguments, the program path, its padding, then each argument, then each
/// variable of the environment up to an empty word. What follows is the system's own (`apple[]`).
fn words(data: &[u8]) -> Option<(usize, impl Iterator<Item = &[u8]>)> {
    let count = usize::try_from(i32::from_ne_bytes(data.get(..4)?.try_into().ok()?)).ok()?;
    let words = data[4..].split(|&byte| byte == 0).skip(1).skip_while(|word| word.is_empty());
    Some((count, words))
}

fn parse_arguments(data: &[u8]) -> Option<Vec<OsString>> {
    let (count, mut words) = words(data)?;
    let mut found = Vec::with_capacity(count.saturating_sub(1));
    for index in 0..count {
        let word = words.next()?;
        if index > 0 {
            found.push(OsStr::from_bytes(word).to_os_string());
        }
    }
    Some(found)
}

fn parse_environment(data: &[u8], name: &str) -> Option<Vec<OsString>> {
    let (count, mut words) = words(data)?;
    for _ in 0..count {
        words.next()?;
    }
    let prefix = format!("{name}=");
    Some(
        words
            .take_while(|word| !word.is_empty())
            .filter_map(|word| word.strip_prefix(prefix.as_bytes()))
            .map(|value| OsStr::from_bytes(value).to_os_string())
            .collect(),
    )
}

// Layout and values from Darwin's sys/event.h.
#[repr(C)]
struct Kevent {
    ident: u64,
    filter: i16,
    flags: u16,
    fflags: u32,
    data: i64,
    udata: u64,
    ext: [u64; 2],
}

const EVFILT_PROC: i16 = -5;
const EV_ADD: u16 = 0x0001;
const NOTE_EXIT: u32 = 0x8000_0000;
const KEVENT_FLAG_IMMEDIATE: libc::c_uint = 0x000001;

extern "C" {
    fn kevent64(
        queue: libc::c_int,
        changes: *const Kevent,
        change_count: libc::c_int,
        events: *mut Kevent,
        event_count: libc::c_int,
        flags: libc::c_uint,
        timeout: *const libc::c_void,
    ) -> libc::c_int;
}

/// A kqueue that reports when a process exits, without signaling it.
struct Exit(OwnedFd);

impl Exit {
    fn watch(pid: u32) -> Result<Self, Code> {
        // SAFETY: kqueue has no arguments and returns a new owned descriptor on success.
        let queue = unsafe { libc::kqueue() };
        if queue < 0 {
            return Err(WATCH_UNAVAILABLE);
        }
        // SAFETY: Ownership of the new descriptor passes to OwnedFd.
        let queue = unsafe { OwnedFd::from_raw_fd(queue) };
        let change = Kevent { ident: pid.into(), filter: EVFILT_PROC, flags: EV_ADD, fflags: NOTE_EXIT, data: 0, udata: 0, ext: [0; 2] };
        // SAFETY: The change list has one valid entry. There is no output list or timeout.
        let registered =
            unsafe { kevent64(queue.as_raw_fd(), &change, 1, ptr::null_mut(), 0, KEVENT_FLAG_IMMEDIATE, ptr::null()) };
        if registered < 0 {
            return Err(WATCH_UNAVAILABLE);
        }
        Ok(Self(queue))
    }
}

impl ExitWatch for Exit {
    fn running(&mut self) -> Result<bool, Code> {
        // SAFETY: The output list has space for one event. There is no change list or timeout.
        let ready = unsafe {
            kevent64(
                self.0.as_raw_fd(),
                ptr::null(),
                0,
                std::mem::MaybeUninit::<Kevent>::uninit().as_mut_ptr(),
                1,
                KEVENT_FLAG_IMMEDIATE,
                ptr::null(),
            )
        };
        match ready {
            0 => Ok(true),
            1 => Ok(false),
            _ if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => Ok(true),
            _ => Err(WATCH_UNAVAILABLE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    fn me() -> ProcessId {
        ProcessId(std::process::id())
    }

    #[test]
    fn the_table_holds_this_process_and_its_parent() {
        let table = Libproc.list_own();
        let entry = table.iter().find(|process| process.pid == me()).expect("this process is listed");
        // SAFETY: `getppid` takes no arguments.
        assert_eq!(entry.parent, ProcessId(unsafe { libc::getppid() } as u32));
        assert!(!entry.name.is_empty());
        // A test is never the leader of its session, so it never ends a whole session.
        assert_eq!(Libproc.own_session(), None);
        let identity = ProcessIdentity { pid: me(), started: entry.started };
        assert!(Libproc.alive(&identity));
        assert!(!Libproc.alive(&ProcessIdentity { started: (entry.started.0 + 1, entry.started.1), ..identity }));
    }

    #[test]
    fn a_process_of_another_user_has_an_owner_but_no_info() {
        let launchd = Libproc.owner(ProcessId(1)).expect("a root process is read too");
        assert_eq!(launchd.user, unix::local::system_user());
        assert!(Libproc.info(ProcessId(1)).is_none());
        assert!(Libproc.exists(ProcessId(1)), "EPERM still means it exists");
        assert!(!Libproc.exists(ProcessId(0)), "0 names a group, never a process");
        assert!(!Libproc.exists(ProcessId(u32::MAX)));
    }

    #[test]
    fn a_login_of_the_system_sshd_has_only_processes_of_ours_below_it() {
        let user = |uid: u32| unix::local::user(uid);
        let (me, root) = (501, 0);
        let of = |above: &[(u32, &str)]| ssh_servers(above.iter().map(|(uid, program)| (user(*uid), PathBuf::from(program))), &user(me));
        assert_eq!(of(&[(me, SSHD[0]), (root, SSHD[0])]), [user(me), user(root)]);
        // A login shell that did not exec the command, and the sshd of macOS 12 to 14.
        assert_eq!(of(&[(me, "/bin/bash"), (me, SSHD[0]), (root, SSHD[0])]).last(), Some(&user(root)));
        assert_eq!(of(&[(me, SSHD[1]), (root, SSHD[1])]).last(), Some(&user(root)));
        // A terminal, an sshd that the user started, an sshd of the system put under a process of the user, and nothing above.
        assert!(of(&[(me, "/bin/zsh"), (root, "/usr/bin/login")]).is_empty());
        assert_eq!(of(&[(me, SSHD[0]), (me, SSHD[1]), (me, "/bin/zsh")]), [user(me), user(me)]);
        assert!(of(&[(me, "/tmp/evil"), (root, "/sbin/launchd"), (root, SSHD[0])]).is_empty());
        assert!(of(&[]).is_empty());
    }

    /// The layout of `KERN_PROCARGS2`: the count, the program path and its padding, the arguments,
    /// the environment up to an empty word, and the system's own words after it.
    #[test]
    fn reads_the_arguments_and_the_environment_a_process_started_with() {
        let mut data = 3i32.to_ne_bytes().to_vec();
        data.extend_from_slice(b"/bin/app\0\0\0\0app\0remote\0--peer\0HOME=/h\0SSH_USER_AUTH=/tmp/a\0X=SSH_USER_AUTH=/b\0SSH_USER_AUTH=/tmp/c\0\0SSH_USER_AUTH=/apple\0");
        let os = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(parse_arguments(&data), Some(os(&["remote", "--peer"])));
        assert_eq!(parse_environment(&data, "SSH_USER_AUTH"), Some(os(&["/tmp/a", "/tmp/c"])));
        assert_eq!(parse_environment(&data, "HOME"), Some(os(&["/h"])));
        assert_eq!(parse_environment(&data, "NONE"), Some(Vec::new()));
        // Fewer words than the count says, and a buffer too short for the count.
        let mut short = 9i32.to_ne_bytes().to_vec();
        short.extend_from_slice(b"/bin/app\0app\0");
        assert_eq!(parse_arguments(&short), None);
        assert_eq!(parse_environment(&short, "HOME"), None);
        assert_eq!(parse_environment(&[1, 0], "HOME"), None);
    }

    #[test]
    fn the_kernel_gives_the_environment_and_the_program_of_this_process() {
        let home = Libproc.environment(me(), "HOME").unwrap();
        assert_eq!(home.first(), std::env::var_os("HOME").as_ref());
        assert_eq!(Libproc.program(me()), std::env::current_exe().ok().and_then(|exe| exe.canonicalize().ok()));
        assert_eq!(Libproc.arguments(me()), Some(std::env::args_os().skip(1).collect()));
    }

    #[test]
    fn the_exit_watch_reports_the_end_without_signaling_the_process() {
        let mut child = crate::spawn::command("/bin/cat").stdin(Stdio::piped()).spawn().unwrap();
        let mut watch = Libproc.watch_exit(ProcessId(child.id())).unwrap();
        assert_eq!(watch.running(), Ok(true));
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        assert_eq!(watch.running(), Ok(false));
        assert_eq!(Libproc.watch_exit(ProcessId(i32::MAX as u32)).err(), Some(WATCH_UNAVAILABLE));
    }
}
