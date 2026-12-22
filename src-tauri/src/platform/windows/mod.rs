//! The Windows adapters, one file per intent. An intent that Windows has no adapter for answers `unsupported`, and its
//! flag in `capabilities` stays off, so the webview says so instead of offering it.

pub mod identity;
pub mod secure;

pub use super::unsupported::{local, meeting_window, released, secrets, settings};

use super::{unsupported, System};

pub fn system() -> System {
    unsupported::system()
}

/// The channel paths and users of Windows.
pub mod channel {
    use super::identity::{this_user_sid, SYSTEM_SID};
    use crate::platform::{Code, UserId};
    use std::path::{Path, PathBuf};

    pub use super::super::unsupported::channel::CHANNEL_PATH_MAX;

    /// The user this process runs as.
    pub fn this_user() -> UserId {
        UserId::new(this_user_sid())
    }

    /// The user the services of the system run as.
    pub fn system_user() -> UserId {
        UserId::new(SYSTEM_SID)
    }

    pub fn channel_path(dir: &Path, name: &str) -> Result<PathBuf, Code> {
        super::super::unsupported::channel::channel_path(dir, name)
    }
}
