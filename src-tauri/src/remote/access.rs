//! The state of the system SSH server on this device, and the one change we make to it.
//!
//! Other devices reach this one over the SSH server of the system. `platform::SshServer` turns it on with our settings,
//! after one administrator prompt; this module says when that protection holds and what is still wrong.

use crate::{
    devices::{PasswordLogin, RemoteAccess, RemoteLogin},
    platform::{self, Code, Pane, RemoteLoginFacts},
};
use std::time::Duration;

/// Reads the state. It starts processes, so call it off the main thread.
pub fn status() -> RemoteAccess {
    access(&platform::ssh_server().status(), super::ssh::pins().is_ok(), platform::device().system_major())
}

/// "SSH protected" holds only when every check passed: the server answers, it refuses passwords, our settings are there
/// with the current text, the server accepts that text, and the local ssh can build all the pinned lists (`pinned`).
fn access(facts: &RemoteLoginFacts, pinned: bool, macos_major: Option<u32>) -> RemoteAccess {
    RemoteAccess {
        remote_login: if facts.on { RemoteLogin::On } else { RemoteLogin::Off },
        password_login: match facts.password_login {
            Some(true) => PasswordLogin::Allowed,
            Some(false) => PasswordLogin::Blocked,
            None => PasswordLogin::Unknown,
        },
        user_allowed: facts.user_allowed,
        managed_file: facts.managed,
        managed_current: facts.managed_current,
        ssh_protected: facts.on && facts.password_login == Some(false) && facts.managed_current && facts.settings_accepted && pinned,
        macos_major,
    }
}

/// The user of this process, or nothing when the name is not one that is safe to pass on.
pub(crate) fn current_user() -> Option<String> {
    platform::safe_current_user()
}

/// Checks that the device ended up as `enable_remote_access` meant.
fn verdict(status: &RemoteAccess) -> Result<(), &'static str> {
    if status.remote_login != RemoteLogin::On {
        Err("remoteLoginStillOff")
    } else if status.user_allowed == Some(false) {
        Err("userStillNotAllowed")
    } else if status.password_login != PasswordLogin::Blocked {
        Err("passwordLoginStillAllowed")
    } else if !status.managed_current {
        Err("sshProtectionStillOutdated")
    } else {
        Ok(())
    }
}

/// Reads the state until the server is as `wanted`: it needs a moment to listen after it starts, and to stop after it ends.
fn settled(wanted: RemoteLogin) -> RemoteAccess {
    let mut found = status();
    for _ in 0..6 {
        if found.remote_login == wanted {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        found = status();
    }
    found
}

/// Turns on remote access with one administrator prompt: keys only, this user allowed, and the server on. The same prompt
/// brings outdated settings up to date. Returns the new state, or the first thing that is still wrong.
pub fn enable_remote_access() -> Result<RemoteAccess, Code> {
    platform::ssh_server().enable()?;
    let status = settled(RemoteLogin::On);
    verdict(&status).map(|()| status)
}

/// Turns remote access off: no device can log in to this one until it is turned on again.
pub fn disable_remote_access() -> Result<RemoteAccess, Code> {
    platform::ssh_server().disable()?;
    Ok(settled(RemoteLogin::Off))
}

/// Opens the settings of the system where the person turns the server on and off.
pub fn open_sharing_settings() -> Result<(), Code> {
    platform::settings().open(Pane::RemoteLogin).map_err(|_| "sharingSettingsFailed")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verdict_names_the_first_thing_still_wrong() {
        let good = RemoteAccess {
            remote_login: RemoteLogin::On,
            password_login: PasswordLogin::Blocked,
            user_allowed: Some(true),
            managed_file: true,
            managed_current: true,
            ssh_protected: true,
            macos_major: Some(26),
        };
        let outdated = RemoteAccess { managed_current: false, ssh_protected: false, ..good };
        assert_eq!(verdict(&outdated), Err("sshProtectionStillOutdated"));
        assert_eq!(verdict(&good), Ok(()));
        let off = RemoteAccess { remote_login: RemoteLogin::Off, password_login: PasswordLogin::Unknown, ..good };
        assert_eq!(verdict(&off), Err("remoteLoginStillOff"));
        let user = RemoteAccess { user_allowed: Some(false), password_login: PasswordLogin::Allowed, ..good };
        assert_eq!(verdict(&user), Err("userStillNotAllowed"));
        let open = RemoteAccess { password_login: PasswordLogin::Allowed, ..good };
        assert_eq!(verdict(&open), Err("passwordLoginStillAllowed"));
        assert_eq!(verdict(&RemoteAccess { user_allowed: None, ..good }), Ok(()));
    }

    #[test]
    fn protected_needs_every_check() {
        let good = RemoteLoginFacts { on: true, password_login: Some(false), user_allowed: Some(true), managed: true, managed_current: true, settings_accepted: true };
        assert!(access(&good, true, None).ssh_protected);
        for (facts, pinned) in [
            (RemoteLoginFacts { on: false, ..good }, true),
            (RemoteLoginFacts { password_login: Some(true), ..good }, true),
            (RemoteLoginFacts { password_login: None, ..good }, true),
            (RemoteLoginFacts { managed_current: false, ..good }, true),
            (RemoteLoginFacts { settings_accepted: false, ..good }, true),
            (good, false),
        ] {
            assert!(!access(&facts, pinned, None).ssh_protected, "{facts:?}");
        }
    }
}
