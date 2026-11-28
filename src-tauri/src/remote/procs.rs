//! The processes that a shell session leaves behind.
//!
//! A shell with job control puts each background job in a process group of its own, and a job can
//! make a session of its own with `setsid`. Ending the shell's group misses those. The helper
//! therefore follows every descendant of the shell while the session runs, and when the helper
//! leads a session of its own (sshd made it for this connection), every process of that session.
//! A program that detaches twice (it forks, makes a session, and its parent exits before the next
//! look) or that asks launchd to start it can still stay. Only processes of this user are seen:
//! the table is `Processes::list_own`.

use crate::platform::{ProcessId, ProcessInfo};
use std::collections::HashMap;

/// The descendants of `root` in a table, not counting `root`.
fn descendants(table: &[ProcessInfo], root: ProcessId) -> Vec<&ProcessInfo> {
    let mut found: Vec<&ProcessInfo> = Vec::new();
    let mut parents = vec![root];
    while let Some(parent) = parents.pop() {
        for process in table.iter().filter(|process| process.parent == parent && process.pid != root) {
            if !found.iter().any(|seen| seen.pid == process.pid) {
                found.push(process);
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
    known: HashMap<ProcessId, (u64, u64)>,
}

impl Tracked {
    /// Adds every descendant of `shell` in `table`.
    pub fn scan(&mut self, table: &[ProcessInfo], shell: ProcessId) {
        for process in descendants(table, shell) {
            self.known.insert(process.pid, process.started);
        }
    }

    /// What to end, from a fresh `table`: each known process that still runs with its start time,
    /// each descendant of `shell`, and, when `session` is given, each other process of that session.
    /// Never `me` or a parent of `me`.
    pub fn targets(&mut self, table: &[ProcessInfo], shell: ProcessId, me: ProcessId, session: Option<ProcessId>) -> Vec<ProcessId> {
        self.scan(table, shell);
        let mut keep = vec![me];
        let mut current = me;
        while let Some(parent) = table.iter().find(|process| process.pid == current).map(|process| process.parent) {
            if parent.0 <= 1 || keep.contains(&parent) {
                break;
            }
            keep.push(parent);
            current = parent;
        }
        let mut targets: Vec<ProcessId> = table
            .iter()
            .filter(|process| {
                self.known.get(&process.pid) == Some(&process.started) || session.is_some_and(|sid| process.session == sid)
            })
            .map(|process| process.pid)
            .filter(|pid| pid.0 > 1 && !keep.contains(pid) && *pid != shell)
            .collect();
        targets.sort_unstable();
        targets.dedup();
        targets
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, ppid: u32, sid: u32) -> ProcessInfo {
        ProcessInfo { pid: ProcessId(pid), parent: ProcessId(ppid), session: ProcessId(sid), started: (u64::from(pid), 0), name: String::new() }
    }

    fn ids(pids: &[u32]) -> Vec<ProcessId> {
        pids.iter().copied().map(ProcessId).collect()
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
        let (shell, me) = (ProcessId(101), ProcessId(100));
        let mut tracked = Tracked::default();
        assert_eq!(tracked.targets(&table, shell, me, Some(ProcessId(100))), ids(&[102, 103, 104, 105]));
        let mut tracked = Tracked::default();
        assert_eq!(tracked.targets(&table, shell, me, None), ids(&[102, 103, 104]));
    }

    #[test]
    fn a_known_job_whose_parent_exited_is_still_a_target_unless_its_id_was_given_again() {
        let mut tracked = Tracked::default();
        tracked.scan(&[process(101, 100, 100), process(102, 101, 100), process(103, 102, 103)], ProcessId(101));
        // 102 exited, so 103 now has launchd as its parent. Another process then got the id 102.
        let later = [process(101, 100, 100), process(103, 1, 103), ProcessInfo { started: (9, 9), ..process(102, 1, 300) }];
        assert_eq!(tracked.targets(&later, ProcessId(101), ProcessId(100), None), ids(&[103]));
    }
}
