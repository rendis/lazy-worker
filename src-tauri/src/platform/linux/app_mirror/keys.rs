//! Keys on the wire are the ones of a Mac by their place on the keyboard (`kVK_…`). Linux counts them its own way, and
//! the two systems hold their shortcuts with other keys, so this device asks for what the person means: Control C here is
//! Command C in an app of a Mac, and Command C on a Mac is Control C in an app of this device.

use std::collections::BTreeMap;

/// Mac, Linux (`KEY_…` of `input-event-codes.h`).
const CODES: [(u16, u16); 113] = [
    (0, 30), (1, 31), (2, 32), (3, 33), (4, 35), (5, 34), (6, 44), (7, 45), (8, 46), (9, 47), (10, 86), (11, 48), (12, 16),
    (13, 17), (14, 18), (15, 19), (16, 21), (17, 20), (18, 2), (19, 3), (20, 4), (21, 5), (22, 7), (23, 6), (24, 13), (25, 10),
    (26, 8), (27, 12), (28, 9), (29, 11), (30, 27), (31, 24), (32, 22), (33, 26), (34, 23), (35, 25), (36, 28), (37, 38),
    (38, 36), (39, 40), (40, 37), (41, 39), (42, 43), (43, 51), (44, 53), (45, 49), (46, 50), (47, 52), (48, 15), (49, 57),
    (50, 41), (51, 14), (53, 1), (54, 126), (55, 125), (56, 42), (57, 58), (58, 56), (59, 29), (60, 54), (61, 100), (62, 97),
    (64, 187), (65, 83), (67, 55), (69, 78), (71, 69), (72, 115), (73, 114), (74, 113), (75, 98), (76, 96), (78, 74), (79, 188),
    (80, 189), (81, 117), (82, 82), (83, 79), (84, 80), (85, 81), (86, 75), (87, 76), (88, 77), (89, 71), (90, 190), (91, 72),
    (92, 73), (93, 124), (94, 89), (96, 63), (97, 64), (98, 65), (99, 61), (100, 66), (101, 67), (102, 123), (103, 87), (104, 122),
    (105, 183), (106, 186), (107, 184), (109, 68), (111, 88), (113, 185), (114, 110), (115, 102), (116, 104), (117, 111),
    (118, 62), (119, 107), (120, 60), (121, 109), (122, 59),
];
const ARROWS: [(u16, u16); 4] = [(123, 105), (124, 106), (125, 108), (126, 103)];

pub fn to_linux(mac: u16) -> Option<u16> {
    CODES.iter().chain(&ARROWS).find(|(code, _)| *code == mac).map(|(_, code)| *code)
}

pub fn to_mac(linux: u16) -> Option<u16> {
    CODES.iter().chain(&ARROWS).find(|(_, code)| *code == linux).map(|(code, _)| *code)
}

pub const CAPS_LOCK: u16 = 57;
const CAPS: u64 = 1 << 16;
const TAB: u16 = 48;
const HOME: u16 = 115;
const END: u16 = 119;
/// Left, right, delete and forward delete: by words with Control here, and with Option on a Mac.
const BY_WORDS: [u16; 4] = [123, 124, 51, 117];

/// The held keys that change the others, each with its code on the wire and its bit in the flags of a Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Held {
    Shift,
    Control,
    Option,
    RightOption,
    Command,
}

impl Held {
    fn of(mac: u16) -> Option<Self> {
        Some(match mac {
            56 | 60 => Self::Shift,
            59 | 62 => Self::Control,
            58 => Self::Option,
            61 => Self::RightOption,
            54 | 55 => Self::Command,
            _ => return None,
        })
    }

    fn code(self) -> u16 {
        match self {
            Self::Shift => 56,
            Self::Control => 59,
            Self::Option => 58,
            Self::RightOption => 61,
            Self::Command => 55,
        }
    }

    fn flag(self) -> u64 {
        match self {
            Self::Shift => 1 << 17,
            Self::Control => 1 << 18,
            Self::Option | Self::RightOption => 1 << 19,
            Self::Command => 1 << 20,
        }
    }
}

/// Between which devices the keys go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    /// Both hold their shortcuts with the same keys.
    #[default]
    Same,
    ToMac,
    /// To an app of a Mac that runs commands: Control C must end one there too, and Control Shift C copies as here.
    ToMacTerminal,
    FromMac,
    /// To an app here that runs commands, where Control Shift C copies.
    FromMacToTerminal,
}

/// One key for the wire: its code, whether it goes down, and the flags of a Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub code: u16,
    pub down: bool,
    pub flags: u64,
}

/// Turns the keys of the device where they are pressed into the ones of the device of the app.
#[derive(Default)]
pub struct Keys {
    pub way: Way,
    /// Caps Lock is on where the keys are.
    pub caps: bool,
    /// The keys that are down, by their code, with the code that was sent for them.
    down: BTreeMap<u16, u16>,
    here: Vec<Held>,
    there: Vec<Held>,
}

impl Keys {
    /// The flags for a click.
    pub fn flags(&self) -> u64 {
        self.there.iter().fold(if self.caps { CAPS } else { 0 }, |flags, held| flags | held.flag())
    }

    /// What must be held there for what is held here with this key, and the key itself.
    fn turned(&self, key: Option<u16>) -> (Vec<Held>, Option<u16>) {
        let (control, shift, command) = (self.here.contains(&Held::Control), self.here.contains(&Held::Shift), self.here.contains(&Held::Command));
        let by_words = key.is_some_and(|key| BY_WORDS.contains(&key));
        // Command with an arrow goes to an end of the line or of the text.
        let end = match key {
            Some(123 | 126) => Some(HOME),
            Some(124 | 125) => Some(END),
            _ => None,
        }
        .filter(|_| command && matches!(self.way, Way::FromMac | Way::FromMacToTerminal));
        let turn = |held: Held| match (self.way, held) {
            (Way::ToMac, Held::Control) if key == Some(TAB) => vec![Held::Control],
            (Way::ToMac, Held::Control) if by_words => vec![Held::Option],
            (Way::ToMac, Held::Control) => vec![Held::Command],
            (Way::ToMac, Held::Command) => vec![Held::Control],
            (Way::ToMacTerminal, Held::Control) if control && shift && key.is_some() => vec![Held::Command],
            (Way::ToMacTerminal, Held::Shift) if control && shift && key.is_some() => vec![],
            (Way::FromMac | Way::FromMacToTerminal, Held::Command) if matches!(key, Some(123 | 124)) => vec![],
            (Way::FromMacToTerminal, Held::Command) if end.is_none() => vec![Held::Control, Held::Shift],
            (Way::FromMac | Way::FromMacToTerminal, Held::Command) => vec![Held::Control],
            (Way::FromMac | Way::FromMacToTerminal, Held::Option) if by_words => vec![Held::Control],
            _ => vec![held],
        };
        let mut wanted: Vec<Held> = self.here.iter().flat_map(|held| turn(*held)).collect();
        wanted.sort();
        wanted.dedup();
        (wanted, end.or(key))
    }

    fn hold(&mut self, wanted: Vec<Held>, out: &mut Vec<Key>) {
        for held in std::mem::take(&mut self.there) {
            if wanted.contains(&held) {
                self.there.push(held);
                continue;
            }
            // The flags are the ones that stay held.
            let flags = self.flags() | wanted.iter().fold(0, |flags, held| flags | held.flag());
            out.push(Key { code: held.code(), down: false, flags });
        }
        for held in wanted {
            if !self.there.contains(&held) {
                self.there.push(held);
                out.push(Key { code: held.code(), down: true, flags: self.flags() });
            }
        }
    }

    /// A key went down or up.
    pub fn key(&mut self, mac: u16, down: bool) -> Vec<Key> {
        let mut out = Vec::new();
        if let Some(held) = Held::of(mac) {
            // Both keys of a kind count as one.
            if down { self.down.insert(mac, mac) } else { self.down.remove(&mac) };
            let some = self.down.keys().any(|key| Held::of(*key) == Some(held));
            self.here.retain(|other| *other != held);
            if some {
                self.here.push(held);
            }
            self.hold(self.turned(None).0, &mut out);
        } else if down {
            let (wanted, key) = self.turned(Some(mac));
            let code = key.unwrap_or(mac);
            self.hold(wanted, &mut out);
            out.push(Key { code, down, flags: self.flags() });
            if matches!(self.way, Way::FromMac | Way::FromMacToTerminal) && self.here.contains(&Held::Command) {
                // A Mac does not say that a key of a Command shortcut came up, and it repeats a held one itself.
                out.push(Key { code, down: false, flags: self.flags() });
                self.hold(self.turned(None).0, &mut out);
            } else {
                self.down.insert(mac, code);
            }
        } else if let Some(code) = self.down.remove(&mac) {
            out.push(Key { code, down, flags: self.flags() });
            self.hold(self.turned(None).0, &mut out);
        }
        out
    }

    /// Caps Lock was pressed here. The wire says what it became, once for each press, as the keyboard of a Mac does.
    pub fn press_caps(&mut self) -> Key {
        self.caps = !self.caps;
        Key { code: CAPS_LOCK, down: self.caps, flags: self.flags() }
    }

    /// The keys are no longer heard: every one that is down comes up there.
    pub fn release(&mut self) -> Vec<Key> {
        let mut out: Vec<Key> = Vec::new();
        for (_, sent) in std::mem::take(&mut self.down) {
            if Held::of(sent).is_none() {
                out.push(Key { code: sent, down: false, flags: 0 });
            }
        }
        self.here.clear();
        self.hold(Vec::new(), &mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: u16 = 8;
    const SHIFT: u16 = 56;
    const CTRL: u16 = 59;
    const COMMAND: u16 = 55;
    const OPTION: u16 = 58;
    const RIGHT_OPTION: u16 = 61;
    const LEFT: u16 = 123;
    const UP: u16 = 126;

    #[test]
    fn every_key_has_one_code_on_each_side() {
        let all: Vec<_> = CODES.iter().chain(&ARROWS).collect();
        for (mac, linux) in &all {
            assert_eq!((to_linux(*mac), to_mac(*linux)), (Some(*linux), Some(*mac)));
        }
        assert_eq!((to_mac(46), to_mac(16), to_mac(28)), (Some(C), Some(12), Some(36)));
        assert_eq!(to_linux(63), None, "the Fn key of a Mac");
    }

    /// The codes that go down and up, for keys pressed in order and let go in reverse.
    fn press(way: Way, keys: &[u16]) -> Vec<(u16, bool)> {
        let mut state = Keys { way, ..Keys::default() };
        let mut out: Vec<Key> = keys.iter().flat_map(|key| state.key(*key, true)).collect();
        out.extend(keys.iter().rev().flat_map(|key| state.key(*key, false)));
        assert_eq!((state.flags(), state.down.len()), (0, 0));
        out.iter().map(|key| (key.code, key.down)).collect()
    }

    /// The held keys when `key` goes down.
    fn held(way: Way, keys: &[u16], key: u16) -> Vec<u16> {
        let sent = press(way, keys);
        let at = sent.iter().position(|one| *one == (key, true)).unwrap();
        [SHIFT, CTRL, OPTION, RIGHT_OPTION, COMMAND].into_iter().filter(|code| sent[..at].iter().rev().find(|one| one.0 == *code).is_some_and(|one| one.1)).collect()
    }

    #[test]
    fn control_is_command_in_an_app_of_a_mac() {
        assert_eq!(press(Way::ToMac, &[CTRL, C]), [(COMMAND, true), (C, true), (C, false), (COMMAND, false)]);
        assert_eq!(held(Way::ToMac, &[COMMAND, C], C), [CTRL]);
        // The next tab is Control Tab on both, and Command Tab would leave the app.
        assert_eq!(held(Way::ToMac, &[CTRL, TAB], TAB), [CTRL]);
        assert_eq!(held(Way::ToMac, &[CTRL, LEFT], LEFT), [OPTION]);
        assert_eq!(held(Way::ToMac, &[RIGHT_OPTION, C], C), [RIGHT_OPTION]);
    }

    #[test]
    fn a_terminal_of_a_mac_keeps_control() {
        assert_eq!(held(Way::ToMacTerminal, &[CTRL, C], C), [CTRL]);
        assert_eq!(held(Way::ToMacTerminal, &[CTRL, SHIFT, C], C), [COMMAND]);
    }

    #[test]
    fn command_of_a_mac_is_control_here() {
        // The key comes up at once: a Mac never says that it did while Command is held.
        let mut state = Keys { way: Way::FromMac, ..Keys::default() };
        let sent = |keys: Vec<Key>| keys.iter().map(|key| (key.code, key.down)).collect::<Vec<_>>();
        assert_eq!(sent(state.key(COMMAND, true)), [(CTRL, true)]);
        assert_eq!(sent(state.key(C, true)), [(C, true), (C, false)]);
        assert_eq!(sent(state.key(C, true)), [(C, true), (C, false)], "a held key repeats");
        assert_eq!(sent(state.key(COMMAND, false)), [(CTRL, false)]);

        assert_eq!(held(Way::FromMac, &[CTRL, C], C), [CTRL]);
        assert_eq!(held(Way::FromMac, &[OPTION, LEFT], LEFT), [CTRL]);
        assert_eq!(held(Way::FromMac, &[OPTION, C], C), [OPTION]);
        assert_eq!(held(Way::FromMac, &[SHIFT, COMMAND, LEFT], HOME), [SHIFT]);
        assert_eq!(held(Way::FromMac, &[COMMAND, UP], HOME), [CTRL]);
        assert_eq!(held(Way::FromMacToTerminal, &[COMMAND, C], C), [SHIFT, CTRL]);
        assert_eq!(held(Way::FromMacToTerminal, &[CTRL, C], C), [CTRL]);
    }

    #[test]
    fn the_same_system_gets_the_same_keys() {
        assert_eq!(press(Way::Same, &[CTRL, SHIFT, C]), [(CTRL, true), (SHIFT, true), (C, true), (C, false), (SHIFT, false), (CTRL, false)]);
    }

    #[test]
    fn caps_lock_says_what_it_became() {
        let mut keys = Keys::default();
        let mut press = || {
            let key = keys.press_caps();
            (key.down, key.flags)
        };
        assert_eq!((press(), press()), ((true, CAPS), (false, 0)));
    }

    #[test]
    fn a_window_that_loses_the_keys_lets_all_of_them_go() {
        let mut keys = Keys { way: Way::ToMac, ..Keys::default() };
        keys.key(CTRL, true);
        assert_eq!(keys.flags(), 1 << 20);
        keys.key(C, true);
        let codes: Vec<_> = keys.release().iter().map(|key| (key.code, key.down)).collect();
        assert_eq!(codes, [(C, false), (COMMAND, false)]);
        assert!(keys.key(C, false).is_empty(), "it is up already");
    }
}
