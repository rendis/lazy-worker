//! Opening a thing the way a double click does, through the shell of Windows.

use super::registry::wide;
use std::{mem::size_of, os::windows::io::{FromRawHandle, OwnedHandle, AsRawHandle}, path::Path, ptr::{null, null_mut}, thread};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_CANCELLED},
    System::{
        Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE},
        Threading::{WaitForSingleObject, INFINITE},
    },
    UI::{
        Shell::{ShellExecuteExW, ShellExecuteW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
        WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL},
    },
};

/// Any answer up to this one is an error (`ShellExecuteW`).
const LAST_ERROR: isize = 32;

/// Runs `work` in an apartment. The shell may hand a call to a COM extension, which needs one, and a thread of its own has
/// one for sure.
pub(super) fn in_apartment<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    thread::spawn(move || {
        // SAFETY: the reserved pointer is null, and a success is balanced below.
        let started = unsafe { CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) };
        let answer = work();
        if started >= 0 {
            // SAFETY: it ends the start above, on the same thread.
            unsafe { CoUninitialize() };
        }
        answer
    })
    .join()
    .ok()
}

/// Opens an address, a file, or a folder with the program that Windows has for it. Returns whether one took it.
pub fn open(target: &str) -> bool {
    let target = wide(target);
    in_apartment(move || {
        // SAFETY: both texts end with zero and live through the call. The rest may be null.
        let answer = unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), target.as_ptr(), null(), null(), SW_SHOWNORMAL) };
        answer as isize > LAST_ERROR
    })
    .unwrap_or(false)
}

/// Runs a program of Windows as an administrator and waits until it ends. Windows asks the person first, on its own
/// screen, and `adminCanceled` says that they answered no. Give it fixed words only.
pub fn run_as_administrator(program: &Path, arguments: &'static str) -> Result<(), &'static str> {
    let program = wide(&program.to_string_lossy());
    in_apartment(move || {
        let (verb, arguments) = (wide("runas"), wide(arguments));
        let mut run = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: verb.as_ptr(),
            lpFile: program.as_ptr(),
            lpParameters: arguments.as_ptr(),
            nShow: SW_HIDE,
            ..Default::default()
        };
        // SAFETY: the structure says its size, and its texts end with zero and live through the call.
        if unsafe { ShellExecuteExW(&mut run) } == 0 {
            // SAFETY: it reads the error of the call above, on the same thread.
            return Err(if unsafe { GetLastError() } == ERROR_CANCELLED { "adminCanceled" } else { "adminPromptFailed" });
        }
        if run.hProcess.is_null() {
            return Err("adminPromptFailed");
        }
        // SAFETY: the call above gave this handle to us.
        let process = unsafe { OwnedHandle::from_raw_handle(run.hProcess) };
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(process.as_raw_handle(), INFINITE) };
        Ok(())
    })
    .unwrap_or(Err("adminPromptFailed"))
}
