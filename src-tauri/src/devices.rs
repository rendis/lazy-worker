//! What this device shows in the Devices view: its name and its kind.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Laptop,
    Desktop,
}

/// When a full shell that this device granted ends: Unix seconds, or `"untilOff"` until the user turns it off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
#[cfg_attr(not(unix), allow(dead_code))]
pub enum ShellUntil {
    At(u64),
    Off(UntilOff),
}

/// The one word that stands for no end time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UntilOff {
    #[serde(rename = "untilOff")]
    UntilOff,
}

#[cfg_attr(not(unix), allow(dead_code))]
impl ShellUntil {
    pub const OFF: Self = Self::Off(UntilOff::UntilOff);

    /// True while the grant lasts at `now` (Unix seconds).
    pub fn active(self, now: u64) -> bool {
        match self {
            Self::At(end) => end > now,
            Self::Off(_) => true,
        }
    }
}

/// A shell that this device granted, as the webview reads it: `{ "until": <seconds> | "untilOff" }`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellGrant {
    pub until: ShellUntil,
}

/// Whether a device that has Files may change what it reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FilesMode {
    Read,
    ReadWrite,
}

/// What a device that has Files reaches: the folders the user chose, the home folder, or the whole
/// disk. `Disk` is the earlier stored word for `/` and keeps that meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FilesScope {
    Folders,
    Home,
    Disk,
}

/// The Files permission that this device granted to one device. Only the person at this device
/// grants it, for a time, and pairing never does. It ends like a shell: at `until`, or when the person turns it off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(not(unix), allow(dead_code))]
pub struct FilesGrant {
    pub scope: FilesScope,
    /// Absolute paths of existing folders. The home folder alone for `Home`, and empty for the whole disk.
    #[serde(default)]
    pub folders: Vec<String>,
    pub mode: FilesMode,
    pub until: ShellUntil,
}

/// A Files grant as the webview reads it. The folders are shown with `~` for the home folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(not(unix), allow(dead_code))]
pub struct FilesView {
    pub scope: FilesScope,
    pub folders: Vec<String>,
    pub mode: FilesMode,
    pub until: ShellUntil,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    /// Empty when the system gives no name. The webview then shows its own words.
    pub name: String,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RemoteLogin {
    Off,
    On,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PasswordLogin {
    Blocked,
    Allowed,
    Unknown,
}

/// The state of the system SSH server, which other devices use to reach this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteAccess {
    pub remote_login: RemoteLogin,
    pub password_login: PasswordLogin,
    /// Whether the system lets this user log in over SSH. Nothing when it could not be read.
    pub user_allowed: Option<bool>,
    /// True while our own drop-in file is in the SSH server configuration.
    pub managed_file: bool,
    /// True while that file holds the text of this version. An older text gets the same prompt again.
    pub managed_current: bool,
    /// True when every check of SSH protection passed. See `remote::access::protected`.
    pub ssh_protected: bool,
    /// The major version of macOS, which decides what the System Settings guide shows.
    pub macos_major: Option<u32>,
}

impl RemoteAccess {
    /// For a platform that has no system SSH server to read.
    #[cfg(not(unix))]
    pub fn unavailable() -> Self {
        Self {
            remote_login: RemoteLogin::Off,
            password_login: PasswordLogin::Unknown,
            user_allowed: None,
            managed_file: false,
            managed_current: false,
            ssh_protected: false,
            macos_major: None,
        }
    }
}

/// Whether this device lets another one pair with it now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pairing {
    pub open: bool,
    /// Unix seconds when the window closes, or nothing while it is closed.
    pub expires: Option<u64>,
    pub attempts_left: u8,
}

impl Pairing {
    pub fn closed() -> Self {
        Self {
            open: false,
            expires: None,
            attempts_left: 0,
        }
    }
}

/// A device that this one controls, as the Devices view shows it. The tools list comes in a later
/// step and is empty until then.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub user: String,
    pub host: String,
    pub port: u16,
    pub added: u64,
    /// Nothing until the first reachability check ends.
    pub online: Option<bool>,
    /// Why a device that is there does not let this Mac in: `denied` (it removed this Mac) or
    /// `remoteOff` (its remote access is off). Nothing otherwise.
    pub refusal: Option<&'static str>,
    /// The Lazy Worker version the device last reported, kept for when it does not answer.
    pub last_version: Option<String>,
    pub tools: Vec<()>,
    pub apps: RemoteApps,
    /// What this Mac keeps back from the device, as its hub. It shares the rest of what is on.
    #[cfg(unix)]
    pub share: crate::remote::controlled::Share,
    /// Links up to the device now, one for each service shared with it.
    pub share_channels: usize,
    /// The services shared with the device now: what is on here, less what is kept back.
    pub share_services: usize,
    /// What this Mac can bridge to the device from the other devices it controls, kept back or not.
    #[cfg(unix)]
    pub share_bridged: Vec<crate::remote::hub::BridgeChoice>,
}

/// `pinned` holds bundle identifiers. The view reads the list itself, because it changes while the view is open.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RemoteApps {
    pub pinned: Vec<String>,
}

#[cfg(unix)]
impl Remote {
    pub fn new(device: &crate::remote::controlled::Controlled, online: Option<bool>) -> Self {
        Self {
            id: device.id.clone(),
            name: device.name.clone(),
            kind: device.kind,
            user: device.user.clone(),
            host: device.host.clone(),
            port: device.port,
            added: device.added,
            online,
            refusal: None,
            last_version: None,
            tools: Vec::new(),
            apps: RemoteApps {
                pinned: device.pinned.clone(),
            },
            share: device.share.clone(),
            share_channels: 0,
            share_services: 0,
            share_bridged: Vec::new(),
        }
    }
}

/// A device that may control this one, as the Devices view shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Controller {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// Unix seconds, or nothing before its first request.
    pub last_access: Option<u64>,
    /// True while it has an open connection.
    pub connected: bool,
    pub permissions: ControllerPermissions,
    /// The shell that this device granted it, or nothing while it is off.
    pub shell: Option<ShellGrant>,
    /// The files that this device granted it, or nothing while they are off.
    pub files: Option<FilesView>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControllerPermissions {
    /// Full control, Custom with its list, or Paired only.
    pub level: crate::capabilities::Level,
    pub screen: bool,
    /// Whether the level grants the mailbox, so the row shows its button.
    pub mailbox: bool,
    pub shell: bool,
    pub files: bool,
    /// The list that choosing Custom brings back: the last one, or the one a pairing offers.
    pub custom: Vec<crate::capabilities::Capability>,
}

#[cfg(unix)]
impl Controller {
    pub fn new(peer: &crate::remote::peers::Peer, connected: bool, home: Option<&std::path::Path>) -> Self {
        let files = peer
            .files_grant
            .as_ref()
            .filter(|grant| grant.until.active(crate::remote::now()))
            .map(|grant| FilesView {
                scope: grant.scope,
                folders: grant.folders.iter().map(|folder| crate::remote::files::tilde(folder, home)).collect(),
                mode: grant.mode,
                until: grant.until,
            });
        Self {
            id: peer.id.clone(),
            name: peer.name.clone(),
            kind: peer.kind,
            last_access: peer.last_access,
            connected,
            permissions: ControllerPermissions {
                level: peer.permissions.level.clone(),
                screen: peer.permissions.screen,
                mailbox: peer.permissions.allows(crate::capabilities::Capability::Mailbox),
                shell: peer.permissions.shell,

                files: files.is_some(),
                custom: peer.permissions.custom.clone().unwrap_or_else(|| match crate::capabilities::Level::pairing_default() {
                    crate::capabilities::Level::Custom { capabilities } => capabilities,
                    _ => Vec::new(),
                }),
            },
            shell: peer
                .shell_until
                .filter(|until| until.active(crate::remote::now()))
                .map(|until| ShellGrant { until }),
            files,
        }
    }
}

/// Whether the app socket that other devices reach is listening, and why not when it is not.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Socket {
    pub listening: bool,
    pub error: Option<String>,
}

impl Socket {
    #[cfg(unix)]
    pub fn listening() -> Self {
        Self { listening: true, error: None }
    }

    pub fn unavailable(error: &str) -> Self {
        Self { listening: false, error: Some(error.to_owned()) }
    }
}

/// The list the Devices view draws.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub this_device: ThisDevice,
    pub devices: Vec<Remote>,
    /// The devices this Mac forgot while they were out of reach, which it still asks to take its
    /// key out. The person can bring one back or drop the request.
    pub leaving: Vec<Leaving>,
    /// How many of `devices` get each service of this Mac while it is on, as the Proxy cards say it.
    pub shared: ShareCounts,
}

/// A device that this Mac forgot while it was out of reach, by its name and kind.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Leaving {
    pub id: String,
    pub name: String,
    pub kind: Kind,
}

/// How many of the devices this Mac controls get each of its services while it is on here: every
/// device that does not keep it back in its share. Sharing is on by default, so a new device counts.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareCounts {
    pub pass_through: usize,
    /// By the id of each provider server of this Mac.
    pub providers: std::collections::BTreeMap<String, usize>,
}

impl ShareCounts {
    pub fn new(shares: &[&crate::remote::controlled::Share], providers: &[String]) -> Self {
        Self {
            pass_through: shares.iter().filter(|share| !share.no_pass_through).count(),
            providers: providers
                .iter()
                .map(|id| (id.clone(), shares.iter().filter(|share| share.covers_provider(id)).count()))
                .collect(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThisDevice {
    #[serde(flatten)]
    pub device: Device,
    pub remote_access: RemoteAccess,
    pub pairing: Pairing,
    /// The user name of this process, which the Add device window offers as the first guess for
    /// the account on the other device. Nothing when the system gives none.
    pub account: Option<String>,
    /// The home folder of this user, shown where the person shares it.
    pub home: Option<String>,
    pub controllers: Vec<Controller>,
    /// What a level can grant, in the order and the modules of the capability window.
    pub capabilities: Vec<crate::capabilities::Declared>,
    /// The level a pairing window offers first.
    pub pairing_level: crate::capabilities::Level,
    /// The level the window offers for a device that is the person's own. The person chooses it at this device.
    pub recommended_level: crate::capabilities::Level,
    pub socket: Socket,
    /// Changes to `~/.ssh/authorized_keys` that happened while a device had a shell, until dismissed.
    pub warnings: Vec<KeysWarning>,
}

/// `~/.ssh/authorized_keys` changed while a device had a shell on this one. Kept in memory until dismissed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeysWarning {
    pub id: u64,
    pub peer: String,
    pub name: String,
    /// Unix seconds.
    pub time: u64,
}

#[cfg(target_os = "macos")]
#[path = "devices/macos.rs"]
mod platform;

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::{Device, Kind};

    pub fn this_device() -> Device {
        let name = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_default();
        Device {
            name: name.trim().to_owned(),
            kind: Kind::Desktop,
        }
    }
}

/// What the Devices view reads from the stores, before the system is asked anything.
pub struct Stores {
    pub controllers: Vec<Controller>,
    pub socket: Socket,
    pub pairing: Pairing,
    pub devices: Vec<Remote>,
    pub leaving: Vec<Leaving>,
    pub warnings: Vec<KeysWarning>,
    pub home: Option<String>,
    /// The ids of the provider servers of this Mac, which the share counts name.
    pub providers: Vec<String>,
}

/// This device by its name and kind. It runs commands, so call it off the main thread.
#[cfg(unix)]
pub fn this_device() -> Device {
    platform::this_device()
}

/// Reads the system, so call it off the main thread.
pub fn overview(stores: Stores, remote_access: RemoteAccess) -> Overview {
    Overview {
        this_device: ThisDevice {
            device: platform::this_device(),
            remote_access,
            pairing: stores.pairing,
            #[cfg(unix)]
            account: crate::remote::pairing::current_account(),
            #[cfg(not(unix))]
            account: None,
            home: stores.home,
            controllers: stores.controllers,
            capabilities: crate::capabilities::registry(),
            pairing_level: crate::capabilities::Level::pairing_default(),
            recommended_level: crate::capabilities::Level::recommended(),
            socket: stores.socket,
            warnings: stores.warnings,
        },
        shared: ShareCounts::new(&stores.devices.iter().map(|device| &device.share).collect::<Vec<_>>(), &stores.providers),
        devices: stores.devices,
        leaving: stores.leaving,
    }
}

/// `pmset -g batt` lists an `InternalBattery` item on a laptop. A desktop lists only its power source.
#[cfg(any(target_os = "macos", test))]
fn kind_from_power_report(report: &str) -> Kind {
    if report.contains("InternalBattery") {
        Kind::Laptop
    } else {
        Kind::Desktop
    }
}

/// The name a command printed: one trimmed line, or nothing when it is empty.
#[cfg(any(target_os = "macos", test))]
fn name_from_output(output: &str) -> Option<String> {
    let name = output.lines().next()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_service_counts_the_devices_that_do_not_keep_it_back() {
        use crate::remote::controlled::Share;
        let providers = ["p-kimi".to_owned(), "p-glm".to_owned()];
        // No device: nothing is shared with anyone.
        let none = ShareCounts::new(&[], &providers);
        assert_eq!(none.pass_through, 0);
        assert_eq!(none.providers.values().copied().collect::<Vec<_>>(), [0, 0]);
        // Sharing is on by default, so two new devices get everything.
        let all = Share::default();
        let kept = Share { no_pass_through: true, no_providers: vec!["p-kimi".into()], ..Default::default() };
        let counts = ShareCounts::new(&[&all, &all], &providers);
        assert_eq!((counts.pass_through, counts.providers["p-kimi"]), (2, 2));
        // A device that keeps something back is not counted for it, and still is for the rest.
        let counts = ShareCounts::new(&[&all, &kept, &all], &providers);
        assert_eq!(counts.pass_through, 2);
        assert_eq!((counts.providers["p-kimi"], counts.providers["p-glm"]), (2, 3));
    }

    #[test]
    fn a_power_report_with_an_internal_battery_is_a_laptop() {
        let report = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1) 87%; discharging; 5:12 remaining present: true\n";
        assert_eq!(kind_from_power_report(report), Kind::Laptop);
    }

    #[test]
    fn a_power_report_without_a_battery_is_a_desktop() {
        assert_eq!(
            kind_from_power_report("Now drawing from 'AC Power'\n"),
            Kind::Desktop
        );
        assert_eq!(kind_from_power_report(""), Kind::Desktop);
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
    fn the_overview_uses_the_names_the_webview_reads() {
        let value = serde_json::to_value(Overview {
            this_device: ThisDevice {
                device: Device {
                    name: "Studio".into(),
                    kind: Kind::Laptop,
                },
                remote_access: RemoteAccess {
                    remote_login: RemoteLogin::On,
                    password_login: PasswordLogin::Blocked,
                    user_allowed: None,
                    managed_file: true,
                    managed_current: true,
                    ssh_protected: true,
                    macos_major: Some(26),
                },
                pairing: Pairing {
                    open: true,
                    expires: Some(1_800_000_000),
                    attempts_left: 2,
                },
                account: Some("me".into()),
                home: Some("/Users/me".into()),
                controllers: Vec::new(),
                capabilities: crate::capabilities::registry(),
                pairing_level: crate::capabilities::Level::pairing_default(),
                recommended_level: crate::capabilities::Level::recommended(),
                socket: Socket::unavailable("x"),

                warnings: Vec::new(),
            },
            devices: Vec::new(),
            leaving: Vec::new(),
            shared: ShareCounts::new(&[], &["p-kimi".into()]),
        })
        .unwrap();
        assert_eq!(value["shared"], serde_json::json!({"passThrough": 0, "providers": {"p-kimi": 0}}));
        assert_eq!(value["thisDevice"]["name"], "Studio");
        assert_eq!(value["thisDevice"]["kind"], "laptop");
        assert_eq!(
            value["thisDevice"]["remoteAccess"],
            serde_json::json!({
                "remoteLogin": "on", "passwordLogin": "blocked", "userAllowed": null, "managedFile": true,
                "managedCurrent": true, "sshProtected": true, "macosMajor": 26
            })
        );
        assert_eq!(
            value["thisDevice"]["pairing"],
            serde_json::json!({"open": true, "expires": 1_800_000_000u64, "attemptsLeft": 2})
        );
        assert_eq!(
            serde_json::to_value(Pairing::closed()).unwrap(),
            serde_json::json!({"open": false, "expires": null, "attemptsLeft": 0})
        );
        assert_eq!(value["thisDevice"]["account"], "me");
        assert_eq!(value["thisDevice"]["home"], "/Users/me");
        assert_eq!(value["devices"], serde_json::json!([]));
        assert_eq!(value["thisDevice"]["socket"]["listening"], false);
        assert_eq!(value["thisDevice"]["socket"]["error"], "x");
    }
}
