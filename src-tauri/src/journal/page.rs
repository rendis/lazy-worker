//! The errors of the pages. A page says the type of the error and its place in our own scripts, never its text.

use super::{event_paced, Detail};
use serde::Deserialize;
use std::sync::OnceLock;
use tauri::AppHandle;

/// The type of an error of JavaScript.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fault {
    Type,
    Reference,
    Range,
    Syntax,
    Other,
}

impl Fault {
    fn word(self) -> &'static str {
        match self {
            Self::Type => "type",
            Self::Reference => "reference",
            Self::Range => "range",
            Self::Syntax => "syntax",
            Self::Other => "other",
        }
    }
}

/// The name of a script inside the app. The list of them is made as the app runs, so it is not a word of the program; nobody
/// else can make one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Script(&'static str);

impl Script {
    pub(super) fn name(self) -> &'static str {
        self.0
    }
}

/// The script of that name. A page that says one that is not inside the app gets `unknown`.
fn script(app: &AppHandle, name: &str) -> Script {
    static SCRIPTS: OnceLock<Vec<String>> = OnceLock::new();
    let scripts = SCRIPTS.get_or_init(|| app.asset_resolver().iter().map(|(name, _)| name.into_owned()).filter(|name| name.ends_with(".js")).collect());
    scripts.iter().find(|own| own.trim_start_matches('/') == name.trim_start_matches('/')).map_or(Script("unknown"), |own| Script(own.trim_start_matches('/')))
}

/// The kind of a window, without the device or the screen that its label names.
pub fn window(label: &str) -> &'static str {
    const KINDS: [(&str, &str); 6] = [
        ("main", "panel"),
        (crate::launcher::LABEL, "launcher"),
        ("remote-", "device"),
        (crate::whiteboard::host::LABEL_BOARD, "board"),
        ("whiteboard", "screen"),
        (crate::meetings::floating::LABEL, "meeting"),
    ];
    KINDS.iter().find(|(start, _)| label.starts_with(start)).map_or("other", |(_, kind)| kind)
}

pub fn note(app: &AppHandle, label: &str, fault: Fault, name: &str, line: u32, column: u32) {
    let same: [(&'static str, Detail); 5] = [
        ("window", window(label).into()),
        ("error", fault.word().into()),
        ("at", Detail::Script(script(app, name))),
        ("line", line.into()),
        ("column", column.into()),
    ];
    event_paced("page", &same, &[]);
}
