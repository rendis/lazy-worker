//! Where the socket of the running app is, and how a program of ours outside the app reaches it: the helper that sshd
//! starts, the askpass of an `ssh`, and the shell of a terminal.

use super::peer_is_this_user;
use crate::platform::{self, LocalStream};
use std::{fs, path::{Path, PathBuf}};

/// The bundle identifier in `tauri.conf.json`. A test keeps them equal.
pub const IDENTIFIER: &str = "com.rendis.lazyworker";

/// Where the app socket is, given the folder of the settings of every app. The app config directory is its usual
/// place there. See `super::socket_path`.
pub fn socket_path(root: &Path) -> PathBuf {
    super::socket_path(&root.join(identifier()).join("remote"))
}

/// The app socket of this user.
pub fn own_socket() -> Option<PathBuf> {
    platform::config_root().map(|root| socket_path(&root))
}

/// The identifier of the copy this program is of, so a build with its own identifier (a test build beside the installed
/// app) finds its own app socket. Anything that is not one of our identifiers falls back to `IDENTIFIER`.
pub fn identifier() -> String {
    platform::installed_identifier().filter(|identifier| is_ours(identifier)).unwrap_or_else(|| IDENTIFIER.to_owned())
}

/// Our identifier, or ours with one lowercase suffix such as `.dev`. Nothing else can name a folder.
fn is_ours(identifier: &str) -> bool {
    identifier == IDENTIFIER
        || identifier.strip_prefix(IDENTIFIER).and_then(|rest| rest.strip_prefix('.')).is_some_and(|suffix| {
            !suffix.is_empty() && suffix.len() <= 16 && suffix.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// Checks that the socket is ours before anything is sent to it: its directory is private and
/// ours, and the socket itself is ours and not a link.
fn check_socket(socket: &Path) -> Result<(), &'static str> {
    let missing = |error: std::io::Error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "appNotRunning"
        } else {
            "remoteUnavailable"
        }
    };
    let directory = socket.parent().ok_or("remoteUnavailable")?;
    let meta = fs::symlink_metadata(directory).map_err(missing)?;
    if !meta.is_dir() || platform::check_private(directory).is_err() {
        return Err("remoteUnavailable");
    }
    if !platform::is_our_channel(socket).map_err(missing)? {
        return Err("remoteUnavailable");
    }
    Ok(())
}

/// Opens the app socket after the checks that it is ours. The code on failure.
pub fn connect(socket: &Path) -> Result<LocalStream, &'static str> {
    check_socket(socket)?;
    let stream = match LocalStream::connect(socket) {
        Ok(stream) => stream,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Err("appNotRunning")
        }
        Err(_) => return Err("remoteUnavailable"),
    };
    if !peer_is_this_user(&stream) {
        return Err("remoteUnavailable");
    }
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_identifiers_name_the_app_folder() {
        assert!(is_ours("com.rendis.lazyworker"));
        assert!(is_ours("com.rendis.lazyworker.dev"));
        for bad in ["com.rendis.lazyworker.", "com.rendis.lazyworker.Dev", "com.rendis.lazyworker.dev/..", "com.other.app",
            "com.rendis.lazyworkerx", "com.rendis.lazyworker.a.b"] {
            assert!(!is_ours(bad), "{bad}");
        }
        // A test binary has no bundle, so it uses the configured identifier.
        assert_eq!(identifier(), IDENTIFIER);
    }

    #[test]
    fn the_identifier_matches_the_bundle_configuration() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], IDENTIFIER);
    }

    #[test]
    fn the_socket_lives_in_the_app_config_directory() {
        assert_eq!(
            socket_path(Path::new("/Users/me/Library/Application Support")),
            Path::new(
                "/Users/me/Library/Application Support/com.rendis.lazyworker/remote/app.sock"
            )
        );
    }
}
