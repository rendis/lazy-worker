//! Keeps the keyboard out of the bar. A web page takes it on a click, even in a window with `WS_EX_NOACTIVATE`, so the bar
//! gives it back at once to the window that had it. The click still arrives.

use super::BAR;
use std::{
    ffi::c_void,
    ptr::null_mut,
    sync::atomic::{AtomicPtr, Ordering},
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{
        Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK},
        WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow, EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT},
    },
};

static HOOK: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
/// The last window in front that was not the bar.
static OWNER: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

unsafe extern "system" fn on_front(_: HWINEVENTHOOK, _: u32, window: HWND, _: i32, _: i32, _: u32, _: u32) {
    if window != BAR.load(Ordering::Relaxed) {
        OWNER.store(window, Ordering::Relaxed);
        return;
    }
    let owner = OWNER.load(Ordering::Relaxed);
    // The event waits in a queue, so another window may be in front by now.
    if !owner.is_null() && GetForegroundWindow() == window {
        SetForegroundWindow(owner);
    }
}

/// Starts on the thread that runs the event loop, which is where Windows calls back.
pub fn keep_out_of_bar() {
    // SAFETY: the calls take plain values, and the procedure lives as long as the program.
    unsafe {
        OWNER.store(GetForegroundWindow(), Ordering::Relaxed);
        let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), Some(on_front), 0, 0, WINEVENT_OUTOFCONTEXT);
        stop(HOOK.swap(hook, Ordering::Relaxed));
    }
}

pub fn let_bar_go() {
    stop(HOOK.swap(null_mut(), Ordering::Relaxed));
}

fn stop(hook: HWINEVENTHOOK) {
    if !hook.is_null() {
        // SAFETY: the hook came from `SetWinEventHook` on this same thread, and only the one that swaps it out ends it.
        unsafe { UnhookWinEvent(hook) };
    }
}
