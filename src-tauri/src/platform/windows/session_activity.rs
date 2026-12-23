//! The Windows adapter of `SessionActivity`: the last input of this session, and whether its screen is locked.

use crate::platform::SessionActivity;
use std::{ptr::null_mut, sync::Arc, time::Duration};
use windows_sys::Win32::{
    System::{
        RemoteDesktop::{
            WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION,
            WTS_SESSIONSTATE_LOCK,
        },
        SystemInformation::GetTickCount,
    },
    UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
};

pub fn adapter() -> Arc<dyn SessionActivity> {
    Arc::new(Session)
}

struct Session;

/// How long ago the last input of this session came.
pub fn idle() -> Option<Duration> {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: the struct is valid and names its size.
    if unsafe { GetLastInputInfo(&mut last) } == 0 {
        return None;
    }
    // Both count milliseconds in 32 bits and start again after 49 days, which the subtraction follows.
    // SAFETY: the call takes nothing.
    let now = unsafe { GetTickCount() };
    Some(Duration::from_millis(now.wrapping_sub(last.dwTime).into()))
}

impl SessionActivity for Session {
    fn screen_locked(&self) -> bool {
        let (mut info, mut size) = (null_mut(), 0);
        // SAFETY: the two places are valid, and the memory that the call answers is freed below.
        let answered = unsafe {
            WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut info, &mut size)
        };
        if answered == 0 || info.is_null() {
            return false;
        }
        // SAFETY: an answer of this size is one `WTSINFOEXW`, and a level of 1 says that its first form is the valid one.
        let locked = size as usize >= size_of::<WTSINFOEXW>() && unsafe {
            let info = &*info.cast::<WTSINFOEXW>();
            info.Level == 1 && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32
        };
        // SAFETY: the memory came from the call above and is not used again.
        unsafe { WTSFreeMemory(info.cast()) };
        locked
    }

    fn idle_seconds(&self) -> u64 {
        idle().map_or(0, |idle| idle.as_secs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_answers() {
        assert!(idle().is_some());
        let _ = Session.screen_locked();
    }
}
