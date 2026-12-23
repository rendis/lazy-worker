//! The macOS adapter of `GlobalShortcut`, built on Carbon's `RegisterEventHotKey`.
//!
//! Carbon hotkeys work on macOS 12–26 without requiring Accessibility or Input Monitoring permissions.

use crate::platform::{
    global_shortcut::{
        GlobalShortcut, Shortcut, ShortcutConflict, ShortcutRegistration, SHORTCUT_INVALID,
        SHORTCUT_IN_USE, SHORTCUT_UNAVAILABLE,
    },
    Code,
};
use std::{
    collections::HashMap,
    ffi::c_void,
    ptr,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex, OnceLock,
    },
};

type OSStatus = i32;
type EventTargetRef = *mut c_void;
type EventHandlerCallRef = *mut c_void;
type EventRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHotKeyRef = *mut c_void;

type EventHandlerUPP = unsafe extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus;

#[repr(C)]
#[derive(Clone, Copy)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

const NO_ERR: OSStatus = 0;
const EVENT_NOT_HANDLED_ERR: OSStatus = -9874;
const EVENT_HOTKEY_EXISTS_ERR: OSStatus = -9878;

const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const K_EVENT_HOTKEY_PRESSED: u32 = 5;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const TYPE_EVENT_HOTKEY_ID: u32 = u32::from_be_bytes(*b"hkid");

const HOTKEY_SIGNATURE: u32 = u32::from_be_bytes(*b"LWKR");

const CMD_KEY: u32 = 1 << 8;
const SHIFT_KEY: u32 = 1 << 9;
const OPTION_KEY: u32 = 1 << 11;
const CONTROL_KEY: u32 = 1 << 12;
const FN_KEY: u32 = 1 << 17;
const ALL_MODIFIERS: u32 = CMD_KEY | SHIFT_KEY | OPTION_KEY | CONTROL_KEY;
/// `kEventHotKeyExclusive` from `Carbon/HIToolbox/CarbonEvents.h`: refuses registration with
/// `eventHotKeyExistsErr` (-9878) when another app already registered the same Carbon hotkey.
const K_EVENT_HOTKEY_EXCLUSIVE: u32 = 1 << 0;
const K_CF_NUMBER_SINT64_TYPE: isize = 4;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, idx: isize) -> *const c_void;
    fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFBooleanGetValue(boolean: *const c_void) -> u8;
    fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> u8;
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const std::ffi::c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn CopySymbolicHotKeys(out_hot_keys: *mut *const c_void) -> OSStatus;
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        target: EventTargetRef,
        handler: EventHandlerUPP,
        num_types: u32,
        list: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> OSStatus;
    fn GetEventParameter(
        event: EventRef,
        name: u32,
        desired_type: u32,
        actual_type: *mut u32,
        buffer_size: u32,
        actual_size: *mut u32,
        data: *mut c_void,
    ) -> OSStatus;
    fn RegisterEventHotKey(
        hot_key_code: u32,
        hot_key_modifiers: u32,
        hot_key_id: EventHotKeyID,
        target: EventTargetRef,
        options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> OSStatus;
    fn UnregisterEventHotKey(hot_key: EventHotKeyRef) -> OSStatus;
}

type Callback = Arc<dyn Fn() + Send + Sync>;

// Carbon initializes shared event tables even during a conflict probe. Serialize the
// native calls and ownership changes so probes cannot race registration or teardown.
static HOTKEY_ACCESS: Mutex<()> = Mutex::new(());
static CALLBACKS: OnceLock<Mutex<HashMap<u32, Callback>>> = OnceLock::new();
/// `(code, modifiers)` pairs currently owned by this process so conflict probing ignores our own active hotkey.
static OWNED_HOTKEYS: OnceLock<Mutex<HashMap<u32, (u32, u32)>>> = OnceLock::new();
static HANDLER_INSTALLED: OnceLock<Result<(), Code>> = OnceLock::new();
static NEXT_ID: AtomicU32 = AtomicU32::new(1);

fn callbacks() -> &'static Mutex<HashMap<u32, Callback>> {
    CALLBACKS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn owned_hotkeys() -> &'static Mutex<HashMap<u32, (u32, u32)>> {
    OWNED_HOTKEYS.get_or_init(|| Mutex::new(HashMap::new()))
}

unsafe extern "C" fn on_hotkey_event(
    _next: EventHandlerCallRef,
    event: EventRef,
    _user_data: *mut c_void,
) -> OSStatus {
    let mut hotkey_id = EventHotKeyID::default();
    let status = GetEventParameter(
        event,
        K_EVENT_PARAM_DIRECT_OBJECT,
        TYPE_EVENT_HOTKEY_ID,
        ptr::null_mut(),
        std::mem::size_of::<EventHotKeyID>() as u32,
        ptr::null_mut(),
        (&mut hotkey_id as *mut EventHotKeyID).cast::<c_void>(),
    );
    if status != NO_ERR || hotkey_id.signature != HOTKEY_SIGNATURE {
        return EVENT_NOT_HANDLED_ERR;
    }
    let handler = callbacks()
        .lock()
        .ok()
        .and_then(|map| map.get(&hotkey_id.id).cloned());
    if let Some(callback) = handler {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || callback()));
        NO_ERR
    } else {
        EVENT_NOT_HANDLED_ERR
    }
}

fn ensure_handler() -> Result<(), Code> {
    *HANDLER_INSTALLED.get_or_init(|| {
        let spec = EventTypeSpec {
            event_class: K_EVENT_CLASS_KEYBOARD,
            event_kind: K_EVENT_HOTKEY_PRESSED,
        };
        let mut handler_ref: EventHandlerRef = ptr::null_mut();
        // SAFETY: `GetApplicationEventTarget` returns the app's Carbon event target; `spec` is valid for the call.
        let status = unsafe {
            InstallEventHandler(
                GetApplicationEventTarget(),
                on_hotkey_event,
                1,
                &spec,
                ptr::null_mut(),
                &mut handler_ref,
            )
        };
        if status == NO_ERR {
            Ok(())
        } else {
            Err(SHORTCUT_UNAVAILABLE)
        }
    })
}

/// Maps a normalized key name to its macOS virtual key code (`Carbon/HIToolbox/Events.h`).
fn key_code(key: &str) -> Option<u32> {
    Some(match key {
        "a" => 0x00,
        "s" => 0x01,
        "d" => 0x02,
        "f" => 0x03,
        "h" => 0x04,
        "g" => 0x05,
        "z" => 0x06,
        "x" => 0x07,
        "c" => 0x08,
        "v" => 0x09,
        "intlbackslash" => 0x0A,
        "b" => 0x0B,
        "q" => 0x0C,
        "w" => 0x0D,
        "e" => 0x0E,
        "r" => 0x0F,
        "y" => 0x10,
        "t" => 0x11,
        "1" => 0x12,
        "2" => 0x13,
        "3" => 0x14,
        "4" => 0x15,
        "6" => 0x16,
        "5" => 0x17,
        "equal" => 0x18,
        "9" => 0x19,
        "7" => 0x1A,
        "minus" => 0x1B,
        "8" => 0x1C,
        "0" => 0x1D,
        "rightbracket" => 0x1E,
        "o" => 0x1F,
        "u" => 0x20,
        "leftbracket" => 0x21,
        "i" => 0x22,
        "p" => 0x23,
        "return" => 0x24,
        "l" => 0x25,
        "j" => 0x26,
        "quote" => 0x27,
        "k" => 0x28,
        "semicolon" => 0x29,
        "backslash" => 0x2A,
        "comma" => 0x2B,
        "slash" => 0x2C,
        "n" => 0x2D,
        "m" => 0x2E,
        "period" => 0x2F,
        "tab" => 0x30,
        "space" => 0x31,
        "grave" => 0x32,
        "f5" => 0x60,
        "f6" => 0x61,
        "f7" => 0x62,
        "f3" => 0x63,
        "f8" => 0x64,
        "f9" => 0x65,
        "f11" => 0x67,
        "f10" => 0x6D,
        "f12" => 0x6F,
        "f4" => 0x76,
        "f2" => 0x78,
        "f1" => 0x7A,
        _ => return None,
    })
}

fn modifier_bits(shortcut: &Shortcut) -> u32 {
    let mut bits = 0u32;
    if shortcut.cmd {
        bits |= CMD_KEY;
    }
    if shortcut.shift {
        bits |= SHIFT_KEY;
    }
    if shortcut.alt {
        bits |= OPTION_KEY;
    }
    if shortcut.ctrl {
        bits |= CONTROL_KEY;
    }
    bits
}

struct CarbonRegistration {
    id: u32,
    raw: usize,
}

impl Drop for CarbonRegistration {
    fn drop(&mut self) {
        let _access = HOTKEY_ACCESS.lock().unwrap_or_else(|err| err.into_inner());
        if let Ok(mut map) = callbacks().lock() {
            map.remove(&self.id);
        }
        if let Ok(mut owned) = owned_hotkeys().lock() {
            owned.remove(&self.id);
        }
        if self.raw != 0 {
            // SAFETY: `self.raw` was created by `RegisterEventHotKey` and is unregistered once here.
            unsafe {
                let _ = UnregisterEventHotKey(self.raw as EventHotKeyRef);
            }
        }
    }
}

impl ShortcutRegistration for CarbonRegistration {}

struct CarbonShortcut;

pub fn adapter() -> Arc<dyn GlobalShortcut> {
    Arc::new(CarbonShortcut)
}

fn is_function_key_code(code: u32) -> bool {
    matches!(
        code,
        0x7A | 0x78 | 0x63 | 0x76 | 0x60 | 0x61 | 0x62 | 0x64 | 0x65 | 0x6D | 0x67 | 0x6F
    )
}

fn system_hotkey_matches(code: u32, modifiers: u32) -> bool {
    let mut raw_array: *const c_void = ptr::null();
    // SAFETY: `CopySymbolicHotKeys` returns a retained `CFArray` on `NO_ERR`, released before returning.
    let status = unsafe { CopySymbolicHotKeys(&mut raw_array) };
    if status != NO_ERR || raw_array.is_null() {
        return false;
    }
    let mut found = false;
    unsafe {
        let key_code_ref = CFStringCreateWithCString(
            ptr::null(),
            c"kHISymbolicHotKeyCode".as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        let key_mods_ref = CFStringCreateWithCString(
            ptr::null(),
            c"kHISymbolicHotKeyModifiers".as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        let key_enabled_ref = CFStringCreateWithCString(
            ptr::null(),
            c"kHISymbolicHotKeyEnabled".as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        if !key_code_ref.is_null() && !key_mods_ref.is_null() && !key_enabled_ref.is_null() {
            let count = CFArrayGetCount(raw_array);
            for idx in 0..count {
                let dict = CFArrayGetValueAtIndex(raw_array, idx);
                if dict.is_null() {
                    continue;
                }
                let enabled = CFDictionaryGetValue(dict, key_enabled_ref);
                if enabled.is_null() || CFBooleanGetValue(enabled) == 0 {
                    continue;
                }
                let code_num = CFDictionaryGetValue(dict, key_code_ref);
                let mods_num = CFDictionaryGetValue(dict, key_mods_ref);
                if code_num.is_null() || mods_num.is_null() {
                    continue;
                }
                let mut entry_code: i64 = -1;
                let mut entry_mods: i64 = 0;
                if CFNumberGetValue(
                    code_num,
                    K_CF_NUMBER_SINT64_TYPE,
                    (&mut entry_code as *mut i64).cast::<c_void>(),
                ) == 0
                    || CFNumberGetValue(
                        mods_num,
                        K_CF_NUMBER_SINT64_TYPE,
                        (&mut entry_mods as *mut i64).cast::<c_void>(),
                    ) == 0
                {
                    continue;
                }
                let raw_mods = entry_mods as u32;
                // Ignore Globe/Fn shortcuts (e.g. Fn+Ctrl+F window tiling) when checking regular non-function keys.
                if !is_function_key_code(code) && (raw_mods & FN_KEY) != 0 {
                    continue;
                }
                if entry_code == i64::from(code) && (raw_mods & ALL_MODIFIERS) == modifiers {
                    found = true;
                    break;
                }
            }
        }
        if !key_code_ref.is_null() {
            CFRelease(key_code_ref);
        }
        if !key_mods_ref.is_null() {
            CFRelease(key_mods_ref);
        }
        if !key_enabled_ref.is_null() {
            CFRelease(key_enabled_ref);
        }
        CFRelease(raw_array);
    }
    found
}

/// Probes whether another app currently holds `(code, modifiers)` via Carbon `kEventHotKeyExclusive`.
/// Skips shortcuts already owned by this process so our own active hotkey is never reported as a conflict.
fn other_app_holds_hotkey(code: u32, modifiers: u32) -> bool {
    let owned_by_us = owned_hotkeys()
        .lock()
        .ok()
        .is_some_and(|map| map.values().any(|&pair| pair == (code, modifiers)));
    if owned_by_us {
        return false;
    }
    let probe_id = EventHotKeyID {
        signature: HOTKEY_SIGNATURE,
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
    };
    let mut raw: EventHotKeyRef = ptr::null_mut();
    // SAFETY: probes with `kEventHotKeyExclusive` and immediately unregisters if granted.
    let status = unsafe {
        RegisterEventHotKey(
            code,
            modifiers,
            probe_id,
            GetApplicationEventTarget(),
            K_EVENT_HOTKEY_EXCLUSIVE,
            &mut raw,
        )
    };
    if !raw.is_null() {
        // SAFETY: `raw` was just allocated by `RegisterEventHotKey` above.
        unsafe {
            let _ = UnregisterEventHotKey(raw);
        }
    }
    status == EVENT_HOTKEY_EXISTS_ERR
}

pub fn launcher_shortcuts() -> [Shortcut; 4] {
    let keys = |alt, cmd, ctrl, shift, key: &str| Shortcut { enabled: true, alt, cmd, ctrl, shift, key: key.into() };
    [
        keys(true, false, false, false, "space"),
        keys(false, true, false, true, "space"),
        keys(false, false, true, false, "space"),
        keys(true, false, false, false, "k"),
    ]
}

impl GlobalShortcut for CarbonShortcut {
    fn check_conflict(&self, shortcut: &Shortcut) -> Option<ShortcutConflict> {
        let _access = HOTKEY_ACCESS.lock().unwrap_or_else(|err| err.into_inner());
        let normalized = shortcut.normalized().ok()?;
        let code = key_code(&normalized.key)?;
        let modifiers = modifier_bits(&normalized);
        if system_hotkey_matches(code, modifiers) {
            return Some(ShortcutConflict::System);
        }
        if other_app_holds_hotkey(code, modifiers) {
            return Some(ShortcutConflict::InUse);
        }
        None
    }

    fn register(
        &self,
        _: crate::platform::Purpose, shortcut: &Shortcut,
        on_press: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Box<dyn ShortcutRegistration>, Code> {
        let _access = HOTKEY_ACCESS.lock().unwrap_or_else(|err| err.into_inner());
        let normalized = shortcut.normalized()?;
        let code = key_code(&normalized.key).ok_or(SHORTCUT_INVALID)?;
        let modifiers = modifier_bits(&normalized);
        if system_hotkey_matches(code, modifiers) {
            return Err(SHORTCUT_IN_USE);
        }
        ensure_handler()?;

        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let hotkey_id = EventHotKeyID {
            signature: HOTKEY_SIGNATURE,
            id,
        };
        if let Ok(mut map) = callbacks().lock() {
            map.insert(id, Arc::from(on_press));
        }
        let mut raw: EventHotKeyRef = ptr::null_mut();
        // SAFETY: `GetApplicationEventTarget` is valid for the running app; `kEventHotKeyExclusive` refuses
        // registration when another app already owns this hotkey.
        let status = unsafe {
            RegisterEventHotKey(
                code,
                modifiers,
                hotkey_id,
                GetApplicationEventTarget(),
                K_EVENT_HOTKEY_EXCLUSIVE,
                &mut raw,
            )
        };
        if status != NO_ERR || raw.is_null() {
            if let Ok(mut map) = callbacks().lock() {
                map.remove(&id);
            }
            return Err(if status == EVENT_HOTKEY_EXISTS_ERR {
                SHORTCUT_IN_USE
            } else {
                SHORTCUT_UNAVAILABLE
            });
        }
        if let Ok(mut owned) = owned_hotkeys().lock() {
            owned.insert(id, (code, modifiers));
        }
        Ok(Box::new(CarbonRegistration {
            id,
            raw: raw as usize,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::global_shortcut::ALLOWED_KEYS;

    #[test]
    fn every_allowed_key_has_a_macos_virtual_key_code() {
        for key in ALLOWED_KEYS {
            assert!(key_code(key).is_some(), "missing macOS key code for {key}");
        }
    }

    #[test]
    fn option_space_maps_to_expected_carbon_bits() {
        let shortcut = Shortcut::default();
        assert_eq!(key_code(&shortcut.key), Some(0x31));
        assert_eq!(modifier_bits(&shortcut), OPTION_KEY);
    }

    #[test]
    fn symbolic_hotkey_query_runs_cleanly() {
        assert_eq!(K_EVENT_HOTKEY_EXCLUSIVE, 1);
        let adapter = CarbonShortcut;
        // Ensures CopySymbolicHotKeys FFI succeeds and releases its CFArray cleanly without panicking.
        let _ = adapter.check_conflict(&Shortcut::default());
    }

    #[test]
    fn register_and_unregister_unused_shortcut_succeeds() {
        // The exclusive combination is shared by every parallel copy of this suite.
        let lock = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        lock.lock().unwrap();
        let adapter = CarbonShortcut;
        let combo = Shortcut {
            enabled: true,
            alt: true,
            cmd: true,
            ctrl: true,
            shift: true,
            key: "f12".into(),
        };
        let reg = adapter.register(crate::platform::Purpose::Launcher, &combo, Box::new(|| {})).expect("exclusive hotkey registration should succeed");
        // Our own active hotkey must not self-report as a conflict while registered.
        assert_eq!(adapter.check_conflict(&combo), None);
        drop(reg);
    }
}
