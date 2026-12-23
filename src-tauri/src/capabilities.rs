//! What another device may do here, as capabilities that the modules declare, and the level that
//! the person at this device chooses for each paired device.
//!
//! Every `dispatch::Request` names the capability it needs (`Request::access`), and so does every
//! link to a service here (`remote::server`). A level grants them: Full control grants every
//! capability, also one that a later version adds; Custom grants the ones it lists and never a new
//! one by itself; Paired only grants the mailbox. The words for each capability live in
//! `src/i18n/messages.ts` (`cap*` keys), and the webview reads the registry from the devices overview.

use crate::platform;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// One thing that a module lets another device do here. The order is the order of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    /// See the tools and their state, and change their settings.
    Tools,
    /// Turn Activity and Caffeinate on or off, and choose how they run.
    Awake,
    /// Use the Pass-through of this device and turn it on or off.
    PassThrough,
    /// Use the AI servers of this device, see their models, and turn them on or off.
    Providers,
    /// Lend this device its own Pass-through and AI servers, as a hub.
    Hub,
    /// See the applications of this device and open them.
    Applications,
    /// Run and schedule the actions saved on this device.
    Actions,
    /// Leave texts and files in the mailbox of this device and pick up what waits.
    Mailbox,
    /// Read the meetings saved on this device. Never a live transcript, and never a recording or a setting.
    Meetings,
    /// See whether Screen Sharing is on and open this screen through Lazy Worker. macOS still asks for the password.
    Screen,
    /// Use one application of this device in a window there: see it, and move the pointer and type in it. It is real
    /// control of that application, so it stays apart from `Applications`, which only opens them.
    UseApplications,
}

/// The module that declares a capability. The window groups the capabilities under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Module {
    Tools,
    Awake,
    Ai,
    Applications,
    Actions,
    Mailbox,
    Meetings,
    Screen,
}

impl Capability {
    /// Every capability, in the order of the window. A new one goes here and in `module`.
    pub const ALL: [Capability; 11] = [
        Self::Tools,
        Self::Awake,
        Self::PassThrough,
        Self::Providers,
        Self::Hub,
        Self::Applications,
        Self::Actions,
        Self::Mailbox,
        Self::Meetings,
        Self::Screen,
        Self::UseApplications,
    ];

    /// The module that declares it. There is no default arm: a new capability must name its module.
    pub fn module(self) -> Module {
        match self {
            Self::Tools => Module::Tools,
            Self::Awake => Module::Awake,
            Self::PassThrough | Self::Providers | Self::Hub => Module::Ai,
            Self::Applications | Self::UseApplications => Module::Applications,
            Self::Actions => Module::Actions,
            Self::Mailbox => Module::Mailbox,
            Self::Meetings => Module::Meetings,
            Self::Screen => Module::Screen,
        }
    }

    /// Whether a device that can do `can` has anything behind it. The others are not offered there, and a level
    /// that grants everything still grants nothing of them.
    pub fn exists(self, can: &platform::Capabilities) -> bool {
        match self {
            Self::Applications => can.applications,
            Self::UseApplications => can.device_windows,
            Self::Meetings => can.meetings,
            Self::Screen => can.screen_sharing,
            Self::Tools | Self::Awake | Self::PassThrough | Self::Providers | Self::Hub | Self::Actions | Self::Mailbox => true,
        }
    }

    const fn bit(self) -> u32 {
        1 << (self as u32)
    }

    fn parse(text: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(text.to_owned())).ok()
    }
}

/// The capabilities that a level grants now, kept by value so an origin stays `Copy`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Granted(u32);

impl Granted {
    /// Every capability, those that a later version adds too.
    const EVERYTHING: Self = Self(u32::MAX);

    /// Exactly these capabilities.
    pub const fn of(capabilities: &[Capability]) -> Self {
        let (mut bits, mut index) = (0, 0);
        while index < capabilities.len() {
            bits |= capabilities[index].bit();
            index += 1;
        }
        Self(bits)
    }

    pub fn allows(self, capability: Capability) -> bool {
        self.0 & capability.bit() != 0
    }

    /// Capabilities that `self` grants and `next` no longer does.
    pub fn lost(self, next: Self) -> impl Iterator<Item = Capability> {
        Capability::ALL.into_iter().filter(move |capability| self.allows(*capability) && !next.allows(*capability))
    }

    #[cfg(test)]
    fn allows_bit(self, bit: u32) -> bool {
        self.0 & (1 << bit) != 0
    }
}

/// What a paired device may do here, as the person at this device chose it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Level {
    /// Everything, also a capability that a later version adds.
    Full,
    /// Only the listed capabilities. A capability that a later version adds is not in the list.
    Custom {
        #[serde(serialize_with = "write_list", deserialize_with = "read_list")]
        capabilities: Vec<Capability>,
    },
    /// The devices see each other and use the mailbox, and nothing else.
    Paired,
}

/// The capabilities that the old Control permission covered.
pub const CONTROL: [Capability; 5] = [
    Capability::Tools,
    Capability::Awake,
    Capability::PassThrough,
    Capability::Providers,
    Capability::Hub,
];

/// What the person at a device offers for a second device of their own: what Control covered, plus the applications, the
/// actions, the mailbox and the screen. Never Meetings or using an application in a window, and never Files or Terminal,
/// which are separate grants that no level gives.
pub const RECOMMENDED: [Capability; 9] = [
    Capability::Tools,
    Capability::Awake,
    Capability::PassThrough,
    Capability::Providers,
    Capability::Hub,
    Capability::Applications,
    Capability::Actions,
    Capability::Mailbox,
    Capability::Screen,
];

impl Level {
    pub fn granted(&self) -> Granted {
        match self {
            Self::Full => Granted::EVERYTHING,
            // Using an application needs its list and opens it, which is what Applications allows.
            Self::Custom { capabilities } if capabilities.contains(&Capability::UseApplications) => {
                Granted(Granted::of(capabilities).0 | Capability::Applications.bit())
            }
            Self::Custom { capabilities } => Granted::of(capabilities),

            Self::Paired => Granted(Capability::Mailbox.bit()),
        }
    }

    pub fn allows(&self, capability: Capability) -> bool {
        self.granted().allows(capability)
    }

    /// A custom level with these capabilities, sorted and without repeats.
    pub fn custom(capabilities: impl IntoIterator<Item = Capability>) -> Self {
        let mut capabilities: Vec<Capability> = capabilities.into_iter().collect();
        capabilities.sort();
        capabilities.dedup();
        Self::Custom { capabilities }
    }

    /// Keeps a list sorted and without repeats, as the file stores it.
    pub fn normalized(self) -> Self {
        match self {
            Self::Custom { capabilities } => Self::custom(capabilities),
            other => other,
        }
    }

    /// The level of a device whose permissions an older version saved as separate switches.
    /// All four on is Full control, the mailbox alone is Paired only, and anything else is Custom
    /// with what it had, so the migration never grants more than before.
    pub fn from_legacy(control: bool, applications: bool, actions: bool, mailbox: bool) -> Self {
        match (control, applications, actions, mailbox) {
            (true, true, true, true) => Self::Full,
            (false, false, false, true) => Self::Paired,
            _ => Self::custom(
                CONTROL
                    .into_iter()
                    .filter(|_| control)
                    .chain(applications.then_some(Capability::Applications))
                    .chain(actions.then_some(Capability::Actions))
                    .chain(mailbox.then_some(Capability::Mailbox)),
            ),
        }
    }

    /// This level with `capability` too, granting nothing else more: Full already has it, a Custom list takes it, and
    /// Paired only becomes the mailbox with it. It migrates a Screen that an older version kept beside the level.
    pub fn with(self, capability: Capability) -> Self {
        match self {
            Self::Full => Self::Full,
            Self::Custom { capabilities } => Self::custom(capabilities.into_iter().chain([capability])),
            Self::Paired => Self::custom([Capability::Mailbox, capability]),
        }
    }

    /// The level a pairing window grants when the person changes nothing: what Control alone gave before.
    pub fn pairing_default() -> Self {
        Self::from_legacy(true, false, false, false)
    }

    /// What the window offers when the person says the new device is theirs. It is an ordinary `Custom` list, so every
    /// version that reads levels reads it. It is the person's choice at this device; nothing in a pairing sets it.
    pub fn recommended(can: &platform::Capabilities) -> Self {
        Self::custom(RECOMMENDED.into_iter().filter(|capability| capability.exists(can)))
    }
}

pub(crate) fn write_list<S: Serializer>(capabilities: &[Capability], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(capabilities)
}

/// Reads a list of capability names. A name this version does not know, which a later version
/// wrote, is dropped, so the list never grants more than this version can check.
pub(crate) fn read_list<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Capability>, D::Error> {
    let names = Vec::<String>::deserialize(deserializer)?;
    if names.len() > 64 {
        return Err(serde::de::Error::custom("too many capabilities"));
    }
    let mut capabilities: Vec<Capability> = names.iter().filter_map(|name| Capability::parse(name)).collect();
    capabilities.sort();
    capabilities.dedup();
    Ok(capabilities)
}

/// One line of the registry, for the window that lists the capabilities.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Declared {
    pub id: Capability,
    pub module: Module,
}

/// What a device that can do `can` offers, in the order of the window.
pub fn registry(can: &platform::Capabilities) -> Vec<Declared> {
    Capability::ALL.into_iter().filter(|id| id.exists(can)).map(|id| Declared { id, module: id.module() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn using_an_application_grants_its_list_too() {
        let level = Level::custom([Capability::UseApplications]);
        assert!(level.allows(Capability::Applications) && level.allows(Capability::UseApplications));
        assert!(!Level::custom([Capability::Applications]).allows(Capability::UseApplications));
        assert!(!level.allows(Capability::Actions));
    }

    #[test]
    fn the_registry_names_every_capability_once_with_its_own_bit() {
        let mut seen = std::collections::HashSet::new();
        for capability in Capability::ALL {
            assert!(seen.insert(capability), "{capability:?} twice");
            assert!((capability as u32) < 31, "{capability:?} has no bit left for a later one");
        }
        let bits: std::collections::HashSet<u32> = Capability::ALL.iter().map(|capability| capability.bit()).collect();
        assert_eq!(bits.len(), Capability::ALL.len());
        assert_eq!(registry(&platform::fake::system().capabilities).len(), Capability::ALL.len());
    }

    #[test]
    fn a_system_offers_only_what_it_can_do() {
        let can = platform::Capabilities { controlled: true, ..platform::Capabilities::none() };
        let offered: Vec<Capability> = registry(&can).into_iter().map(|declared| declared.id).collect();
        assert_eq!(offered, CONTROL.into_iter().chain([Capability::Actions, Capability::Mailbox]).collect::<Vec<_>>());
        assert_eq!(Level::recommended(&can), Level::custom(offered));
    }

    #[test]
    fn full_control_covers_a_capability_added_later_and_custom_does_not() {
        // Bit 31 stands for a capability that a later version registers.
        let later = 31;
        assert!(Level::Full.granted().allows_bit(later));
        let everything_now = Level::custom(Capability::ALL);
        assert!(Capability::ALL.iter().all(|capability| everything_now.allows(*capability)));
        assert!(!everything_now.granted().allows_bit(later));
        assert!(!Level::Paired.granted().allows_bit(later));
    }

    #[test]
    fn each_level_grants_what_it_says() {
        for capability in Capability::ALL {
            assert!(Level::Full.allows(capability));
            assert_eq!(Level::Paired.allows(capability), capability == Capability::Mailbox, "{capability:?}");
        }
        let custom = Level::custom([Capability::Applications, Capability::Tools]);
        assert!(custom.allows(Capability::Applications) && custom.allows(Capability::Tools));
        assert!(!custom.allows(Capability::Mailbox) && !custom.allows(Capability::Actions));
        assert!(!Level::custom([]).allows(Capability::Mailbox));
    }

    #[test]
    fn the_old_switches_migrate_to_the_level_that_grants_no_more() {
        assert_eq!(Level::from_legacy(true, true, true, true), Level::Full);
        assert_eq!(Level::from_legacy(false, false, false, true), Level::Paired);
        assert_eq!(Level::from_legacy(false, false, false, false), Level::custom([]));
        assert_eq!(Level::from_legacy(false, true, false, false), Level::custom([Capability::Applications]));
        let control = Level::from_legacy(true, false, true, false);
        assert_eq!(control, Level::custom(CONTROL.into_iter().chain([Capability::Actions])));
        assert!(!control.allows(Capability::Mailbox) && !control.allows(Capability::Applications));
        assert_eq!(Level::pairing_default(), Level::custom(CONTROL));
    }

    #[test]
    fn the_recommended_level_is_a_plain_custom_list_without_files_terminal_or_the_rest() {
        let level = Level::recommended(&platform::fake::system().capabilities);
        assert!(matches!(level, Level::Custom { ref capabilities } if capabilities.len() == 9));
        // Never Meetings or using an application in a window. Files and Terminal are not capabilities at all.
        assert!(!level.allows(Capability::Meetings) && !level.allows(Capability::UseApplications));
        for capability in [Capability::Applications, Capability::Screen, Capability::Mailbox, Capability::Actions] {
            assert!(level.allows(capability), "{capability:?}");
        }
        for capability in CONTROL {
            assert!(level.allows(capability), "{capability:?}");
        }
        // It is stored as any custom list, and the current stable version reads it back as it is.
        let stored = serde_json::to_value(&level).unwrap();
        assert_eq!(stored["kind"], "custom");
        assert_eq!(serde_json::from_value::<Level>(stored).unwrap(), level);
        // The default of a pairing window is untouched.
        assert_eq!(Level::pairing_default(), Level::custom(CONTROL));
        assert_ne!(Level::pairing_default(), Level::recommended(&platform::fake::system().capabilities));
    }

    #[test]
    fn a_level_reads_strictly_and_drops_an_unknown_capability() {
        let read: Level = serde_json::from_value(json!({"kind": "custom", "capabilities": ["mailbox", "later", "tools", "tools"]})).unwrap();
        assert_eq!(read, Level::custom([Capability::Tools, Capability::Mailbox]));
        assert_eq!(serde_json::to_value(&read).unwrap(), json!({"kind": "custom", "capabilities": ["tools", "mailbox"]}));
        assert_eq!(serde_json::from_value::<Level>(json!({"kind": "full"})).unwrap(), Level::Full);
        assert!(serde_json::from_value::<Level>(json!({"kind": "everything"})).is_err());
        assert!(serde_json::from_value::<Level>(json!({"kind": "custom", "capabilities": vec!["tools"; 65]})).is_err());
    }

    #[test]
    fn lost_names_what_a_change_takes_away() {
        let before = Level::Full.granted();
        let after = Level::custom([Capability::Tools]).granted();
        let lost: Vec<Capability> = before.lost(after).collect();
        assert!(!lost.contains(&Capability::Tools));
        assert!(lost.contains(&Capability::Mailbox) && lost.contains(&Capability::Hub));
        assert_eq!(after.lost(before).count(), 0);
    }
}
