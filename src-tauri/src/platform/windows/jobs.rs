//! Jobs on Windows: a program inside a job object, which holds all that it starts. Ending the job ends them all.

use super::identity::Handle;
use crate::platform::{Code, Io, Job, Jobs, ProcessId, Run};
use std::{
    io::{PipeReader, Read},
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    ptr::null,
    sync::Arc,
    time::Duration,
};
use windows_sys::{
    core::BOOL,
    Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::{
            Console::SetConsoleCtrlHandler,
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32},
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            },
            Threading::{OpenThread, ResumeThread, CREATE_NO_WINDOW, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME},
        },
    },
};

const FAILED: Code = "jobFailed";

pub fn adapter() -> Arc<dyn Jobs> {
    Arc::new(Objects)
}

struct Objects;

/// The file that `program` names. Windows starts a bare name only when it ends in `.exe`, and the tools that npm
/// installs are `.cmd` files, so the names of `PATHEXT` are tried in each folder of the `PATH` of the run.
fn resolve(program: &Path, env: &[(String, String)]) -> PathBuf {
    if program.components().count() != 1 || program.extension().is_some() {
        return program.to_owned();
    }
    let value = |name: &str| env.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str());
    let endings = value("PATHEXT").unwrap_or(".COM;.EXE;.BAT;.CMD").to_lowercase();
    std::env::split_paths(value("PATH").unwrap_or_default())
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| endings.split(';').filter(|ending| ending.starts_with('.')).map(|ending| folder.join(format!("{}{ending}", program.display()))).collect::<Vec<_>>())
        .find(|path| path.is_file())
        .unwrap_or_else(|| program.to_owned())
}

fn command(run: &Run) -> Command {
    let mut command = crate::spawn::command(resolve(&run.program, &run.env));
    command.args(&run.args).env_clear().envs(run.env.iter().map(|(name, value)| (name, value)));
    if let Some(folder) = &run.cwd {
        command.current_dir(folder);
    }
    command
}

/// A job that ends with its last handle, so nothing of it outlives this process.
fn object() -> Result<Handle, Code> {
    // SAFETY: a job with no name and the default security.
    let job = unsafe { CreateJobObjectW(null(), null()) };
    if job.is_null() {
        return Err(FAILED);
    }
    let job = Handle(job);
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the pointer and the size name `limits`, which outlives the call.
    let set = unsafe { SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32) };
    if set == 0 { Err(FAILED) } else { Ok(job) }
}

/// Lets the only thread of a process that started suspended run.
fn resume(pid: u32) -> Result<(), Code> {
    // SAFETY: the call takes plain values and answers a handle or the invalid one.
    let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if list == INVALID_HANDLE_VALUE {
        return Err(FAILED);
    }
    let list = Handle(list);
    // SAFETY: the struct is plain data, so all zeros is a valid value. Its size is set before the calls that fill it.
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<THREADENTRY32>() as u32;
    // SAFETY: the handle is open and `entry` is a valid struct of the size it names.
    let mut more = unsafe { Thread32First(list.0, &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: the call takes plain values and answers a handle or null.
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if thread.is_null() {
                return Err(FAILED);
            }
            let thread = Handle(thread);
            // SAFETY: the handle is open with the right to resume.
            return if unsafe { ResumeThread(thread.0) } == u32::MAX { Err(FAILED) } else { Ok(()) };
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(list.0, &mut entry) } != 0;
    }
    Err(FAILED)
}

/// Starts the program inside a new job. It starts suspended, so it cannot start anything before it is in the job.
fn spawn(mut command: Command, flags: u32) -> Result<(Child, Handle), Code> {
    let object = object()?;
    let mut child = command.creation_flags(CREATE_SUSPENDED | flags).spawn().map_err(|_| FAILED)?;
    // SAFETY: both handles are open for the whole call.
    let joined = unsafe { AssignProcessToJobObject(object.0, child.as_raw_handle()) } != 0;
    if !joined || resume(child.id()).is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(FAILED);
    }
    Ok((child, object))
}

struct Started {
    child: Child,
    object: Handle,
    output: Option<PipeReader>,
}

// SAFETY: the handle of a job may be used from any thread.
unsafe impl Send for Started {}

unsafe extern "system" fn keep_running(_: u32) -> BOOL {
    1
}

impl Jobs for Objects {
    fn start(&self, run: &Run) -> Result<Box<dyn Job>, Code> {
        let mut command = command(run);
        let mut output = None;
        let mut flags = CREATE_NO_WINDOW;
        match run.io {
            Io::Inherit => flags = 0,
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
        let (child, object) = spawn(command, flags)?;
        Ok(Box::new(Started { child, object, output }))
    }

    /// Windows has no `exec`: this process starts the client in its own console, waits for it, and exits with its code.
    /// The two end together, because the job of the client ends with this process.
    fn become_client(&self, run: &Run) -> Code {
        // Ctrl+C reaches every program of the console. It is for the client, so this one stays to wait for it.
        // SAFETY: the handler only answers a constant.
        unsafe { SetConsoleCtrlHandler(Some(keep_running), 1) };
        let Ok((mut child, _object)) = spawn(command(run), 0) else { return FAILED };
        match child.wait() {
            Ok(status) => std::process::exit(status.code().unwrap_or(1)),
            Err(_) => FAILED,
        }
    }
}

impl Job for Started {
    fn id(&self) -> ProcessId {
        ProcessId(self.child.id())
    }

    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        self.output.take().map(|reader| Box::new(reader) as _)
    }

    fn try_wait(&mut self) -> Result<Option<Option<i32>>, Code> {
        self.child.try_wait().map(|status| status.map(|status| status.code())).map_err(|_| FAILED)
    }

    /// A program with no window and no console of ours cannot be asked to end, so there is no grace here.
    fn end(&mut self, _: Duration) {
        // SAFETY: the handle of the job is open.
        unsafe { TerminateJobObject(self.object.0, 1) };
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{windows::processes, UserSession as _};
    use std::time::Instant;

    fn shell(line: &str) -> Run {
        Run { io: Io::Captured, ..crate::platform::windows::user_session::Session.shell_command(line, false) }
    }

    #[test]
    fn what_a_command_prints_and_its_code_come_back() {
        let mut job = Objects.start(&shell("Write-Output one; [Console]::Error.WriteLine('two'); exit 3")).unwrap();
        let mut text = String::new();
        job.output().unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text.lines().collect::<Vec<_>>(), ["one", "two"]);
        while job.try_wait().unwrap().is_none() {}
        assert_eq!(job.try_wait().unwrap(), Some(Some(3)));
    }

    #[test]
    fn the_end_of_a_job_reaches_what_its_program_started() {
        let mut job = Objects.start(&shell("(Start-Process ping.exe '-n 60 127.0.0.1' -WindowStyle Hidden -PassThru).Id; Start-Sleep 60")).unwrap();
        let mut output = job.output().unwrap();
        let mut text = Vec::new();
        let mut byte = [0u8];
        while output.read(&mut byte).unwrap() == 1 && byte[0] != b'\n' {
            text.push(byte[0]);
        }
        let pid = ProcessId(String::from_utf8(text).unwrap().trim().parse().unwrap());
        let processes = processes::adapter();
        assert!(processes.exists(pid));
        job.end(Duration::ZERO);
        let until = Instant::now() + crate::test_support::WAIT_BOUND;
        while processes.exists(pid) {
            assert!(Instant::now() < until, "a process that the job started is still running");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_bare_name_finds_a_script_of_the_path() {
        let folder = crate::test_support::temp_root().join("resolve");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("tool.cmd"), "@echo off\r\necho got %1\r\n").unwrap();
        let mut run = shell("");
        run.program = "tool".into();
        run.args = vec!["a b".into()];
        run.env.retain(|(name, _)| !name.eq_ignore_ascii_case("PATH"));
        run.env.push(("PATH".into(), folder.to_string_lossy().into_owned()));
        let mut text = String::new();
        Objects.start(&run).unwrap().output().unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text.trim(), "got \"a b\"");
    }
}
