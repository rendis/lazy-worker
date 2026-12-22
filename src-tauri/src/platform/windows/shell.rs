//! Opening a thing the way a double click does, through the shell of Windows.

use super::registry::wide;
use std::{ptr::null, thread};
use windows_sys::Win32::{
    System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE},
    UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
};

/// Any answer up to this one is an error (`ShellExecuteW`).
const LAST_ERROR: isize = 32;

/// Opens an address, a file, or a folder with the program that Windows has for it. Returns whether one took it.
pub fn open(target: &str) -> bool {
    let target = wide(target);
    // The shell may hand the call to a COM extension, which needs an apartment. A thread of its own has one for sure.
    thread::spawn(move || {
        // SAFETY: the reserved pointer is null, and a success is balanced below.
        let started = unsafe { CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) };
        // SAFETY: both texts end with zero and live through the call. The rest may be null.
        let answer = unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), target.as_ptr(), null(), null(), SW_SHOWNORMAL) };
        if started >= 0 {
            // SAFETY: it ends the start above, on the same thread.
            unsafe { CoUninitialize() };
        }
        answer as isize > LAST_ERROR
    })
    .join()
    .unwrap_or(false)
}
