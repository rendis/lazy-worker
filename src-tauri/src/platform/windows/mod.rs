//! The Windows adapters, one file per intent. An intent that Windows has no adapter for answers `unsupported`, and its
//! flag in `capabilities` stays off, so the webview says so instead of offering it.

pub mod files;
pub mod identity;
pub mod secure;
pub mod ssh_tools;
pub mod stream;

pub use super::unsupported::{installed_identifier, jobs, user_session, meeting_window, released, secrets, settings};

use super::{unsupported, System};

pub fn system() -> System {
    unsupported::system()
}

/// The local channel facts of Windows.
pub mod local {
    pub use super::stream::peer;
}

/// The channel paths and users of Windows.
pub mod channel {
    pub use super::stream::{into_async, wait_readable, AsyncLocalStream, LocalListener, LocalStream};
    use super::identity::{this_user_sid, SYSTEM_SID};
    use crate::platform::{local::CHANNEL_PATH_TOO_LONG, Code, UserId};
    use std::path::{Path, PathBuf};

    /// The longest path of a Unix socket: `sockaddr_un` holds 108 bytes with its end mark.
    pub const CHANNEL_PATH_MAX: usize = 107;

    /// The user this process runs as.
    pub fn this_user() -> UserId {
        UserId::new(this_user_sid())
    }

    /// The user the services of the system run as.
    pub fn system_user() -> UserId {
        UserId::new(SYSTEM_SID)
    }

    pub fn channel_path(dir: &Path, name: &str) -> Result<PathBuf, Code> {
        let path = dir.join(name);
        // The socket takes the path in UTF-8.
        match path.to_str() {
            Some(text) if text.len() <= CHANNEL_PATH_MAX => Ok(path),
            _ => Err(CHANNEL_PATH_TOO_LONG),
        }
    }
}
