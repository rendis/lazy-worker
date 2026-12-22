//! Jobs on Unix: a program in a process group of its own. A signal to the group reaches all that it started there.

use crate::platform::{Code, Io, Job, Jobs, ProcessId, ProcessIdentity, Processes, Run};
use std::{
    io::{PipeReader, Read},
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const FAILED: Code = "jobFailed";
const POLL: Duration = Duration::from_millis(20);

pub struct Groups(pub Arc<dyn Processes>);

fn command(run: &Run) -> Command {
    let mut command = crate::spawn::command(&run.program);
    command.args(&run.args).env_clear().envs(run.env.iter().map(|(name, value)| (name, value)));
    if let Some(folder) = &run.cwd {
        command.current_dir(folder);
    }
    command
}

struct Group {
    child: Child,
    group: i32,
    output: Option<PipeReader>,
}

impl Group {
    fn signal(&self, signal: i32) -> bool {
        // SAFETY: `kill` takes numbers only. A negative number names the process group, which this job made.
        unsafe { libc::kill(-self.group, signal) == 0 }
    }
}

impl Jobs for Groups {
    fn start(&self, run: &Run) -> Result<Box<dyn Job>, Code> {
        let mut command = command(run);
        let mut output = None;
        match run.io {
            Io::Inherit => {}
            Io::Detached => {
                command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            }
            Io::Captured => {
                let (reader, writer) = std::io::pipe().map_err(|_| FAILED)?;
                let second = writer.try_clone().map_err(|_| FAILED)?;
                command.stdin(Stdio::null()).stdout(second).stderr(writer);
                output = Some(reader);
            }
        }
        let child = command.process_group(0).spawn().map_err(|_| FAILED)?;
        // `command` ends here, so the job holds the only write ends and the reader sees the end.
        let group = i32::try_from(child.id()).map_err(|_| FAILED)?;
        Ok(Box::new(Group { child, group, output }))
    }

    /// `exec` keeps the process, so the client is this one.
    fn become_client(&self, run: &Run, report: &mut dyn FnMut(ProcessIdentity)) -> Code {
        if let Some(info) = self.0.info(ProcessId(std::process::id())) {
            report(ProcessIdentity { pid: info.pid, started: info.started });
        }
        let _ = command(run).exec();
        FAILED
    }
}

impl Job for Group {
    fn id(&self) -> ProcessId {
        ProcessId(self.child.id())
    }

    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        self.output.take().map(|reader| Box::new(reader) as _)
    }

    fn try_wait(&mut self) -> Result<Option<Option<i32>>, Code> {
        self.child.try_wait().map(|status| status.map(|status| status.code())).map_err(|_| FAILED)
    }

    fn end(&mut self, grace: Duration) {
        self.signal(libc::SIGTERM);
        let until = Instant::now() + grace;
        // The program itself is reaped here, or the group would never look empty. Signal 0 only asks.
        while (matches!(self.child.try_wait(), Ok(None)) || self.signal(0)) && Instant::now() < until {
            thread::sleep(POLL);
        }
        self.signal(libc::SIGKILL);
        let _ = self.child.wait();
    }
}
