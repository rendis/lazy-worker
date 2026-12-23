//! The shell of the person in a pseudoconsole of Windows (10 1809 and later), inside a job object that
//! holds all that it starts.
//!
//! <https://learn.microsoft.com/windows/console/creating-a-pseudoconsole-session>

use super::{identity::Handle, jobs, user_session::Session};
use crate::platform::{Code, HostedShell, ShellControl, ShellHost, UserSession};
use std::{
    fs::File,
    io::pipe,
    mem::{size_of, zeroed},
    os::windows::io::{AsRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    sync::{Arc, Mutex},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
    Security::TOKEN_DUPLICATE,
    Security::TOKEN_QUERY,
    System::{
        Console::{ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON},
        Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
        Threading::{
            CreateProcessW, DeleteProcThreadAttributeList, GetCurrentProcess, GetExitCodeProcess, InitializeProcThreadAttributeList,
            OpenProcessToken, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
            EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
            STARTF_USESTDHANDLES, STARTUPINFOEXW,
        },
    },
};

const FAILED: Code = "shellUnavailable";
/// The code of a shell that this app ended.
const ENDED: u32 = 1;

pub fn adapter() -> Arc<dyn ShellHost> {
    Arc::new(PseudoConsoles)
}

struct PseudoConsoles;

/// A pseudoconsole. Closing it ends its programs, and its output then ends.
struct Console(HPCON);

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: this value owns the handle, and it is closed once. Before Windows 11 24H2 the call waits until the
        // output was read to its end, which the reader of `HostedShell::screen` does on a thread of its own.
        unsafe { ClosePseudoConsole(self.0) };
    }
}

/// The variables of a new session of this user, as Windows makes them for a program that starts from the desktop. The
/// ones that this app got from whoever started it are not in it.
struct Environment(*mut core::ffi::c_void);

impl Environment {
    fn of_person() -> Result<Self, Code> {
        let mut token = null_mut();
        // SAFETY: the process handle is a constant, and `token` is a valid out pointer.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut token) } == 0 {
            return Err(FAILED);
        }
        let token = Handle(token);
        let mut block = null_mut();
        // SAFETY: the token is open and `block` is a valid out pointer.
        if unsafe { CreateEnvironmentBlock(&mut block, token.0, 0) } == 0 { Err(FAILED) } else { Ok(Self(block)) }
    }
}

impl Drop for Environment {
    fn drop(&mut self) {
        // SAFETY: `CreateEnvironmentBlock` made this block, and it is freed once.
        unsafe { DestroyEnvironmentBlock(self.0) };
    }
}

/// The list that gives a new process its pseudoconsole. The buffer is of words, so it is aligned.
struct Attributes(Vec<usize>);

impl Attributes {
    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }

    fn with(console: &Console) -> Result<Self, Code> {
        let mut size = 0;
        // SAFETY: with no list the call only answers the size, through a valid out pointer.
        unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
        let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: the buffer has at least the size that the call asked for.
        if size == 0 || unsafe { InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), 1, 0, &mut size) } == 0 {
            return Err(FAILED);
        }
        let mut attributes = Self(buffer);
        // SAFETY: the list was made for one attribute. The value of this one is the handle itself, not a pointer to it.
        let set = unsafe {
            UpdateProcThreadAttribute(
                attributes.list(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console.0 as *const core::ffi::c_void,
                size_of::<HPCON>(),
                null_mut(),
                null(),
            )
        };
        if set == 0 { Err(FAILED) } else { Ok(attributes) }
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: the list was made in `with`, and it is deleted once.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    text.encode_wide().chain([0]).collect()
}

fn size(rows: u16, cols: u16) -> COORD {
    let side = |value: u16| i16::try_from(value.max(1)).unwrap_or(i16::MAX);
    COORD { X: side(cols), Y: side(rows) }
}

/// Starts the shell of the person on `console`, inside `job` before it runs anything.
fn start(console: &Console, job: &Handle) -> Result<Handle, Code> {
    let shell = Session.login_shell();
    let home = Session.home().ok_or(FAILED)?;
    let mut line = wide(format!("\"{}\" -NoLogo", shell.display()).as_ref());
    let (program, folder) = (wide(shell.as_os_str()), wide(home.as_os_str()));
    let environment = Environment::of_person()?;
    let mut attributes = Attributes::with(console)?;
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut info: STARTUPINFOEXW = unsafe { zeroed() };
    info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    // Without this the shell would take the standard handles of this app, when it has any, and not those of the console.
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    info.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
    info.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
    info.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
    info.lpAttributeList = attributes.list();
    // SAFETY: as above.
    let mut made: PROCESS_INFORMATION = unsafe { zeroed() };
    // SAFETY: every pointer names a value that outlives the call, the texts end with a zero, and no handle is inherited.
    let started = unsafe {
        CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
            environment.0,
            folder.as_ptr(),
            &raw const info.StartupInfo,
            &mut made,
        )
    };
    if started == 0 {
        return Err(FAILED);
    }
    let (process, thread) = (Handle(made.hProcess), Handle(made.hThread));
    if jobs::hold(job, process.0, thread.0).is_err() {
        // SAFETY: the handle is open.
        unsafe { TerminateProcess(process.0, ENDED) };
        return Err(FAILED);
    }
    Ok(process)
}

struct Control {
    process: Handle,
    job: Handle,
    console: Mutex<Option<Console>>,
}

impl ShellHost for PseudoConsoles {
    fn open(&self, rows: u16, cols: u16) -> Result<HostedShell, Code> {
        let (input, keys) = pipe().map_err(|_| FAILED)?;
        let (screen, output) = pipe().map_err(|_| FAILED)?;
        let mut handle: HPCON = unsafe { zeroed() };
        // SAFETY: both ends are open and the out pointer is valid. The console keeps its own copies of them.
        let made = unsafe { CreatePseudoConsole(size(rows, cols), input.as_raw_handle(), output.as_raw_handle(), 0, &mut handle) };
        if made < 0 {
            return Err(FAILED);
        }
        let console = Console(handle);
        // Only the console holds these now, so `screen` ends with it.
        drop((input, output));
        let screen = File::from(OwnedHandle::from(screen));
        let job = jobs::object().map_err(|_| FAILED)?;
        let process = match start(&console, &job) {
            Ok(process) => process,
            Err(code) => {
                drain_and_close(screen, console);
                return Err(code);
            }
        };
        Ok(HostedShell {
            keys: Box::new(File::from(OwnedHandle::from(keys))),
            screen: Box::new(screen),
            control: Arc::new(Control { process, job, console: Mutex::new(Some(console)) }),
        })
    }
}

/// Closes a console that never got its shell, reading what it says meanwhile.
fn drain_and_close(mut screen: File, console: Console) {
    let reader = std::thread::spawn(move || std::io::copy(&mut screen, &mut std::io::sink()));
    drop(console);
    let _ = reader.join();
}

impl ShellControl for Control {
    fn resize(&self, rows: u16, cols: u16) {
        if let Some(console) = &*self.console.lock().unwrap_or_else(|error| error.into_inner()) {
            // SAFETY: the console is open while the lock is held.
            unsafe { ResizePseudoConsole(console.0, size(rows, cols)) };
        }
    }

    fn exited(&self, wait: Duration) -> Option<i32> {
        let wait = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: the handle of the process is open.
        if unsafe { WaitForSingleObject(self.process.0, wait) } != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0;
        // SAFETY: as above, and `code` is a valid out pointer.
        unsafe { GetExitCodeProcess(self.process.0, &mut code) };
        // A code of Windows has 32 bits. One that does not fit is still a failure.
        Some(i32::try_from(code).ok().filter(|code| *code <= 255).unwrap_or(1))
    }

    fn end(&self) {
        jobs::terminate(&self.job, ENDED);
        self.console.lock().unwrap_or_else(|error| error.into_inner()).take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        sync::mpsc,
        time::Instant,
    };

    struct Session {
        shell: Option<Box<dyn Write + Send>>,
        control: Arc<dyn ShellControl>,
        shown: Arc<Mutex<String>>,
        over: mpsc::Receiver<()>,
    }

    fn session() -> Session {
        let HostedShell { keys, mut screen, control } = PseudoConsoles.open(24, 80).unwrap();
        let shown = Arc::new(Mutex::new(String::new()));
        let (done, over) = mpsc::channel();
        let text = shown.clone();
        std::thread::spawn(move || {
            let (mut all, mut chunk) = (Vec::new(), [0u8; 4096]);
            while let Ok(count @ 1..) = screen.read(&mut chunk) {
                all.extend_from_slice(&chunk[..count]);
                *text.lock().unwrap() = String::from_utf8_lossy(&all).into_owned();
            }
            let _ = done.send(());
        });
        Session { shell: Some(keys), control, shown, over }
    }

    impl Session {
        fn line(&mut self, text: &str) {
            self.shell.as_mut().unwrap().write_all(format!("{text}\r").as_bytes()).unwrap();
        }

        /// The text that follows `mark` in what the terminal showed, up to the next mark `.`.
        fn after(&self, mark: &str) -> String {
            let until = Instant::now() + crate::test_support::WAIT_BOUND;
            loop {
                let shown = self.shown.lock().unwrap().clone();
                if let Some((value, _)) = shown.split_once(mark).and_then(|(_, rest)| rest.split_once('.')) {
                    return value.to_owned();
                }
                assert!(Instant::now() < until, "{mark} never came: {shown:?}");
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn code(&self) -> i32 {
            self.control.exited(crate::test_support::WAIT_BOUND).expect("the shell is still running")
        }
    }

    /// The marks are written in two parts, so the echo of the line that is typed never holds one.
    #[test]
    fn a_shell_runs_what_is_typed_knows_the_size_of_its_window_and_gives_its_code() {
        let mut session = session();
        session.line("'si'+'ze:'+$Host.UI.RawUI.WindowSize.Width+'.'");
        assert_eq!(session.after("size:"), "80");
        session.control.resize(30, 120);
        session.line("'wi'+'der:'+$Host.UI.RawUI.WindowSize.Width+'.'");
        assert_eq!(session.after("wider:"), "120");
        session.line("'wo'+'rds:'+[char]0xF1+[char]0x65E5+'.'");
        assert_eq!(session.after("words:"), "ñ日");
        session.line("exit 7");
        assert_eq!(session.code(), 7);
        session.control.end();
        session.over.recv_timeout(crate::test_support::WAIT_BOUND).expect("the screen never ended");
    }

    #[test]
    fn the_end_of_a_shell_reaches_what_it_started_and_ends_its_screen() {
        let mut session = session();
        session.line("'i'+'d:'+(Start-Process ping.exe '-n 60 127.0.0.1' -WindowStyle Hidden -PassThru).Id+'.'");
        let child = crate::platform::ProcessId(session.after("id:").parse().unwrap());
        let processes = crate::platform::windows::processes::adapter();
        assert!(processes.exists(child));
        session.control.end();
        session.code();
        session.over.recv_timeout(crate::test_support::WAIT_BOUND).expect("the screen never ended");
        let until = Instant::now() + crate::test_support::WAIT_BOUND;
        while processes.exists(child) {
            assert!(Instant::now() < until, "a process that the shell started is still running");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_shell_gets_the_variables_of_the_person_and_none_of_this_app() {
        std::env::set_var("LW_ONLY_HERE", "leak");
        let mut session = session();
        session.line("'va'+'r:'+[string]$env:LW_ONLY_HERE+'|'+$env:USERNAME+'|'+(Get-Location).Path+'.'");
        let home = std::env::home_dir().unwrap();
        assert_eq!(session.after("var:"), format!("|{}|{}", std::env::var("USERNAME").unwrap(), home.display()));
        session.control.end();
    }
}
