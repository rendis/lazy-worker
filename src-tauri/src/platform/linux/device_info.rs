//! The Linux adapter of `DeviceInfo`, from the files that systemd and the kernel keep.

use crate::platform::{unix, DeviceInfo, DeviceKind, Interface};
use std::{fs, path::Path, sync::Arc};

pub fn adapter() -> Arc<dyn DeviceInfo> {
    Arc::new(Linux)
}

struct Linux;

/// The value of a `NAME=value` line, as `/etc/os-release` and `/etc/machine-info` write it (os-release(5)).
fn assigned(text: &str, name: &str) -> Option<String> {
    let value = text.lines().find_map(|line| line.trim().strip_prefix(name)?.strip_prefix('='))?.trim();
    let quoted = ['"', '\''].iter().find_map(|&mark| value.strip_prefix(mark)?.strip_suffix(mark));
    let value = quoted.unwrap_or(value).replace("\\\"", "\"").replace("\\$", "$").replace("\\`", "`").replace("\\\\", "\\");
    (!value.is_empty()).then_some(value)
}

fn read(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok()
}

/// A power supply of the device itself. The battery of a mouse or a headset says `Device`.
fn has_battery() -> bool {
    let Ok(supplies) = fs::read_dir("/sys/class/power_supply") else { return false };
    supplies.flatten().any(|supply| {
        let says = |file: &str| read(supply.path().join(file)).map(|text| text.trim().to_owned());
        says("type").as_deref() == Some("Battery") && says("scope").as_deref() != Some("Device")
    })
}

/// A device that a program made (`tun`), WireGuard, and point-to-point links. No network card is one of them.
fn is_tunnel(name: &str) -> bool {
    let folder = Path::new("/sys/class/net").join(name);
    folder.join("tun_flags").exists()
        || name.starts_with("ppp")
        || read(folder.join("uevent")).is_some_and(|facts| assigned(&facts, "DEVTYPE").as_deref() == Some("wireguard"))
}

/// A locale such as `es_CL.UTF-8` as a language tag, or nothing for the ones that name no language.
fn tag(locale: &str) -> Option<String> {
    let name = locale.split(['.', '@']).next()?;
    (!matches!(name, "" | "C" | "POSIX")).then(|| name.replace('_', "-"))
}

/// The languages of the person, as gettext reads them: the list of `LANGUAGE`, then the locale of the messages.
fn languages(variable: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let value = |name: &str| variable(name).filter(|value| !value.is_empty());
    let locale = value("LC_ALL").or_else(|| value("LC_MESSAGES")).or_else(|| value("LANG")).and_then(|locale| tag(&locale));
    // `LANGUAGE` counts only beside a locale that names a language.
    let Some(locale) = locale else { return Vec::new() };
    let mut list: Vec<String> = value("LANGUAGE").iter().flat_map(|list| list.split(':')).filter_map(tag).collect();
    if !list.contains(&locale) {
        list.push(locale);
    }
    list
}

fn hostname() -> Option<String> {
    let name = read("/proc/sys/kernel/hostname")?;
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

impl DeviceInfo for Linux {
    /// The name in Settings, or the one of the network.
    fn name(&self) -> Option<String> {
        read("/etc/machine-info").and_then(|text| assigned(&text, "PRETTY_HOSTNAME")).or_else(hostname)
    }

    fn kind(&self) -> DeviceKind {
        if has_battery() { DeviceKind::Laptop } else { DeviceKind::Desktop }
    }

    fn local_hostname(&self) -> Option<String> {
        hostname()?.split('.').next().map(str::to_owned)
    }

    fn interfaces(&self) -> Vec<Interface> {
        unix::interfaces::own().into_iter().map(|(name, address)| Interface { tunnel: is_tunnel(&name), address }).collect()
    }

    fn languages(&self) -> Vec<String> {
        languages(|name| std::env::var(name).ok())
    }

    fn current_user(&self) -> Option<String> {
        unix::user_session::user_name()
    }

    fn system_major(&self) -> Option<u32> {
        assigned(&read("/etc/os-release")?, "VERSION_ID")?.split('.').next()?.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_value_with_and_without_quotes() {
        let text = "NAME=\"Ubuntu\"\nVERSION_ID=\"26.04\"\nID=ubuntu\nPRETTY_HOSTNAME=\"Ana \\\"Dev\\\" ñ\"\nEMPTY=\n";
        assert_eq!(assigned(text, "VERSION_ID").as_deref(), Some("26.04"));
        assert_eq!(assigned(text, "ID").as_deref(), Some("ubuntu"));
        assert_eq!(assigned(text, "PRETTY_HOSTNAME").as_deref(), Some("Ana \"Dev\" ñ"));
        assert_eq!(assigned(text, "EMPTY"), None);
        assert_eq!(assigned(text, "VERSION"), None);
    }

    #[test]
    fn the_languages_follow_the_locale_of_the_person() {
        let of = |values: &'static [(&str, &str)]| {
            languages(|name| values.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).to_owned()))
        };
        assert_eq!(of(&[("LANG", "es_CL.UTF-8")]), ["es-CL"]);
        assert_eq!(of(&[("LANGUAGE", "es_CL:es:en"), ("LANG", "en_US.UTF-8")]), ["es-CL", "es", "en", "en-US"]);
        assert_eq!(of(&[("LANG", "en_US.UTF-8"), ("LC_ALL", "pt_BR.UTF-8")]), ["pt-BR"]);
        assert!(of(&[("LANGUAGE", "es"), ("LANG", "C.UTF-8")]).is_empty());
        assert!(of(&[]).is_empty());
    }

    #[test]
    fn this_device_has_a_name_an_address_and_a_user() {
        assert!(Linux.name().is_some());
        assert!(Linux.interfaces().iter().any(|interface| interface.address.is_loopback()));
        assert!(!Linux.interfaces().iter().any(|interface| interface.address.is_loopback() && interface.tunnel));
        assert!(Linux.current_user().is_some());
        assert!(Linux.system_major().is_some());
    }
}
