use crate::platform::{self, Code, ExitWatch, ProcessId, ProcessIdentity, ProcessInfo, ProcessOwner};
use std::{
    collections::HashMap,
    ffi::OsString,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

/// A process table that the test sets. `end` ends a process for its watches.
#[derive(Default)]
pub struct Processes {
    pub table: Mutex<Vec<ProcessInfo>>,
    pub owners: HashMap<ProcessId, ProcessOwner>,
    pub programs: HashMap<ProcessId, PathBuf>,
    pub session: Option<ProcessId>,
    ended: Mutex<HashMap<ProcessId, Arc<AtomicBool>>>,
}

impl Processes {
    pub fn end(&self, pid: ProcessId) {
        self.table.lock().unwrap().retain(|process| process.pid != pid);
        if let Some(ended) = self.ended.lock().unwrap().get(&pid) {
            ended.store(true, Ordering::SeqCst);
        }
    }
}

struct Watch(Arc<AtomicBool>);

impl ExitWatch for Watch {
    fn running(&mut self) -> Result<bool, Code> {
        Ok(!self.0.load(Ordering::SeqCst))
    }
}

impl platform::Processes for Processes {
    fn list_own(&self) -> Vec<ProcessInfo> {
        self.table.lock().unwrap().clone()
    }

    fn info(&self, pid: ProcessId) -> Option<ProcessInfo> {
        self.table.lock().unwrap().iter().find(|process| process.pid == pid).cloned()
    }

    fn owner(&self, pid: ProcessId) -> Option<ProcessOwner> {
        self.owners.get(&pid).cloned()
    }

    fn program(&self, pid: ProcessId) -> Option<PathBuf> {
        self.programs.get(&pid).cloned()
    }

    fn arguments(&self, _: ProcessId) -> Option<Vec<OsString>> {
        None
    }

    fn environment(&self, _: ProcessId, _: &str) -> Option<Vec<OsString>> {
        None
    }

    fn alive(&self, process: &ProcessIdentity) -> bool {
        self.info(process.pid).is_some_and(|info| info.started == process.started)
    }

    fn watch_exit(&self, pid: ProcessId) -> Result<Box<dyn ExitWatch>, Code> {
        let ended = Arc::new(AtomicBool::new(self.info(pid).is_none()));
        self.ended.lock().unwrap().insert(pid, ended.clone());
        Ok(Box::new(Watch(ended)))
    }

    fn own_session(&self) -> Option<ProcessId> {
        self.session
    }
}
