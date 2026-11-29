use super::Calls;
use crate::platform::{self, Code, Job, ProcessId, ProcessIdentity, Run};
use std::{io::Read, time::Duration};

/// Records each run. Every job ends at once with exit code 0 and no output.
#[derive(Default)]
pub struct Jobs {
    pub started: Calls<Run>,
}

struct Done(ProcessId);

impl Job for Done {
    fn id(&self) -> ProcessId {
        self.0
    }

    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(std::io::empty()))
    }

    fn try_wait(&mut self) -> Result<Option<i32>, Code> {
        Ok(Some(0))
    }

    fn end(&mut self, _: Duration) -> i32 {
        0
    }
}

impl platform::Jobs for Jobs {
    fn start(&self, run: &Run) -> Result<Box<dyn Job>, Code> {
        self.started.push(run.clone());
        Ok(Box::new(Done(ProcessId(2000 + self.started.all().len() as u32))))
    }

    fn become_client(&self, run: &Run, report: &mut dyn FnMut(ProcessIdentity)) -> Code {
        self.started.push(run.clone());
        report(ProcessIdentity { pid: ProcessId(std::process::id()), started: (0, 0) });
        "fakeBecameClient"
    }
}
