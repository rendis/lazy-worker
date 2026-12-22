//! What Windows tells about the screens, sleep and the lock, to a hidden window. A window that only gets messages
//! (`HWND_MESSAGE`) would not do: it gets no broadcast.

use super::FAILED;
use crate::platform::{
    whiteboard_host::{HostEvent, HostWatch},
    Code,
};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{
        LibraryLoader::GetModuleHandleW,
        Power::{RegisterPowerSettingNotification, UnregisterPowerSettingNotification, HPOWERNOTIFY, POWERBROADCAST_SETTING},
        RemoteDesktop::{WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION},
        SystemServices::GUID_CONSOLE_DISPLAY_STATE,
    },
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, PostMessageW, RegisterClassW, SetWindowLongPtrW, DEVICE_NOTIFY_WINDOW_HANDLE,
        GWLP_USERDATA, PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_NCDESTROY, WM_POWERBROADCAST, WM_SETTINGCHANGE,
        WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP, WTS_SESSION_LOCK,
    },
};

struct State {
    on_event: Box<dyn Fn(HostEvent) + Send + Sync>,
    display_power: HPOWERNOTIFY,
}

fn event_of(message: u32, wide: WPARAM, long: LPARAM) -> Option<HostEvent> {
    match message {
        // The second one also tells that the taskbar moved, which changes the room that is left.
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => Some(HostEvent::DisplaysChanged),
        WM_WTSSESSION_CHANGE if wide as u32 == WTS_SESSION_LOCK => Some(HostEvent::ScreenLocked),
        WM_POWERBROADCAST if wide as u32 == PBT_APMSUSPEND => Some(HostEvent::SystemWillSleep),
        WM_POWERBROADCAST if wide as u32 == PBT_POWERSETTINGCHANGE && long != 0 => {
            // SAFETY: Windows sends the setting with this message. The one this window asked for is a number of 32 bits.
            let state = unsafe {
                let setting = long as *const POWERBROADCAST_SETTING;
                (&raw const (*setting).Data).cast::<u32>().read_unaligned()
            };
            // 0 is off. 1 is on, and 2 is dimmed.
            (state == 0).then_some(HostEvent::SystemWillSleep)
        }
        _ => None,
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut State;
    if !state.is_null() {
        match message {
            WM_DESTROY => {
                WTSUnRegisterSessionNotification(window);
                UnregisterPowerSettingNotification((*state).display_power);
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                drop(Box::from_raw(state));
            }
            _ => {
                if let Some(event) = event_of(message, wide, long) {
                    let on_event = &(*state).on_event;
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_event(event)));
                }
            }
        }
    }
    DefWindowProcW(window, message, wide, long)
}

struct Watch(HWND);

// SAFETY: another thread only posts a message to the window.
unsafe impl Send for Watch {}

impl HostWatch for Watch {}

impl Drop for Watch {
    /// Only the thread of a window destroys it, which is what a window does when it is asked to close.
    fn drop(&mut self) {
        // SAFETY: the call takes plain values.
        unsafe { PostMessageW(self.0, WM_CLOSE, 0, 0) };
    }
}

/// Starts on the thread that runs the event loop.
pub fn start(on_event: Box<dyn Fn(HostEvent) + Send + Sync>) -> Result<Box<dyn HostWatch>, Code> {
    open(on_event).map(|watch| Box::new(watch) as Box<dyn HostWatch>)
}

fn open(on_event: Box<dyn Fn(HostEvent) + Send + Sync>) -> Result<Watch, Code> {
    let class: Vec<u16> = "LazyWorkerBoardsWatch\0".encode_utf16().collect();
    // SAFETY: the class outlives the calls, and one that exists already is the same one. The window owns `state` from the
    // moment it has it, and frees it at its end.
    unsafe {
        let module = GetModuleHandleW(null());
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: module, lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        let window = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), null(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), module, null());
        if window.is_null() {
            return Err(FAILED);
        }
        if WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) == 0 {
            DestroyWindow(window);
            return Err(FAILED);
        }
        let display_power = RegisterPowerSettingNotification(window, &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        SetWindowLongPtrW(window, GWLP_USERDATA, Box::into_raw(Box::new(State { on_event, display_power })) as isize);
        Ok(Watch(window))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, IsWindow, PeekMessageW, SendMessageW, MSG, PM_REMOVE};

    #[test]
    fn it_tells_a_lock_a_sleep_and_a_change_of_screens_until_it_is_dropped() {
        let told = Arc::new(Mutex::new(Vec::new()));
        let list = told.clone();
        let Ok(_) = open(Box::new(move |event| list.lock().unwrap().push(event))).map(|watch| {
            // SAFETY: the window belongs to this thread, and the messages are plain values.
            unsafe {
                let window = watch.0;
                told.lock().unwrap().clear();
                SendMessageW(window, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as WPARAM, 0);
                SendMessageW(window, WM_POWERBROADCAST, PBT_APMSUSPEND as WPARAM, 0);
                SendMessageW(window, WM_DISPLAYCHANGE, 32, 0);
                assert_eq!(*told.lock().unwrap(), [HostEvent::ScreenLocked, HostEvent::SystemWillSleep, HostEvent::DisplaysChanged]);
                drop(watch);
                let mut message: MSG = std::mem::zeroed();
                while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&message);
                }
                assert_eq!(IsWindow(window), 0);
            }
        }) else {
            println!("skipped: this session has no desktop services");
            return;
        };
        assert_eq!(Arc::strong_count(&told), 1, "the end of the window frees what it held");
    }
}
