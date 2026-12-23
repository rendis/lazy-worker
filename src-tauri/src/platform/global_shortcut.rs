//! A system-wide keyboard shortcut that wakes an action even when the app has no focused window.
//!
//! Callers register and drop registrations from the thread that owns the application event loop.

use super::Code;
use serde::{Deserialize, Serialize};

/// The shortcut cannot be registered because its key or modifiers are invalid.
pub const SHORTCUT_INVALID: Code = "shortcutInvalid";
/// The system already assigned this shortcut to another app or system action.
pub const SHORTCUT_IN_USE: Code = "shortcutInUse";
/// The system refused to register the shortcut for another reason.
pub const SHORTCUT_UNAVAILABLE: Code = "shortcutUnavailable";

/// A system-wide shortcut configuration stored in preferences.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Shortcut {
    pub enabled: bool,
    pub alt: bool,
    pub cmd: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub key: String,
}

/// The keys that open the launcher on this system, and the ones it suggests beside them.
pub fn launcher_shortcuts() -> [Shortcut; 4] {
    super::imp::launcher_shortcuts()
}

/// The keys of the launcher until the person picks others.
impl Default for Shortcut {
    fn default() -> Self {
        let [first, ..] = launcher_shortcuts();
        first
    }
}

/// Every key name accepted in a global shortcut.
pub const ALLOWED_KEYS: &[&str] = &[
    "space",
    "return",
    "tab",
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m",
    "n", "o", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z",
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
    "minus", "equal", "leftbracket", "rightbracket", "backslash",
    "semicolon", "quote", "comma", "period", "slash", "grave", "intlbackslash",
    "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12",
];

fn is_function_key(key: &str) -> bool {
    matches!(
        key,
        "f1" | "f2" | "f3" | "f4" | "f5" | "f6" | "f7" | "f8" | "f9" | "f10" | "f11" | "f12"
    )
}

impl Shortcut {
    /// Returns a canonical copy (lowercased, trimmed key) and checks that it is safe to register.
    /// An empty key represents an intentionally unassigned shortcut (cleared by the user).
    /// Non-function keys require at least one non-shift modifier so ordinary typing is never intercepted.
    pub fn normalized(&self) -> Result<Self, Code> {
        let key = self.key.trim().to_ascii_lowercase();
        if key.is_empty() {
            return Ok(Self {
                enabled: self.enabled,
                alt: false,
                cmd: false,
                ctrl: false,
                shift: false,
                key,
            });
        }
        if !ALLOWED_KEYS.contains(&key.as_str()) {
            return Err(SHORTCUT_INVALID);
        }
        if self.enabled && !is_function_key(&key) && !(self.alt || self.cmd || self.ctrl) {
            return Err(SHORTCUT_INVALID);
        }
        Ok(Self {
            enabled: self.enabled,
            alt: self.alt,
            cmd: self.cmd,
            ctrl: self.ctrl,
            shift: self.shift,
            key,
        })
    }
}

/// Why a shortcut cannot be used cleanly on this system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ShortcutConflict {
    /// Assigned to an enabled OS system shortcut (e.g. Spotlight, Input Sources, Screenshots).
    System,
    /// Refused by the OS because another registration already owns it.
    InUse,
    /// Could not be registered on this system.
    Unavailable,
}

/// An active system shortcut registration. Dropping it unregisters the shortcut.
pub trait ShortcutRegistration: Send {}

/// What a shortcut opens, for a system that names it to the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Launcher,
    Boards,
    /// Hides or shows what the person drew on the screen.
    HideMarks,
    ClearMarks,
}

impl Purpose {
    pub fn id(self) -> &'static str {
        match self {
            Self::Launcher => "launcher",
            Self::Boards => "boards",
            Self::HideMarks => "hide-marks",
            Self::ClearMarks => "clear-marks",
        }
    }

    pub fn title(self) -> &'static str {
        match (self, crate::preferences::speaks_spanish(crate::preferences::language_now())) {
            (Self::Launcher, false) => "Open the Quick launcher",
            (Self::Launcher, true) => "Abrir el Buscador rápido",
            (Self::Boards, false) => "Annotate the screen",
            (Self::Boards, true) => "Anotar la pantalla",
            (Self::HideMarks, false) => "Hide or show the marks on the screen",
            (Self::HideMarks, true) => "Ocultar o mostrar las marcas de la pantalla",
            (Self::ClearMarks, false) => "Clear the marks on the screen",
            (Self::ClearMarks, true) => "Vaciar las marcas de la pantalla",
        }
    }
}

pub trait GlobalShortcut: Send + Sync {
    /// Checks whether `shortcut` conflicts with an active OS system shortcut without registering it.
    fn check_conflict(&self, shortcut: &Shortcut) -> Option<ShortcutConflict>;

    /// Registers `shortcut` to invoke `on_press` whenever the user presses it system-wide.
    /// Must be called on the main thread.
    fn register(
        &self,
        purpose: Purpose,
        shortcut: &Shortcut,
        on_press: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Box<dyn ShortcutRegistration>, Code>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortcuts_of_the_launcher_are_different_and_valid() {
        let shortcuts = launcher_shortcuts();
        for (index, shortcut) in shortcuts.iter().enumerate() {
            assert_eq!(shortcut.normalized().as_ref(), Ok(shortcut));
            assert!(!shortcuts[..index].contains(shortcut));
        }
        assert_eq!(Shortcut::default(), shortcuts[0]);
    }

    #[test]
    fn enabled_shortcut_requires_a_command_option_or_control_modifier() {
        let plain = Shortcut {
            enabled: true,
            alt: false,
            cmd: false,
            ctrl: false,
            shift: true,
            key: "space".into(),
        };
        assert_eq!(plain.normalized(), Err(SHORTCUT_INVALID));
    }

    #[test]
    fn disabled_shortcut_keeps_its_key_without_requiring_modifiers() {
        let disabled = Shortcut {
            enabled: false,
            alt: false,
            cmd: false,
            ctrl: false,
            shift: false,
            key: "K".into(),
        };
        assert_eq!(disabled.normalized().unwrap().key, "k");
    }

    #[test]
    fn empty_key_is_valid_as_unassigned_shortcut() {
        let cleared = Shortcut {
            enabled: true,
            alt: true,
            cmd: true,
            ctrl: false,
            shift: false,
            key: "  ".into(),
        };
        assert_eq!(
            cleared.normalized(),
            Ok(Shortcut {
                enabled: true,
                alt: false,
                cmd: false,
                ctrl: false,
                shift: false,
                key: String::new(),
            })
        );
    }

    #[test]
    fn unknown_key_is_rejected() {
        let bad = Shortcut {
            key: "capslock".into(),
            ..Shortcut::default()
        };
        assert_eq!(bad.normalized(), Err(SHORTCUT_INVALID));
    }
}
