//! The Windows adapter of `GlobalShortcut`, over `RegisterHotKey`. It asks for no permission.
//!
//! Windows tells a press to the window that registered the keys, and only the thread of that window may release them. So
//! one hidden window of the thread of the event loop holds them all.

use crate::platform::{
    global_shortcut::SHORTCUT_INVALID, Code, GlobalShortcut, Shortcut, ShortcutConflict, ShortcutRegistration, SHORTCUT_IN_USE,
    SHORTCUT_UNAVAILABLE,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    panic::AssertUnwindSafe,
    ptr::{null, null_mut},
    rc::Rc,
    sync::Arc,
};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_HOTKEY_ALREADY_REGISTERED, HWND, LPARAM, LRESULT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{
            MapVirtualKeyW, RegisterHotKey, UnregisterHotKey, MAPVK_VSC_TO_VK_EX, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_F12,
            VK_F4, VK_SPACE, VK_TAB,
        },
        WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, RegisterClassW, HWND_MESSAGE, WM_HOTKEY, WNDCLASSW},
    },
};

/// The largest identifier that an application may give to its keys.
const LAST_ID: i32 = 0xBFFF;

pub fn adapter() -> Arc<dyn GlobalShortcut> {
    Arc::new(HotKeys)
}

/// Alt+Space opens the menu of a window, which people who use no mouse need. A combination with Ctrl and Alt writes a
/// character on many keyboards, and one with the Windows key belongs to the system.
pub fn launcher_shortcuts() -> [Shortcut; 4] {
    let keys = |ctrl, alt, key: &str| Shortcut { enabled: true, alt, cmd: false, ctrl, shift: true, key: key.into() };
    [keys(false, true, "space"), keys(true, false, "space"), keys(false, true, "k"), keys(true, false, "k")]
}

struct HotKeys;

struct Held {
    modifiers: u32,
    key: u32,
    on_press: Rc<dyn Fn()>,
}

#[derive(Default)]
struct Keys {
    window: Option<HWND>,
    held: HashMap<i32, Held>,
    last: i32,
}

thread_local! {
    /// The window and the keys of this thread.
    static KEYS: RefCell<Keys> = RefCell::default();
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe extern "system" fn on_message(window: HWND, message: u32, id: WPARAM, more: LPARAM) -> LRESULT {
    if message != WM_HOTKEY {
        return DefWindowProcW(window, message, id, more);
    }
    // The callback may take or release keys, so it runs with nothing borrowed.
    let on_press = KEYS.with_borrow(|keys| keys.held.get(&(id as i32)).map(|held| held.on_press.clone()));
    if let Some(on_press) = on_press {
        let _ = std::panic::catch_unwind(AssertUnwindSafe(|| on_press()));
    }
    0
}

impl Keys {
    fn window(&mut self) -> Result<HWND, Code> {
        if let Some(window) = self.window {
            return Ok(window);
        }
        let class = wide("LazyWorkerHotKeys");
        // SAFETY: the class and the name outlive the calls. A class that exists already is the same one.
        let window = unsafe {
            let module = GetModuleHandleW(null());
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: module, lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
            CreateWindowExW(0, class.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), module, null())
        };
        if window.is_null() {
            return Err(SHORTCUT_UNAVAILABLE);
        }
        self.window = Some(window);
        Ok(window)
    }

    /// Takes the keys, and answers the number they got.
    fn take(&mut self, modifiers: u32, key: u32) -> Result<i32, Code> {
        let window = self.window()?;
        let id = (1..=LAST_ID).map(|step| (self.last + step - 1) % LAST_ID + 1).find(|id| !self.held.contains_key(id)).ok_or(SHORTCUT_UNAVAILABLE)?;
        self.last = id;
        // SAFETY: the window belongs to this thread and lives as long as it.
        if unsafe { RegisterHotKey(window, id, modifiers | MOD_NOREPEAT, key) } != 0 {
            return Ok(id);
        }
        // SAFETY: the call takes nothing.
        Err(if unsafe { GetLastError() } == ERROR_HOTKEY_ALREADY_REGISTERED { SHORTCUT_IN_USE } else { SHORTCUT_UNAVAILABLE })
    }

    fn release(&self, id: i32) {
        if let Some(window) = self.window {
            // SAFETY: as in `take`.
            unsafe { UnregisterHotKey(window, id) };
        }
    }
}

/// The place of a key on the keyboard, as the hardware numbers it. A shortcut is recorded by place, not by letter.
fn place(key: &str) -> Option<u32> {
    const ROWS: [(u32, &[&str]); 5] = [
        (0x02, &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "minus", "equal"]),
        (0x0F, &["tab", "q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "leftbracket", "rightbracket", "return"]),
        (0x1E, &["a", "s", "d", "f", "g", "h", "j", "k", "l", "semicolon", "quote", "grave"]),
        (0x2B, &["backslash", "z", "x", "c", "v", "b", "n", "m", "comma", "period", "slash"]),
        (0x3B, &["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10"]),
    ];
    match key {
        "space" => Some(0x39),
        "intlbackslash" => Some(0x56),
        "f11" => Some(0x57),
        "f12" => Some(0x58),
        _ => ROWS.iter().find_map(|(first, row)| row.iter().position(|name| *name == key).map(|index| first + index as u32)),
    }
}

/// The key that this place is on the keyboard layout of now.
fn key_code(key: &str) -> Option<u32> {
    // SAFETY: the call takes plain values.
    let code = unsafe { MapVirtualKeyW(place(key)?, MAPVK_VSC_TO_VK_EX) };
    (code != 0).then_some(code)
}

fn modifiers(shortcut: &Shortcut) -> u32 {
    [(shortcut.alt, MOD_ALT), (shortcut.ctrl, MOD_CONTROL), (shortcut.shift, MOD_SHIFT), (shortcut.cmd, MOD_WIN)]
        .into_iter()
        .filter_map(|(down, bit)| down.then_some(bit))
        .sum()
}

/// Whether Windows keeps these keys: all with the Windows key, F12 for debuggers, and the ones that move between windows.
fn belongs_to_system(modifiers: u32, key: u32) -> bool {
    let alt_with = |other: u32| modifiers & !other == MOD_ALT;
    modifiers & MOD_WIN != 0
        || key == u32::from(VK_F12)
        || key == u32::from(VK_TAB) && alt_with(MOD_SHIFT | MOD_CONTROL)
        || [VK_SPACE, VK_F4].map(u32::from).contains(&key) && modifiers == MOD_ALT
}

struct Registration(i32);

impl ShortcutRegistration for Registration {}

impl Drop for Registration {
    fn drop(&mut self) {
        let _ = KEYS.try_with(|keys| {
            let held = keys.try_borrow_mut().ok().and_then(|mut keys| {
                keys.release(self.0);
                keys.held.remove(&self.0)
            });
            drop(held);
        });
    }
}

impl GlobalShortcut for HotKeys {
    fn check_conflict(&self, shortcut: &Shortcut) -> Option<ShortcutConflict> {
        let shortcut = shortcut.normalized().ok()?;
        let (modifiers, key) = (modifiers(&shortcut), key_code(&shortcut.key)?);
        if belongs_to_system(modifiers, key) {
            return Some(ShortcutConflict::System);
        }
        KEYS.with_borrow_mut(|keys| {
            if keys.held.values().any(|held| held.modifiers == modifiers && held.key == key) {
                return None;
            }
            match keys.take(modifiers, key) {
                Ok(id) => {
                    keys.release(id);
                    None
                }
                Err(code) => (code == SHORTCUT_IN_USE).then_some(ShortcutConflict::InUse),
            }
        })
    }

    fn register(&self, _: crate::platform::Purpose, shortcut: &Shortcut, on_press: Box<dyn Fn() + Send + Sync>) -> Result<Box<dyn ShortcutRegistration>, Code> {
        let shortcut = shortcut.normalized()?;
        let (modifiers, key) = (modifiers(&shortcut), key_code(&shortcut.key).ok_or(SHORTCUT_INVALID)?);
        if belongs_to_system(modifiers, key) {
            return Err(SHORTCUT_IN_USE);
        }
        KEYS.with_borrow_mut(|keys| {
            let id = keys.take(modifiers, key)?;
            keys.held.insert(id, Held { modifiers, key, on_press: Rc::from(on_press as Box<dyn Fn()>) });
            Ok(Box::new(Registration(id)) as Box<dyn ShortcutRegistration>)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::global_shortcut::ALLOWED_KEYS;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

    #[test]
    fn every_allowed_key_has_a_place_of_its_own() {
        let mut places: Vec<_> = ALLOWED_KEYS.iter().map(|key| place(key).unwrap_or_else(|| panic!("no place for {key}"))).collect();
        places.sort_unstable();
        places.dedup();
        assert_eq!(places.len(), ALLOWED_KEYS.len());
        assert_eq!(key_code("space"), Some(u32::from(VK_SPACE)));
        assert_eq!(key_code("f12"), Some(u32::from(VK_F12)));
        assert_eq!(key_code("return"), Some(0x0D));
        assert_eq!(key_code("5"), Some(u32::from(b'5')));
    }

    #[test]
    fn the_keys_of_the_system_are_never_offered_nor_taken() {
        let keys = |alt, cmd, shift, key: &str| Shortcut { enabled: true, alt, cmd, ctrl: false, shift, key: key.into() };
        for taken in [keys(true, false, false, "space"), keys(true, false, true, "tab"), keys(false, true, false, "k"), keys(true, false, true, "f12")] {
            assert_eq!(HotKeys.check_conflict(&taken), Some(ShortcutConflict::System), "{taken:?}");
            assert_eq!(HotKeys.register(crate::platform::Purpose::Launcher, &taken, Box::new(|| {})).err(), Some(SHORTCUT_IN_USE));
        }
        for free in launcher_shortcuts() {
            assert!(!belongs_to_system(modifiers(&free), key_code(&free.key).unwrap()), "{free:?}");
        }
    }

    #[test]
    fn a_press_calls_its_action_until_the_keys_are_released() {
        // No other test, and no app, takes these.
        let keys = Shortcut { enabled: true, alt: true, cmd: false, ctrl: true, shift: true, key: "f11".into() };
        let presses = Arc::new(AtomicU32::new(0));
        let count = presses.clone();
        let registration = HotKeys.register(crate::platform::Purpose::Launcher, &keys, Box::new(move || drop(count.fetch_add(1, Ordering::Relaxed)))).unwrap();
        let (window, id) = KEYS.with_borrow(|keys| (keys.window.unwrap(), *keys.held.keys().next().unwrap()));
        // SAFETY: the window belongs to this thread.
        let press = || unsafe { SendMessageW(window, WM_HOTKEY, id as WPARAM, 0) };
        press();
        assert_eq!(presses.load(Ordering::Relaxed), 1);
        assert_eq!(HotKeys.check_conflict(&keys), None, "its own keys are no conflict");
        // Another thread stands for another app: Windows gives the keys to one window only.
        let elsewhere = |keys: Shortcut| std::thread::spawn(move || HotKeys.check_conflict(&keys)).join().unwrap();
        assert_eq!(elsewhere(keys.clone()), Some(ShortcutConflict::InUse));
        drop(registration);
        press();
        assert_eq!(presses.load(Ordering::Relaxed), 1);
        assert_eq!(elsewhere(keys), None);
    }
}
