//! The local channel facts that every Unix system answers the same way.

use crate::platform::{local::CHANNEL_PATH_TOO_LONG, Code, UserId};
use std::path::{Path, PathBuf};

pub use super::stream::{end_tcp, into_async, wait_readable, AsyncLocalStream, LocalListener, LocalStream};

/// The longest path of a Unix socket. `sun_path` holds 104 bytes with its end mark on macOS and
/// the BSDs, and 108 on Linux, so the smaller one holds everywhere.
pub const CHANNEL_PATH_MAX: usize = 103;

/// The user of a uid.
pub fn user(uid: u32) -> UserId {
    UserId::new(uid.to_string())
}

/// The user this process runs as.
pub fn this_user() -> UserId {
    // SAFETY: `geteuid` takes no arguments, cannot fail, and touches no memory.
    user(unsafe { libc::geteuid() })
}

/// The user the services of the system run as, such as its sshd.
pub fn system_user() -> UserId {
    user(0)
}

/// The path of the channel `name` in `dir`, when a socket can be bound there.
pub fn channel_path(dir: &Path, name: &str) -> Result<PathBuf, Code> {
    let path = dir.join(name);
    if path.as_os_str().len() <= CHANNEL_PATH_MAX {
        Ok(path)
    } else {
        Err(CHANNEL_PATH_TOO_LONG)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_path_binds_up_to_the_longest_socket_path() {
        let name = "app.sock";
        let edge = format!("/{}", "a".repeat(CHANNEL_PATH_MAX - name.len() - 2));
        let path = channel_path(Path::new(&edge), name).unwrap();
        assert_eq!(path.as_os_str().len(), CHANNEL_PATH_MAX);
        let over = format!("{edge}a");
        assert_eq!(channel_path(Path::new(&over), name), Err(CHANNEL_PATH_TOO_LONG));
    }

    #[test]
    fn this_user_is_not_the_system_user_in_a_test() {
        // A test never runs as root here. If it did, the askpass checks would take it for sshd.
        assert_ne!(this_user(), system_user());
    }

    #[test]
    fn the_kernel_names_this_process_at_the_other_end_of_a_pair() {
        let (one, _other) = LocalStream::pair().unwrap();
        let found = crate::platform::peer(&one).unwrap();
        assert_eq!(found.user, this_user());
        assert_eq!(found.process, Some(crate::platform::ProcessId(std::process::id())));
    }
}
