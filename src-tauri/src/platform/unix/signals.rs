//! The signals that a new session starts with.
//!
//! A process inherits the signals that its parent ignored and the ones it blocked, through `exec`
//! too. A program started from a script in the background, for one, ignores SIGINT and SIGQUIT, and
//! a shell that starts that way can never take them back: its jobs then ignore Ctrl-C. `login` and
//! `sshd` give a new session the default of every signal, and so does the helper for the shell it
//! starts (`remote/helper.rs`).

/// The exit code of a process that a hangup ended, as a shell reports it.
#[cfg(test)]
pub const HANGUP_EXIT: i32 = 128 + libc::SIGHUP;

/// Gives every signal its default action and blocks none. It calls only `signal` and
/// `sigprocmask`, which are async-signal-safe, so it may run in a child between `fork` and `exec`.
pub fn reset_signals() {
    // macOS numbers its signals 1 to 31 and Linux up to 64 with the real-time ones; the libc crate
    // names no bound for macOS. A number past the last one is refused without harm.
    const LAST_SIGNAL: libc::c_int = 64;
    // SAFETY: `signal` and `sigprocmask` only change the signal state of this process. SIGKILL and
    // SIGSTOP cannot change, and the call for them fails without harm.
    unsafe {
        for signal in 1..=LAST_SIGNAL {
            libc::signal(signal, libc::SIG_DFL);
        }
        let mut none: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut none);
        libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
    }
}
