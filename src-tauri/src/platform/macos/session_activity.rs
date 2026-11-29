//! The macOS adapter of `SessionActivity`: the session dictionary of Core Graphics says whether the screen is
//! locked, and the event source says how long ago the last input came.

use crate::platform::SessionActivity;
use objc2::{msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSDictionary, NSString};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn SessionActivity> {
    Arc::new(Macos)
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGSessionCopyCurrentDictionary() -> *mut NSDictionary<NSString, AnyObject>;
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
}

/// `kCGEventSourceStateCombinedSessionState` and `kCGAnyInputEventType`.
const COMBINED_SESSION: i32 = 0;
const ANY_INPUT: u32 = u32::MAX;

struct Macos;

impl SessionActivity for Macos {
    fn screen_locked(&self) -> bool {
        // SAFETY: the call returns a dictionary that the caller owns (a "Copy" function), or null.
        let Some(session) = (unsafe { Retained::from_raw(CGSessionCopyCurrentDictionary()) }) else {
            return false;
        };
        let key = NSString::from_str("CGSSessionScreenIsLocked");
        // SAFETY: `objectForKey:` returns an object or null; `boolValue` is sent only to a non-null NSNumber.
        unsafe {
            let value: *mut AnyObject = msg_send![&*session, objectForKey: &*key];
            !value.is_null() && msg_send![value, boolValue]
        }
    }

    fn idle_seconds(&self) -> u64 {
        // SAFETY: a plain query with constant arguments.
        let seconds = unsafe { CGEventSourceSecondsSinceLastEventType(COMBINED_SESSION, ANY_INPUT) };
        if seconds.is_finite() && seconds > 0.0 {
            seconds as u64
        } else {
            0
        }
    }
}
