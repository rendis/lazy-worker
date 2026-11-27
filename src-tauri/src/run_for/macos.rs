//! The process watch of macOS: a kqueue that reports when a process exits.

use std::{
    ffi::{c_int, c_uint, c_void},
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    ptr,
};

// Layout and values from Darwin's sys/event.h.
#[repr(C)]
struct Kevent {
    ident: u64,
    filter: i16,
    flags: u16,
    fflags: u32,
    data: i64,
    udata: u64,
    ext: [u64; 2],
}

const EVFILT_PROC: i16 = -5;
const EV_ADD: u16 = 0x0001;
const NOTE_EXIT: u32 = 0x8000_0000;
const KEVENT_FLAG_IMMEDIATE: c_uint = 0x000001;

extern "C" {
    fn kqueue() -> c_int;
    fn kevent64(
        queue: c_int,
        changes: *const Kevent,
        change_count: c_int,
        events: *mut Kevent,
        event_count: c_int,
        flags: c_uint,
        timeout: *const c_void,
    ) -> c_int;
}

pub struct ProcessExit(OwnedFd);

impl ProcessExit {
    pub fn watch(pid: u32) -> Result<Self, &'static str> {
        // SAFETY: kqueue has no arguments and returns a new owned descriptor on success.
        let queue = unsafe { kqueue() };
        if queue < 0 {
            return Err("runForProcessUnavailable");
        }
        // SAFETY: Ownership of the new descriptor passes to OwnedFd.
        let queue = unsafe { OwnedFd::from_raw_fd(queue) };
        let change = Kevent {
            ident: pid.into(),
            filter: EVFILT_PROC,
            flags: EV_ADD,
            fflags: NOTE_EXIT,
            data: 0,
            udata: 0,
            ext: [0; 2],
        };
        // SAFETY: The change list has one valid entry. There is no output list or timeout.
        let registered = unsafe {
            kevent64(
                queue.as_raw_fd(),
                &change,
                1,
                ptr::null_mut(),
                0,
                KEVENT_FLAG_IMMEDIATE,
                ptr::null(),
            )
        };
        if registered < 0 {
            return Err("runForProcessUnavailable");
        }
        Ok(Self(queue))
    }

    pub fn is_running(&self) -> Result<bool, &'static str> {
        // SAFETY: The output list has space for one event. There is no change list or timeout.
        let ready = unsafe {
            kevent64(
                self.0.as_raw_fd(),
                ptr::null(),
                0,
                std::mem::MaybeUninit::<Kevent>::uninit().as_mut_ptr(),
                1,
                KEVENT_FLAG_IMMEDIATE,
                ptr::null(),
            )
        };
        match ready {
            0 => Ok(true),
            1 => Ok(false),
            _ if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => Ok(true),
            _ => Err("runForProcessUnavailable"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn process_watcher_reports_exit_without_signaling_the_process() {
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let watcher = ProcessExit::watch(child.id()).unwrap();
        assert_eq!(watcher.is_running(), Ok(true));
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        assert_eq!(watcher.is_running(), Ok(false));
    }
}
