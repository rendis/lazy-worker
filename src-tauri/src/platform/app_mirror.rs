//! Using one application of a device in a window of another: the device that has the application shares it as a
//! stream of frames, and the device that uses it shows them and sends the pointer and the keys back.
//!
//! Both ends are a program of the platform that talks over its standard input and output in bounded frames. The
//! core only carries those bytes between the two devices; it never reads a picture or a key.

use super::Code;
use std::io::{Read, Write};

/// The device cannot share an application: its system is too old or lacks what the capture needs.
pub const MIRROR_UNSUPPORTED: Code = "appMirrorUnsupported";
/// The person at the device has not allowed what sharing needs (`MirrorStatus` says which).
pub const MIRROR_NOT_ALLOWED: Code = "appMirrorNotAllowed";
/// The program of the platform did not start or ended with an error.
pub const MIRROR_FAILED: Code = "appMirrorFailed";
/// The person at the device uses the application now, so a window that opens by itself leaves it to them.
pub const MIRROR_IN_USE: Code = "appMirrorInUse";
/// The screen of the device is locked, so nothing there can be shown until the person unlocks it.
pub const MIRROR_LOCKED: Code = "screenLocked";

/// The application runs commands as the person there (a terminal), which the device allows only with its shell grant.
pub const MIRROR_NEEDS_SHELL: Code = "appMirrorNeedsShell";

/// The words and viewer options of the window that shows an application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MirrorWords {
    /// What the window says until its first picture.
    pub waiting: &'static str,
    /// The language of its menu: `en` or `es`.
    pub language: &'static str,
    /// Minutes of idleness before the mirror closes itself, or `0` to stay open until closed.
    pub close_after_minutes: u32,
    /// The window opens by itself, and nobody asked for it now: it opens behind what the person here uses, and the
    /// other device refuses while the person there uses the application (`MIRROR_IN_USE`).
    pub quiet: bool,
}

impl MirrorWords {
    pub const ENGLISH: Self = Self { waiting: "Opening…", language: "en", close_after_minutes: 0, quiet: false };
    pub const SPANISH: Self = Self { waiting: "Abriendo…", language: "es", close_after_minutes: 0, quiet: false };

    pub const fn with_close_after(mut self, minutes: u32) -> Self {
        self.close_after_minutes = minutes;
        self
    }
}

/// What this device needs before it can share an application. Reading it never asks the person for anything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorStatus {
    /// The system can capture one application and give it a display of its own.
    pub supported: bool,
    /// The person allowed this program to record the screen.
    pub screen_recording: bool,
    /// The person allowed this program to move the pointer and press keys.
    pub accessibility: bool,
    /// What the person allowed starts with their next session: they sign out and in once.
    #[serde(default)]
    pub sign_out: bool,
}

impl MirrorStatus {
    pub fn ready(&self) -> bool {
        self.supported && self.screen_recording && self.accessibility
    }
}

/// A permission that sharing an application needs. A request names one of the two, never a system address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MirrorPermission {
    ScreenRecording,
    Accessibility,
}

impl MirrorPermission {
    /// Whether `status` says the person allowed it.
    pub fn allowed(self, status: &MirrorStatus) -> bool {
        match self {
            Self::ScreenRecording => status.screen_recording,
            Self::Accessibility => status.accessibility,
        }
    }

    /// The word the adapter's program takes for it.
    pub fn word(self) -> &'static str {
        match self {
            Self::ScreenRecording => "screenRecording",
            Self::Accessibility => "accessibility",
        }
    }
}

/// The size of the display that the shared application gets, in points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MirrorSize {
    pub width: u32,
    pub height: u32,
}

impl MirrorSize {
    pub const DEFAULT: Self = Self { width: 1440, height: 900 };

    /// A size that a display can have. A request from another device names one, so it is checked here.
    pub fn valid(self) -> bool {
        (320..=8192).contains(&self.width) && (320..=8192).contains(&self.height)
    }
}

/// Whether `id` is shaped like an application identifier: letters, digits, dots, hyphens and underscores, at
/// most 255 bytes.
/// The caller still takes the application only from the scanned list of the device.
pub fn valid_bundle_id(id: &str) -> bool {
    // It starts with a letter or a digit, so it can never read as an option of the program that takes it.
    id.len() <= 255
        && id.bytes().next().is_some_and(|first| first.is_ascii_alphanumeric())
        && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

/// How the window of a mirror ended, which says whether it opens again by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MirrorEnd {
    /// A person ended it: the one here closed it, the one there stopped the capture, or nobody used it for the time that
    /// was chosen.
    Closed,
    /// The connection with the other device ended or the window failed, and nobody closed anything.
    Lost,
    /// The application there is over. It also ends first when its device shuts down.
    Gone,
    /// The system here closes every application: it shuts down, restarts, or the person logs out.
    System,
}

/// A running end of a mirror.
pub trait MirrorProcess: Send {
    /// Ends it now. Ending twice does nothing.
    fn end(&mut self);
    /// Waits until it ends by itself and says why: `Ok` when the other end closed.
    fn wait(&mut self) -> Result<(), Code>;
    /// How it ended (`code 1`, `signal 9`), once it has: for the log, so a close always has a reason.
    fn exit(&self) -> Option<String> {
        None
    }
    /// How a viewer ended, once it has.
    fn end_kind(&self) -> MirrorEnd {
        MirrorEnd::Lost
    }
}

/// One end of a mirror: the bytes it takes, the bytes it gives, and the program behind them.
pub struct MirrorSession {
    pub input: Box<dyn Write + Send>,
    pub output: Box<dyn Read + Send>,
    pub process: Box<dyn MirrorProcess>,
}

pub trait AppMirror: Send + Sync {
    /// What sharing an application still needs on this device.
    fn status(&self) -> MirrorStatus;
    /// Asks the system for one permission, which shows its own prompt the first time, and answers the status after.
    fn request(&self, permission: MirrorPermission) -> MirrorStatus;
    /// Shares the application `bundle_id` of this device, opening it when it is closed. With `automatic` nobody asked for
    /// it now, so it is not taken from the person here while they use it.
    fn share(&self, bundle_id: &str, path: &std::path::Path, size: MirrorSize, automatic: bool) -> Result<MirrorSession, Code>;
    /// Shows an application that another device shares, in a window with `title`.
    fn show(&self, title: &str, words: MirrorWords) -> Result<MirrorSession, Code>;
    /// Whether the application is a terminal: using it is running commands as the person there, which is the shell.
    fn runs_commands(&self, bundle_id: &str) -> bool;
    /// Where the programs behind mirrors keep their diagnostic lines (a file in the private folder of the app).
    fn keep_log(&self, _path: std::path::PathBuf) {}
    /// How many displays of earlier versions the system still keeps. Reading it never asks the person for anything.
    fn old_displays(&self) -> Result<usize, Code> {
        Ok(0)
    }
    /// Takes those out with one administrator prompt, and is `Ok` only when the system keeps none.
    fn forget_old_displays(&self) -> Result<(), Code> {
        Ok(())
    }
    /// What the system shows on the icon of each open application (the count of what waits there), by bundle id.
    /// It never asks for a permission: without one there is none.
    fn badges(&self) -> std::collections::HashMap<String, String>;
}

/// The most characters of a badge that are kept.
pub const MAX_BADGE: usize = 8;

/// A badge as it is shown: at most `MAX_BADGE` characters, none of them a control character.
pub fn clean_badge(text: &str) -> Option<String> {
    let kept: String = text.chars().filter(|character| !character.is_control()).take(MAX_BADGE).collect();
    let kept = kept.trim();
    (!kept.is_empty()).then(|| kept.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_badge_is_short_text_without_control_characters() {
        assert_eq!(clean_badge("3").as_deref(), Some("3"));
        assert_eq!(clean_badge(" 12\n").as_deref(), Some("12"));
        assert_eq!(clean_badge("1234567890").as_deref(), Some("12345678"));
        assert_eq!(clean_badge("\u{7}\n"), None);
    }

    #[test]
    fn a_bundle_id_is_one_plain_word() {
        assert!(valid_bundle_id("com.microsoft.teams2") && valid_bundle_id("a-b.C9") && valid_bundle_id("firefox_firefox"));
        for bad in ["", "com.a b", "../x", "com.a/b", "-x", "--bundle", ".hidden", "a\n", "é.app", "a;ls", "$(id)", "a\0b", "com.apple.Safari "] {
            assert!(!valid_bundle_id(bad), "{bad}");
        }
        assert!(!valid_bundle_id(&"a".repeat(256)));
    }

    #[test]
    fn a_size_stays_within_what_a_display_can_be() {
        assert!(MirrorSize::DEFAULT.valid());
        assert!(!MirrorSize { width: 100, height: 900 }.valid() && !MirrorSize { width: 1440, height: 9000 }.valid());
    }

    #[test]
    fn ready_needs_all_three() {
        assert!(MirrorStatus { supported: true, screen_recording: true, accessibility: true, ..MirrorStatus::default() }.ready());
        assert!(!MirrorStatus { supported: true, screen_recording: true, accessibility: false, ..MirrorStatus::default() }.ready());
        assert!(!MirrorStatus::default().ready());
    }
}
