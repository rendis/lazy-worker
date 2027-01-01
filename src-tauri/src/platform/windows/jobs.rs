//! Jobs on Windows: a program inside a job object, which holds all that it starts. Ending the job ends them all.

use super::{identity::Handle, user_session::find_program};
use crate::platform::{Code, Io, Job, Jobs, ProcessId, Run};
use std::{
    io::{PipeReader, Read, Write},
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
        Foundation::{HANDLE, INVALID_HANDLE_VALUE},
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

/// The program that `name` starts for a child with `env`, which may have another path than this process.
fn resolve(program: &Path, env: &[(String, String)]) -> PathBuf {
    let value = |name: &str| env.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str());
    let folders: Vec<PathBuf> = std::env::split_paths(value("PATH").unwrap_or_default()).collect();
    find_program(program, &folders, value("PATHEXT")).unwrap_or_else(|| program.to_owned())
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
pub(super) fn object() -> Result<Handle, Code> {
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

/// Puts a process that was started suspended inside `job`, and lets its only thread run.
pub(super) fn hold(job: &Handle, process: HANDLE, thread: HANDLE) -> Result<(), Code> {
    // SAFETY: the caller keeps the three handles open for the whole call.
    let held = unsafe { AssignProcessToJobObject(job.0, process) != 0 && ResumeThread(thread) != u32::MAX };
    held.then_some(()).ok_or(FAILED)
}

/// Ends every process of the job with `code`.
pub(super) fn terminate(job: &Handle, code: u32) {
    // SAFETY: the handle of the job is open.
    unsafe { TerminateJobObject(job.0, code) };
}

struct Started {
    child: Child,
    object: Handle,
    output: Option<PipeReader>,
}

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
            Io::Piped => {
                let (reader, writer) = std::io::pipe().map_err(|_| FAILED)?;
                command.stdin(Stdio::piped()).stdout(writer).stderr(Stdio::null());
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

    fn input(&mut self) -> Option<Box<dyn Write + Send>> {
        self.child.stdin.take().map(|writer| Box::new(writer) as _)
    }

    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        self.output.take().map(|reader| Box::new(reader) as _)
    }

    fn try_wait(&mut self) -> Result<Option<Option<i32>>, Code> {
        self.child.try_wait().map(|status| status.map(|status| status.code())).map_err(|_| FAILED)
    }

    /// A program with no window and no console of ours cannot be asked to end, so there is no grace here.
    fn end(&mut self, _: Duration) {
        terminate(&self.object, 1);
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
    fn a_piped_job_reads_its_input_to_the_end_and_gives_only_what_it_prints() {
        let line = "[Console]::Error.WriteLine('no'); [Console]::Out.Write([Console]::In.ReadToEnd().Length)";
        let mut job = Objects.start(&Run { io: Io::Piped, ..shell(line) }).unwrap();
        job.input().unwrap().write_all("abcd".repeat(50_000).as_bytes()).unwrap();
        let mut text = String::new();
        job.output().unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text.trim(), "200000");
        job.end(Duration::ZERO);
    }

    #[test]
    fn a_saved_action_keeps_its_letters_its_code_and_its_stop() {
        use crate::actions::run::{spawn, Runner, State};
        let run = |line: &str, limit| {
            let handle = spawn(&Runner::system(), line, Duration::from_secs(limit), |_| {});
            let until = Instant::now() + crate::test_support::WAIT_BOUND;
            while handle.state() == State::Running {
                assert!(Instant::now() < until, "the run did not end");
                std::thread::sleep(Duration::from_millis(10));
            }
            handle.view()
        };
        let view = run("echo 'año 日本'; cmd /c echo camión; exit 3", 60);
        assert_eq!((view.state, view.exit_code), (State::Finished, Some(3)));
        assert_eq!(view.output.lines().collect::<Vec<_>>(), ["año 日本", "camión"]);
        // For a name that it does not know, PowerShell looks inside every installed module. The devices of GitHub have so many
        // that it took from 40 to more than 60 seconds, so it does not look here.
        let missing = run("$PSModuleAutoLoadingPreference = 'None'; no-such-command-here", 60);
        assert_eq!((missing.state, missing.exit_code), (State::Finished, Some(1)));
        assert!(missing.output.contains("no-such-command-here"), "{}", missing.output);
        assert_eq!(run("Start-Sleep 60", 1).state, State::TimedOut);
        let handle = spawn(&Runner::system(), "Start-Sleep 60", Duration::from_secs(60), |_| {});
        handle.stop();
        let until = Instant::now() + crate::test_support::WAIT_BOUND;
        while handle.state() == State::Running {
            assert!(Instant::now() < until, "the run did not stop");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(handle.state(), State::Stopped);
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
