//! Whether this device can follow meetings.
//!
//! Meetings needs audio from another program (a Core Audio process tap on macOS) and the models that run on
//! the Apple silicon GPU, so only some devices support it. The section shows why when this device does not.

use serde::Serialize;

/// Why a device cannot follow meetings. The webview shows the word of each (`meetingsReason*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    /// The processor is not one the models run on.
    Processor,
    /// The system is older than the one that can give another program's audio.
    SystemVersion,
    /// No adapter exists for this system yet.
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Supported,
    Unsupported(Reason),
}

impl Support {
    pub fn is_supported(self) -> bool {
        self == Self::Supported
    }

    pub fn reason(self) -> Option<Reason> {
        match self {
            Self::Supported => None,
            Self::Unsupported(reason) => Some(reason),
        }
    }
}

pub trait MeetingSupport: Send + Sync {
    /// Whether this device can follow meetings now.
    fn support(&self) -> Support;
    /// The memory of this device in bytes, which decides the size of the local model. `None` when it cannot be read.
    fn memory(&self) -> Option<u64>;
}
