//! The terminal of a program that relays a shell: raw keys, raw output, and the size of the window.

use std::{
    fs::File,
    io::{Read, Write},
    os::fd::FromRawFd,
    sync::{
        atomic::{AtomicI32, Ordering},
        OnceLock,
    },
    thread,
};

/// A program always has the terminal that started it.
pub fn claim() {}

/// The settings of the terminal before raw mode, for every way out: a normal end, a signal, and a panic.
static SAVED: OnceLock<libc::termios> = OnceLock::new();
/// The pipe that a change of the window size writes to, from its signal handler.
static WINDOW_PIPE: AtomicI32 = AtomicI32::new(-1);

/// Puts the settings back. It only calls `tcsetattr`, so a signal handler may call it.
fn restore() {
    if let Some(saved) = SAVED.get() {
        // SAFETY: `tcsetattr` reads the saved settings, which live for the whole program.
        unsafe { libc::tcsetattr(0, libc::TCSANOW, saved) };
    }
}

extern "C" fn on_ending_signal(signal: libc::c_int) {
    restore();
    // SAFETY: `signal` and `raise` are async-signal-safe. The default action then ends the program.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
}

extern "C" fn on_window_change(_: libc::c_int) {
    let fd = WINDOW_PIPE.load(Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: `write` is async-signal-safe. A full pipe already holds a change to read.
        unsafe { libc::write(fd, [1u8].as_ptr().cast(), 1) };
    }
}

/// The terminal of this program in raw mode, as ssh puts it, while this lives.
pub struct Raw;

impl Raw {
    /// Nothing when the input is not a terminal.
    pub fn enter() -> Option<Self> {
        // SAFETY: the struct is plain data, so all zeros is a valid value.
        let mut settings: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: `isatty` and `tcgetattr` read the state of descriptor 0 into `settings`.
        if unsafe { libc::isatty(0) } != 1 || unsafe { libc::tcgetattr(0, &mut settings) } != 0 {
            return None;
        }
        let _ = SAVED.set(settings);
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore();
            previous(info);
        }));
        for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM] {
            // SAFETY: the handler only calls async-signal-safe functions.
            unsafe { libc::signal(signal, on_ending_signal as *const () as libc::sighandler_t) };
        }
        let mut raw = settings;
        // SAFETY: `cfmakeraw` changes the copy, and `tcsetattr` reads it.
        unsafe {
            libc::cfmakeraw(&mut raw);
            libc::tcsetattr(0, libc::TCSADRAIN, &raw);
        }
        Some(Self)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        restore();
    }
}

/// The rows and columns of the window, or nothing when the input is not a terminal.
pub fn size() -> Option<(u16, u16)> {
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    // SAFETY: `TIOCGWINSZ` writes one `winsize` into `size`, which outlives the call.
    (unsafe { libc::ioctl(0, libc::TIOCGWINSZ, &mut size) } == 0).then_some((size.ws_row, size.ws_col))
}

/// A pipe that gets a byte on each change of the window size, or nothing when it cannot be made.
fn window_changes() -> Option<File> {
    let mut ends = [-1; 2];
    // SAFETY: `pipe` writes two new descriptors into `ends`.
    if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
        return None;
    }
    for fd in ends {
        // SAFETY: `fcntl` sets flags on descriptors that this process owns.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    // SAFETY: as above. A full pipe must never block the handler.
    unsafe { libc::fcntl(ends[1], libc::F_SETFL, libc::O_NONBLOCK) };
    WINDOW_PIPE.store(ends[1], Ordering::Relaxed);
    // SAFETY: the handler only calls async-signal-safe functions.
    unsafe { libc::signal(libc::SIGWINCH, on_window_change as *const () as libc::sighandler_t) };
    // SAFETY: the read end is a new descriptor that nothing else owns.
    Some(unsafe { File::from_raw_fd(ends[0]) })
}

/// Calls `changed` after each change of the size, until it answers false.
pub fn on_resize(mut changed: impl FnMut() -> bool + Send + 'static) {
    let Some(mut changes) = window_changes() else { return };
    thread::spawn(move || {
        let mut byte = [0u8; 64];
        while matches!(changes.read(&mut byte), Ok(count) if count > 0) && changed() {}
    });
}

/// What the person types.
pub fn input() -> Box<dyn Read> {
    Box::new(std::io::stdin().lock())
}

/// The output with no change of its bytes.
pub fn output() -> Box<dyn Write> {
    Box::new(std::io::stdout().lock())
}

/// A terminal here keeps its window after the program, so there is nothing to hold.
pub fn hold_window() {}
