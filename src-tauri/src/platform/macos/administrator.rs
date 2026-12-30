//! Changes that need an administrator: one prompt of macOS for a fixed script.

use crate::platform::Code;
use std::process::Stdio;

/// Starts and stops the services of the system.
pub const LAUNCHCTL: &str = "/bin/launchctl";

/// Whether the system lets `user` use a service that has this access group. Without the group, it lets everyone.
pub fn group_allows(user: &str, group: &str) -> Option<bool> {
    let output = crate::spawn::command("/usr/sbin/dseditgroup")
        .args(["-o", "checkmember", "-m", user, group])
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .ok()?;
    parse_membership(
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
    )
}

/// `yes <user> is a member of ...` or `no <user> is NOT a member of ...`. Without the group,
/// the system lets every user in.
fn parse_membership(stdout: &str, stderr: &str) -> Option<bool> {
    match stdout.split_whitespace().next() {
        Some("yes") => Some(true),
        Some("no") => Some(false),
        _ if stdout.contains("Group not found") || stderr.contains("Group not found") => Some(true),
        _ => None,
    }
}

/// Adds `user` to the access group when the group exists and the user is not in it. It changes no other user.
/// The caller has checked the user name with `safe_user`.
pub fn group_step(user: &str, group: &str) -> String {
    format!(
        "if /usr/sbin/dseditgroup -o read {group} > /dev/null 2>&1; then \
         /usr/sbin/dseditgroup -o checkmember -m {user} {group} > /dev/null 2>&1 \
         || /usr/sbin/dseditgroup -o edit -a {user} -t user {group} || exit 4; fi"
    )
}

/// Runs a script through the administrator prompt. The script holds no double quote and no backslash, so it needs no
/// AppleScript escaping.
/// `failed` is the error for any failure that is not a cancelled prompt.
pub fn run(script: &str, prompt: &str, failed: Code) -> Result<(), Code> {
    let result = crate::spawn::command("/usr/bin/osascript")
        .args([
            "-e",
            &format!("do shell script \"{script}\" with prompt \"{prompt}\" with administrator privileges"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .map_err(crate::journal::because_io(failed))?;
    if result.status.success() {
        Ok(())
    } else if String::from_utf8_lossy(&result.stderr).contains("-128") {
        Err("adminCanceled")
    } else {
        Err(crate::journal::missing(failed)())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_group_answer() {
        assert_eq!(parse_membership("yes alex is a member of com.apple.access_ssh\n", ""), Some(true));
        assert_eq!(parse_membership("no alex is NOT a member of com.apple.access_ssh\n", ""), Some(false));
        assert_eq!(parse_membership("Group not found.\n", ""), Some(true));
        assert_eq!(parse_membership("", "Group not found.\n"), Some(true));
        assert_eq!(parse_membership("Unable to find the user record\n", ""), None);
        assert_eq!(parse_membership("", ""), None);
    }
}
