//! The console of a program that relays a shell: raw keys, raw output, and the size of the window.

use std::{
    io::{self, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::OnceLock,
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE},
    Globalization::CP_UTF8,
    System::{
        Console::{
            AllocConsole, AttachConsole, GetConsoleMode, GetConsoleProcessList, GetConsoleScreenBufferInfo, GetStdHandle, ReadConsoleW, SetConsoleMode, SetConsoleOutputCP,
            ATTACH_PARENT_PROCESS, CONSOLE_SCREEN_BUFFER_INFO, DISABLE_NEWLINE_AUTO_RETURN, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_INPUT,
            ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
        },
        Threading::GetCurrentProcess,
    },
};

/// Gets a console for a mode of this program that talks to a person. The installed app is a program with windows, which
/// Windows starts without a console: it joins the one of the terminal that started it, or opens a new one. Both calls
/// set the standard handles.
pub fn claim() {
    let mut ids = [0u32; 1];
    // SAFETY: the buffer is valid for the count that the call is told, and the other calls take plain values.
    unsafe {
        if GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) == 0 && AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            AllocConsole();
        }
    }
}

/// How often the size of the window is read. Windows tells a change only to a reader of input records, and the keys
/// are read as text here.
const LOOK: Duration = Duration::from_millis(200);

fn standard(which: u32) -> HANDLE {
    // SAFETY: the call takes a plain value. The handle belongs to the process.
    unsafe { GetStdHandle(which) }
}

fn mode(handle: HANDLE) -> Option<u32> {
    let mut mode = 0;
    // SAFETY: `mode` is a valid out pointer. A handle that is no console fails.
    (unsafe { GetConsoleMode(handle, &mut mode) } != 0).then_some(mode)
}

/// The modes of the console before raw mode, for every way out.
static SAVED: OnceLock<(u32, u32)> = OnceLock::new();

fn restore() {
    if let Some((input, output)) = SAVED.get() {
        // SAFETY: the calls take plain values.
        unsafe {
            SetConsoleMode(standard(STD_INPUT_HANDLE), *input);
            SetConsoleMode(standard(STD_OUTPUT_HANDLE), *output);
        }
    }
}

/// The console in raw mode while this lives: each key arrives at once, Ctrl+C too, and what is written is read as the
/// sequences of a terminal.
pub struct Raw;

impl Raw {
    /// Nothing when the input or the output is not a console.
    pub fn enter() -> Option<Self> {
        let (input, output) = (standard(STD_INPUT_HANDLE), standard(STD_OUTPUT_HANDLE));
        let _ = SAVED.set((mode(input)?, mode(output)?));
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore();
            previous(info);
        }));
        // SAFETY: the calls take plain values.
        unsafe {
            SetConsoleOutputCP(CP_UTF8);
            SetConsoleMode(output, ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING | DISABLE_NEWLINE_AUTO_RETURN);
            if SetConsoleMode(input, ENABLE_VIRTUAL_TERMINAL_INPUT) == 0 {
                restore();
                return None;
            }
        }
        Some(Self)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        restore();
    }
}

/// The rows and columns of the window, or nothing when the output is not a console.
pub fn size() -> Option<(u16, u16)> {
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut info: CONSOLE_SCREEN_BUFFER_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: `info` outlives the call.
    if unsafe { GetConsoleScreenBufferInfo(standard(STD_OUTPUT_HANDLE), &mut info) } == 0 {
        return None;
    }
    let window = info.srWindow;
    let side = |from: i16, to: i16| u16::try_from(i32::from(to) - i32::from(from) + 1).ok();
    Some((side(window.Top, window.Bottom)?, side(window.Left, window.Right)?))
}

/// Calls `changed` after each change of the size, until it answers false.
pub fn on_resize(mut changed: impl FnMut() -> bool + Send + 'static) {
    thread::spawn(move || {
        let mut last = size();
        loop {
            thread::sleep(LOOK);
            let now = size();
            if now != last {
                last = now;
                if !changed() {
                    break;
                }
            }
        }
    });
}

/// The keys as UTF-8. The input of the standard library takes Ctrl+Z for the end of the input.
struct Keys {
    /// The first half of a character that came in two reads.
    half: Option<u16>,
    ready: Vec<u8>,
}

impl Read for Keys {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.ready.is_empty() {
            let mut wide = [0u16; 1024];
            let start = usize::from(self.half.is_some());
            if let Some(half) = self.half.take() {
                wide[0] = half;
            }
            let mut count = 0;
            // SAFETY: the buffer is valid for the length that the call is told, past the half that it may hold.
            let read = unsafe {
                ReadConsoleW(standard(STD_INPUT_HANDLE), wide.as_mut_ptr().add(start).cast(), (wide.len() - start) as u32, &mut count, std::ptr::null())
            };
            if read == 0 {
                return Err(io::Error::last_os_error());
            }
            if count == 0 {
                return Ok(0);
            }
            let mut units = &wide[..start + count as usize];
            if let Some((&last, rest)) = units.split_last() {
                if (0xD800..0xDC00).contains(&last) {
                    self.half = Some(last);
                    units = rest;
                }
            }
            self.ready = String::from_utf16_lossy(units).into_bytes();
        }
        let count = self.ready.len().min(buffer.len());
        buffer[..count].copy_from_slice(&self.ready[..count]);
        self.ready.drain(..count);
        Ok(count)
    }
}

/// What the person types.
pub fn input() -> Box<dyn Read> {
    if mode(standard(STD_INPUT_HANDLE)).is_some() {
        Box::new(Keys { half: None, ready: Vec::new() })
    } else {
        Box::new(io::stdin().lock())
    }
}

/// The output with no change of its bytes. The one of the standard library refuses to give a console what is not UTF-8.
pub fn output() -> Box<dyn Write> {
    let mut copy: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo handle of this process is always valid and `copy` is a valid out pointer.
    let copied = unsafe {
        let own = GetCurrentProcess();
        DuplicateHandle(own, io::stdout().as_raw_handle(), own, &mut copy, 0, 0, DUPLICATE_SAME_ACCESS)
    };
    if copied == 0 {
        return Box::new(io::stdout().lock());
    }
    // SAFETY: the copy is a new handle that nothing else owns.
    Box::new(std::fs::File::from(unsafe { OwnedHandle::from_raw_handle(copy) }))
}

/// Set for what this app opens in a window of its own, which closes when the program ends.
pub const OWN_WINDOW: &str = "LAZY_WORKER_OWN_WINDOW";

/// Keeps the window open until a key, when it closes with this program. Without it nobody could read why it failed.
pub fn hold_window() {
    if std::env::var_os(OWN_WINDOW).is_none() {
        return;
    }
    eprint!("\r\nPress any key to close. ");
    let _raw = Raw::enter();
    let _ = input().read(&mut [0u8; 16]);
}
