//! Jobs on Unix: a program in a process group of its own. A signal to the group reaches all that it started there.

use crate::platform::{Code, Io, Job, Jobs, ProcessId, Run};
use std::{
    io::{PipeReader, Read, Write},
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const FAILED: Code = "jobFailed";
const POLL: Duration = Duration::from_millis(20);

pub struct Groups;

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
            Io::Piped => {
                let (reader, writer) = std::io::pipe().map_err(|_| FAILED)?;
                command.stdin(Stdio::piped()).stdout(writer).stderr(Stdio::null());
                output = Some(reader);
            }
        }
        let child = command.process_group(0).spawn().map_err(|_| FAILED)?;
        // `command` ends here, so the job holds the only write ends and the reader sees the end.
        let group = i32::try_from(child.id()).map_err(|_| FAILED)?;
        Ok(Box::new(Group { child, group, output }))
    }

    /// `exec` keeps the process, so the client is this one.
    fn become_client(&self, run: &Run) -> Code {
        let _ = command(run).exec();
        FAILED
    }
}

impl Job for Group {
    fn id(&self) -> ProcessId {
        ProcessId(self.child.id())
    }

    fn input(&mut self) -> Option<Box<dyn Write + Send>> {
        self.child.stdin.take().map(|writer| Box::new(writer) as _)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn a_piped_job_reads_its_input_to_the_end_and_gives_only_what_it_prints() {
        let args = ["-c", "echo no >&2; cat; echo end"].map(OsString::from).to_vec();
        let mut job = Groups.start(&Run { program: "/bin/sh".into(), args, env: Vec::new(), cwd: None, io: Io::Piped }).unwrap();
        // More than a pipe holds, so both ends have to move at the same time.
        let text = "año\n".repeat(100_000);
        let (mut input, sent) = (job.input().unwrap(), text.clone());
        let writer = thread::spawn(move || input.write_all(sent.as_bytes()));
        let mut read = String::new();
        job.output().unwrap().read_to_string(&mut read).unwrap();
        writer.join().unwrap().unwrap();
        assert!(read == format!("{text}end\n"));
        job.end(Duration::from_secs(1));
    }
}
