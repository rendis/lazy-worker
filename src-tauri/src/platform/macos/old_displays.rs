//! The displays that earlier versions made for shared applications and that macOS still keeps. Each mirror had an
//! identity of its own, so each one left a registered display in ColorSync and a profile on disk, for every user. The
//! mirror helper lists them. Taking them out needs an administrator: ColorSync answers that it did it to anyone else
//! too, and keeps them, so the only proof is to list them again.

use super::administrator;
use crate::{journal, platform::Code};
use std::{path::Path, process::Stdio, time::Duration};

/// They could not be read, or macOS still keeps one after the person let the app take them out.
const OLD_DISPLAYS_FAILED: Code = "oldDisplaysFailed";

/// ColorSync writes its list a moment after it answers.
const CHECKS: u32 = 10;
const BETWEEN_CHECKS: Duration = Duration::from_millis(300);

/// The UUIDs of those displays, none of them connected now.
pub fn list(helper: &Path) -> Result<Vec<String>, Code> {
    let output = crate::spawn::command(helper)
        .arg("displays")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(journal::because_io(OLD_DISPLAYS_FAILED))?;
    if !output.status.success() {
        return Err(journal::missing(OLD_DISPLAYS_FAILED)());
    }
    let ids: Vec<String> = serde_json::from_slice(&output.stdout).map_err(journal::because(OLD_DISPLAYS_FAILED))?;
    if ids.iter().all(|id| is_uuid(id)) { Ok(ids) } else { Err(journal::missing(OLD_DISPLAYS_FAILED)()) }
}

pub fn forget(helper: &Path) -> Result<(), Code> {
    let ids = list(helper)?;
    if ids.is_empty() {
        return Ok(());
    }
    administrator::run(&script(&ids), "Lazy Worker needs your permission to remove the displays it no longer uses from macOS.", OLD_DISPLAYS_FAILED)?;
    for _ in 0..CHECKS {
        if list(helper)?.is_empty() {
            return Ok(());
        }
        std::thread::sleep(BETWEEN_CHECKS);
    }
    Err(journal::missing(OLD_DISPLAYS_FAILED)())
}

/// `8-4-4-4-12` uppercase hexadecimal digits, so an id is one plain word for the shell and for the script.
fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => matches!(byte, b'0'..=b'9' | b'A'..=b'F'),
        })
}

/// What runs as root: programs of the system only, never one of the app, which the person's own programs could change.
/// `osascript` calls the public function of ColorSync that takes a display out. The profile of each one stays on disk
/// after that, so it goes too. No double quote and no backslash, as `administrator::run` needs.
fn script(ids: &[String]) -> String {
    let profiles: Vec<String> = ids.iter().map(|id| format!("/Library/ColorSync/Profiles/Displays/*-{id}.icc")).collect();
    format!(
        "/usr/bin/osascript -l JavaScript -e 'ObjC.import(`ColorSync`); \
         ObjC.bindFunction(`CFUUIDCreateFromString`, [`id`, [`void *`, `id`]]); \
         ObjC.bindFunction(`ColorSyncUnregisterDevice`, [`bool`, [`id`, `id`]]); \
         `{}`.split(` `).forEach(id => $.ColorSyncUnregisterDevice($(`mntr`), $.CFUUIDCreateFromString(null, $(id))))' > /dev/null; \
         /bin/rm -f {}",
        ids.join(" "),
        profiles.join(" ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "81851D2A-02B9-4B94-9025-A2E8C3F017C0";

    #[test]
    fn only_a_uuid_reaches_the_script() {
        assert!(is_uuid(ID));
        for bad in ["", "81851D2A", "81851d2a-02b9-4b94-9025-a2e8c3f017c0", "81851D2A-02B9-4B94-9025-A2E8C3F017C*", "81851D2A 02B9-4B94-9025-A2E8C3F017C0", "`id`-----------------------------+++", "/../../../../../../../../../../etc/x"] {
            assert!(!is_uuid(bad), "{bad}");
        }
    }

    #[test]
    fn the_script_needs_no_escaping_and_names_each_display_twice() {
        let other = "07550080-DC16-46F2-9716-ED5746B72997";
        let script = script(&[ID.to_owned(), other.to_owned()]);
        assert!(!script.contains(['"', '\\']));
        assert_eq!(script.matches('\'').count(), 2);
        assert!([ID, other].iter().all(|id| script.matches(id).count() == 2));
        assert!(script.ends_with(&format!("/bin/rm -f /Library/ColorSync/Profiles/Displays/*-{ID}.icc /Library/ColorSync/Profiles/Displays/*-{other}.icc")));
    }
}
