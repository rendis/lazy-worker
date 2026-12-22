//! The macOS adapter of `DeviceInfo`, from the tools of the system, each at its fixed path and with no shell.

use crate::platform::{unix::interfaces, DeviceInfo, DeviceKind, Interface};
use objc2_foundation::NSLocale;
use std::{process::Stdio, sync::Arc};

pub fn adapter() -> Arc<dyn DeviceInfo> {
    Arc::new(Mac)
}

struct Mac;

/// The output of a tool, or nothing when it fails.
fn output(program: &str, args: &[&str]) -> Option<String> {
    let output = crate::spawn::command(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

impl DeviceInfo for Mac {
    fn name(&self) -> Option<String> {
        output("/usr/sbin/scutil", &["--get", "ComputerName"])
            .and_then(|name| name_from_output(&name))
            .or_else(|| output("/bin/hostname", &[]).and_then(|name| name_from_output(&name)))
    }

    /// `hw.model` is `MacNN,N` on Apple silicon, so the battery tells a laptop from a desktop.
    fn kind(&self) -> DeviceKind {
        output("/usr/bin/pmset", &["-g", "batt"]).map_or(DeviceKind::Desktop, |report| kind_from_power_report(&report))
    }

    fn local_hostname(&self) -> Option<String> {
        output("/usr/sbin/scutil", &["--get", "LocalHostName"]).and_then(|name| name_from_output(&name))
    }

    /// macOS names every tunnel `utun`.
    fn interfaces(&self) -> Vec<Interface> {
        interfaces::own().into_iter().map(|(name, address)| Interface { tunnel: name.starts_with("utun"), address }).collect()
    }

    fn languages(&self) -> Vec<String> {
        NSLocale::preferredLanguages().iter().map(|tag| tag.to_string()).collect()
    }

    fn current_user(&self) -> Option<String> {
        output("/usr/bin/id", &["-un"]).and_then(|name| name_from_output(&name))
    }

    fn system_major(&self) -> Option<u32> {
        output("/usr/bin/sw_vers", &["-productVersion"]).and_then(|version| parse_major(&version))
    }
}

/// `12.7.6` and `26.6.2` give 12 and 26.
fn parse_major(version: &str) -> Option<u32> {
    version.trim().split('.').next()?.parse().ok()
}

/// `pmset -g batt` lists an `InternalBattery` item on a laptop. A desktop lists only its power source.
fn kind_from_power_report(report: &str) -> DeviceKind {
    if report.contains("InternalBattery") {
        DeviceKind::Laptop
    } else {
        DeviceKind::Desktop
    }
}

/// The name a command printed: one trimmed line, or nothing when it is empty.
fn name_from_output(output: &str) -> Option<String> {
    let name = output.lines().next()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_power_report_with_an_internal_battery_is_a_laptop() {
        let report = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1) 87%; discharging; 5:12 remaining present: true\n";
        assert_eq!(kind_from_power_report(report), DeviceKind::Laptop);
    }

    #[test]
    fn a_power_report_without_a_battery_is_a_desktop() {
        assert_eq!(
            kind_from_power_report("Now drawing from 'AC Power'\n"),
            DeviceKind::Desktop
        );
        assert_eq!(kind_from_power_report(""), DeviceKind::Desktop);
    }

    #[test]
    fn a_name_is_the_first_line_without_its_edges() {
        assert_eq!(
            name_from_output("  Alex’s MacBook Pro \n"),
            Some("Alex’s MacBook Pro".into())
        );
        assert_eq!(name_from_output("\n"), None);
        assert_eq!(name_from_output(""), None);
    }

    #[test]
    fn reads_the_major_version_of_the_system() {
        assert_eq!(parse_major("12.7.6\n"), Some(12));
        assert_eq!(parse_major("26.6.2"), Some(26));
        assert_eq!(parse_major(""), None);
    }
}
