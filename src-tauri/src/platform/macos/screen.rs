//! The macOS adapter of `ScreenSharing`: the Screen Sharing service of the system, and its app as the viewer.

use super::administrator::{self, group_allows, group_step, LAUNCHCTL};
use crate::platform::{safe_current_user, safe_user, screen::SCREEN_PORT, Code, ScreenSharing, ScreenState};
use std::{
    net::{Ipv4Addr, SocketAddr, TcpStream},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

const GROUP: &str = "com.apple.access_screensharing";
const SERVICE: &str = "system/com.apple.screensharing";
const SERVICE_PLIST: &str = "/System/Library/LaunchDaemons/com.apple.screensharing.plist";
const FAILED: Code = "screenChangeFailed";

pub fn adapter() -> Arc<dyn ScreenSharing> {
    Arc::new(Service)
}

struct Service;

/// Turns the service on, then lets this user in when the system keeps an access list.
/// The text holds no double quote and no backslash, so it needs no AppleScript escaping. The user
/// name is the one value that comes from outside, and `safe_user` has checked it. Every step can
/// run again, and a service that is already started is no error.
fn enable_script(user: &str) -> Option<String> {
    if !safe_user(user) {
        return None;
    }
    Some(format!(
        "{LAUNCHCTL} enable {SERVICE}; \
         {LAUNCHCTL} bootstrap system {SERVICE_PLIST} > /dev/null 2>&1; \
         {}; exit 0",
        group_step(user, GROUP)
    ))
}

/// The address that opens a listener of this Mac: the user of the device, and the loopback with its port, nothing else.
fn vnc_url(user: &str, port: u16) -> Option<String> {
    safe_user(user).then(|| format!("vnc://{user}@127.0.0.1:{port}"))
}

impl ScreenSharing for Service {
    /// The service listens only while it is on, and the system starts it on the first connection.
    fn status(&self) -> ScreenState {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, SCREEN_PORT));
        ScreenState {
            on: TcpStream::connect_timeout(&address, Duration::from_millis(500)).is_ok(),
            user_allowed: safe_current_user().and_then(|user| group_allows(&user, GROUP)),
        }
    }

    fn enable(&self) -> Result<(), Code> {
        let script = safe_current_user().and_then(|user| enable_script(&user)).ok_or(FAILED)?;
        administrator::run(&script, "Lazy Worker needs your permission to turn on screen sharing on this device.", FAILED)
    }

    fn open_viewer(&self, user: &str, port: u16) -> Result<(), Code> {
        const NOT_OPEN: Code = "screenOpenFailed";
        let opened = crate::spawn::command("/usr/bin/open").arg(vnc_url(user, port).ok_or(NOT_OPEN)?).stdin(Stdio::null()).status();
        opened.is_ok_and(|status| status.success()).then_some(()).ok_or(NOT_OPEN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_enable_script_is_fixed_and_safe_for_applescript() {
        let script = enable_script("first.last-2").unwrap();
        assert!(!script.contains('"') && !script.contains('\\'));
        let order = [
            "/bin/launchctl enable system/com.apple.screensharing",
            "/bin/launchctl bootstrap system /System/Library/LaunchDaemons/com.apple.screensharing.plist",
            "dseditgroup -o read com.apple.access_screensharing",
            "dseditgroup -o edit -a first.last-2 -t user com.apple.access_screensharing",
        ];
        let at: Vec<usize> = order.iter().map(|part| script.find(part).unwrap()).collect();
        assert!(at.windows(2).all(|pair| pair[0] < pair[1]));
        // Nothing else: no ARD agent, no other group, no settings tool.
        for banned in ["kickstart", "systemsetup", "sudo", "access_ssh"] {
            assert!(!script.contains(banned), "{banned}");
        }
        assert_eq!(script.matches("-a ").count(), 1);
        // Without the user name the script is the same for any user.
        assert_eq!(script.replace("first.last-2", "x"), enable_script("x").unwrap());
        assert!(enable_script("a; reboot").is_none());
        assert!(enable_script("a\"b").is_none());
        assert!(enable_script("").is_none());
        let check = crate::spawn::command("/bin/sh").args(["-n", "-c", &script]).status().unwrap();
        assert!(check.success());
    }

    #[test]
    fn the_address_is_the_loopback_listener_with_the_user_only() {
        assert_eq!(vnc_url("first.last-2", 50123).as_deref(), Some("vnc://first.last-2@127.0.0.1:50123"));
        assert_eq!(vnc_url("a@evil.example/", 50123), None);
    }
}
