//! The processes that a shell session leaves behind.
//!
//! A shell with job control puts each background job in a process group of its own, and a job can
//! make a session of its own with `setsid`. Ending the shell's group misses those. The helper
//! therefore follows every descendant of the shell while the session runs, and when the helper
//! leads a session of its own (sshd made it for this connection), every process of that session.
//! A program that detaches twice (it forks, makes a session, and its parent exits before the next
//! look) or that asks launchd to start it can still stay. Only processes of this user are seen.

use std::collections::HashMap;

/// One process of this user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Process {
    pub pid: i32,
    pub ppid: i32,
    pub sid: i32,
    /// When it started, so a process id that the system gives again is not taken for the old one.
    pub start: (u64, u64),
}

/// The processes of this user, now. Empty where the system gives no list.
#[cfg(target_os = "macos")]
pub fn table() -> Vec<Process> {
    use std::mem::size_of;
    // SAFETY: a null buffer asks only for the count.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let Ok(count) = usize::try_from(count) else { return Vec::new() };
    // Room for processes that start between the two calls.
    let mut pids: Vec<libc::pid_t> = vec![0; count + 64];
    let Ok(bytes) = libc::c_int::try_from(pids.len() * size_of::<libc::pid_t>()) else { return Vec::new() };
    // SAFETY: the buffer holds `bytes` bytes and outlives the call.
    let found = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(usize::try_from(found).unwrap_or(0).min(pids.len()));
    pids.into_iter().filter(|&pid| pid > 0).filter_map(info).collect()
}

/// One process of this user, or nothing when it is gone or belongs to someone else.
#[cfg(target_os = "macos")]
pub fn info(pid: i32) -> Option<Process> {
    use std::mem::{size_of, zeroed};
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
    Some(Process {
        pid,
        ppid: i32::try_from(info.pbi_ppid).ok()?,
        sid,
        start: (info.pbi_start_tvsec, info.pbi_start_tvusec),
    })
}

/// The program file of a process, as the kernel knows it.
#[cfg(target_os = "macos")]
pub fn program(pid: i32) -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer holds the size given, and outlives the call.
    let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    let length = usize::try_from(length).ok().filter(|length| *length > 0)?;
    Some(std::path::PathBuf::from(std::ffi::OsStr::from_bytes(&buffer[..length])))
}

/// The parent and the user of any process, of this user or another one. The kernel gives this
/// short record for every process, where the full one (`info`) is only for our own.
#[cfg(target_os = "macos")]
pub fn owner(pid: i32) -> Option<(i32, u32)> {
    use std::mem::{size_of, zeroed};
    let size = size_of::<libc::proc_bsdshortinfo>() as libc::c_int;
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut info: libc::proc_bsdshortinfo = unsafe { zeroed() };
    // SAFETY: the buffer is one `proc_bsdshortinfo` and outlives the call.
    let got = unsafe {
        libc::proc_pidinfo(pid, libc::PROC_PIDT_SHORTBSDINFO, 0, (&mut info as *mut libc::proc_bsdshortinfo).cast(), size)
    };
    (got == size).then_some((i32::try_from(info.pbsi_ppid).ok()?, info.pbsi_uid))
}

/// The arguments that a process of this user was started with, after its program name. The kernel
/// keeps them from the start; a process could only change them by writing over its own memory.
#[cfg(target_os = "macos")]
pub fn arguments(pid: i32) -> Option<Vec<std::ffi::OsString>> {
    parse_arguments(&procargs(pid)?)
}

/// Each value of the variable `name` in the environment that a process of this user was started
/// with, in order. The process that started it chose that environment.
#[cfg(target_os = "macos")]
pub fn environment(pid: i32, name: &str) -> Option<Vec<std::ffi::OsString>> {
    parse_environment(&procargs(pid)?, name)
}

/// What `KERN_PROCARGS2` keeps of a process: its argument count, program path, arguments, and
/// environment, as it started.
#[cfg(target_os = "macos")]
fn procargs(pid: i32) -> Option<Vec<u8>> {
    let mut max: libc::c_int = 0;
    let mut length = std::mem::size_of::<libc::c_int>();
    let mut name = [libc::CTL_KERN, libc::KERN_ARGMAX];
    // SAFETY: `max` and `length` are valid for writes, and no new value is set.
    let got = unsafe { libc::sysctl(name.as_mut_ptr(), 2, (&mut max as *mut libc::c_int).cast(), &mut length, std::ptr::null_mut(), 0) };
    let size = usize::try_from(max).ok().filter(|_| got == 0)?;
    let mut buffer = vec![0u8; size];
    let mut length = size;
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    // SAFETY: the buffer holds `length` bytes and outlives the call, and no new value is set.
    let got = unsafe { libc::sysctl(name.as_mut_ptr(), 3, buffer.as_mut_ptr().cast(), &mut length, std::ptr::null_mut(), 0) };
    if got != 0 {
        return None;
    }
    buffer.truncate(length);
    Some(buffer)
}

/// The count of the arguments, the program path, its padding, then each argument, then each
/// variable of the environment up to an empty word. What follows is the system's own (`apple[]`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn words(data: &[u8]) -> Option<(usize, impl Iterator<Item = &[u8]>)> {
    let count = usize::try_from(i32::from_ne_bytes(data.get(..4)?.try_into().ok()?)).ok()?;
    let words = data[4..].split(|&byte| byte == 0).skip(1).skip_while(|word| word.is_empty());
    Some((count, words))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_arguments(data: &[u8]) -> Option<Vec<std::ffi::OsString>> {
    use std::os::unix::ffi::OsStrExt;
    let (count, mut words) = words(data)?;
    let mut found = Vec::with_capacity(count.saturating_sub(1));
    for index in 0..count {
        let word = words.next()?;
        if index > 0 {
            found.push(std::ffi::OsStr::from_bytes(word).to_os_string());
        }
    }
    Some(found)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_environment(data: &[u8], name: &str) -> Option<Vec<std::ffi::OsString>> {
    use std::os::unix::ffi::OsStrExt;
    let (count, mut words) = words(data)?;
    for _ in 0..count {
        words.next()?;
    }
    let prefix = format!("{name}=");
    Some(
        words
            .take_while(|word| !word.is_empty())
            .filter_map(|word| word.strip_prefix(prefix.as_bytes()))
            .map(|value| std::ffi::OsStr::from_bytes(value).to_os_string())
            .collect(),
    )
}

#[cfg(not(target_os = "macos"))]
pub fn info(_pid: i32) -> Option<Process> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn owner(_pid: i32) -> Option<(i32, u32)> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn arguments(_pid: i32) -> Option<Vec<std::ffi::OsString>> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn environment(_pid: i32, _name: &str) -> Option<Vec<std::ffi::OsString>> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn program(_pid: i32) -> Option<std::path::PathBuf> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn table() -> Vec<Process> {
    Vec::new()
}

/// The descendants of `root` in a table, not counting `root`.
fn descendants(table: &[Process], root: i32) -> Vec<Process> {
    let mut found: Vec<Process> = Vec::new();
    let mut parents = vec![root];
    while let Some(parent) = parents.pop() {
        for process in table.iter().filter(|process| process.ppid == parent && process.pid != root) {
            if !found.iter().any(|seen| seen.pid == process.pid) {
                found.push(*process);
                parents.push(process.pid);
            }
        }
    }
    found
}

/// The processes that a session follows. It looks at the table from time to time while the shell
/// runs, so a job whose parent exits is still known by its id and start time.
#[derive(Default)]
pub struct Tracked {
    known: HashMap<i32, (u64, u64)>,
}

impl Tracked {
    /// Adds every descendant of `shell` in `table`.
    pub fn scan(&mut self, table: &[Process], shell: i32) {
        for process in descendants(table, shell) {
            self.known.insert(process.pid, process.start);
        }
    }

    /// What to end, from a fresh `table`: each known process that still runs with its start time,
    /// each descendant of `shell`, and, when `session` is given, each other process of that session.
    /// Never `me` or a parent of `me`.
    pub fn targets(&mut self, table: &[Process], shell: i32, me: i32, session: Option<i32>) -> Vec<i32> {
        self.scan(table, shell);
        let mut keep = vec![me];
        let mut current = me;
        while let Some(parent) = table.iter().find(|process| process.pid == current).map(|process| process.ppid) {
            if parent <= 1 || keep.contains(&parent) {
                break;
            }
            keep.push(parent);
            current = parent;
        }
        let mut targets: Vec<i32> = table
            .iter()
            .filter(|process| {
                self.known.get(&process.pid) == Some(&process.start) || session.is_some_and(|sid| process.sid == sid)
            })
            .map(|process| process.pid)
            .filter(|pid| *pid > 1 && !keep.contains(pid) && *pid != shell)
            .collect();
        targets.sort_unstable();
        targets.dedup();
        targets
    }
}

/// The session of this process, when this process leads it. sshd makes a new session for each
/// connection with a terminal, and the helper leads it, so every process in it belongs to this
/// connection. Anywhere else, such as a test, the session is shared, and nothing is said.
pub fn own_session() -> Option<i32> {
    // SAFETY: `getsid(0)` and `getpid` take no pointers.
    let (sid, pid) = unsafe { (libc::getsid(0), libc::getpid()) };
    (sid > 1 && sid == pid).then_some(sid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: i32, ppid: i32, sid: i32) -> Process {
        Process { pid, ppid, sid, start: (u64::try_from(pid).unwrap(), 0) }
    }

    #[test]
    fn the_targets_are_the_descendants_and_the_own_session_but_never_the_helper_or_its_parents() {
        // 1 launchd, 50 sshd, 100 helper (leads session 100), 101 shell, 102 a job, 103 its child,
        // 104 a job that made its own session, 105 a process of the session that is not a child,
        // 200 a process elsewhere.
        let table = [
            process(1, 0, 1),
            process(50, 1, 50),
            process(100, 50, 100),
            process(101, 100, 100),
            process(102, 101, 100),
            process(103, 102, 100),
            process(104, 101, 104),
            process(105, 1, 100),
            process(200, 1, 200),
        ];
        let mut tracked = Tracked::default();
        assert_eq!(tracked.targets(&table, 101, 100, Some(100)), [102, 103, 104, 105]);
        let mut tracked = Tracked::default();
        assert_eq!(tracked.targets(&table, 101, 100, None), [102, 103, 104]);
    }

    #[test]
    fn a_known_job_whose_parent_exited_is_still_a_target_unless_its_id_was_given_again() {
        let mut tracked = Tracked::default();
        tracked.scan(&[process(101, 100, 100), process(102, 101, 100), process(103, 102, 103)], 101);
        // 102 exited, so 103 now has launchd as its parent. Another process then got the id 102.
        let later = [process(101, 100, 100), process(103, 1, 103), Process { pid: 102, ppid: 1, sid: 300, start: (9, 9) }];
        assert_eq!(tracked.targets(&later, 101, 100, None), [103]);
    }

    #[test]
    fn the_table_holds_this_process_and_its_parent() {
        if cfg!(not(target_os = "macos")) {
            return;
        }
        let table = table();
        let me = i32::try_from(std::process::id()).unwrap();
        let entry = table.iter().find(|process| process.pid == me).expect("this process is listed");
        // SAFETY: `getppid` takes no arguments.
        assert_eq!(entry.ppid, unsafe { libc::getppid() });
        // A test is never the leader of its session, so it never ends a whole session.
        assert_eq!(own_session(), None);
    }

    /// The layout of `KERN_PROCARGS2`: the count, the program path and its padding, the arguments,
    /// the environment up to an empty word, and the system's own words after it.
    #[test]
    fn reads_the_arguments_and_the_environment_a_process_started_with() {
        let mut data = 3i32.to_ne_bytes().to_vec();
        data.extend_from_slice(b"/bin/app\0\0\0\0app\0remote\0--peer\0HOME=/h\0SSH_USER_AUTH=/tmp/a\0X=SSH_USER_AUTH=/b\0SSH_USER_AUTH=/tmp/c\0\0SSH_USER_AUTH=/apple\0");
        let os = |words: &[&str]| words.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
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

    #[cfg(target_os = "macos")]
    #[test]
    fn the_kernel_gives_the_environment_this_process_started_with() {
        let pid = i32::try_from(std::process::id()).unwrap();
        let home = environment(pid, "HOME").unwrap();
        assert_eq!(home.first(), std::env::var_os("HOME").as_ref());
    }
}
