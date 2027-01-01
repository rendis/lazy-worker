//! Meeting detection: which program of a meeting listens to the microphone now, and when to ask the person.
//!
//! A meeting is a known meeting program (or a browser) that has the microphone open. A program that only plays sound,
//! such as a video in a browser, has no input, so it never counts. The rules read the list of audio programs that the
//! platform gives (`platform::AudioProcess`) and know nothing of the system. The clock comes in as an argument, so a
//! test moves time by hand.

use crate::platform::AudioProcess;
use std::collections::BTreeSet;

/// A program that holds meetings.
#[derive(Debug, PartialEq, Eq)]
pub struct KnownApp {
    /// Stored as the program of the meeting.
    pub key: &'static str,
    /// What the person calls it.
    pub name: &'static str,
    /// Its application ids: the bundles of macOS, on Linux the program and the id of its Flatpak, and the program of Windows. A process of the
    /// program has one of them, or one that starts with it and a dot.
    pub apps: &'static [&'static str],
    /// A browser gives all its audio as one, so the whole of it is heard and the question says so.
    pub browser: bool,
    /// Its window may show a screen that someone shares (S7): the program's meeting window has a layout that the
    /// watcher knows. A program whose window is also its chat (Slack, Discord) never counts: a picture of a
    /// chat is not shared content. Teams counts: its call window is told apart from its chat, and its stage is cut
    /// strictly (`screens::rule`).
    pub shares: bool,
    /// The system gives each call of the program ids of its own (`AudioProcess::call_ids`), new for a new call. Only where
    /// it was measured: Zoom takes the same kind of sign for other things, which would cut one call in two.
    pub names_calls: bool,
}

const fn app(key: &'static str, name: &'static str, apps: &'static [&'static str]) -> KnownApp {
    KnownApp { key, name, apps, browser: false, shares: false, names_calls: false }
}

/// A program whose meeting window the watcher of shared screens reads.
const fn meeting_app(key: &'static str, name: &'static str, apps: &'static [&'static str]) -> KnownApp {
    KnownApp { key, name, apps, browser: false, shares: true, names_calls: false }
}

const fn browser(key: &'static str, name: &'static str, apps: &'static [&'static str]) -> KnownApp {
    KnownApp { key, name, apps, browser: true, shares: true, names_calls: false }
}

/// Programs first, then browsers: a call in Zoom while Chrome has a page open names Zoom.
pub static KNOWN: &[KnownApp] = &[
    meeting_app("zoom", "Zoom", &["us.zoom.xos", "zoom", "ZoomWebviewHost", "us.zoom.Zoom", "Zoom"]),
    KnownApp { names_calls: true, ..meeting_app("teams", "Microsoft Teams", &["com.microsoft.teams2", "com.microsoft.teams", "teams-for-linux", "com.github.IsmaelMartinez.teams_for_linux", "ms-teams", "Teams"]) },
    app("webex", "Webex", &["Cisco-Systems.Spark", "com.webex.meetingmanager", "CiscoCollabHost"]),
    app("slack", "Slack", &["com.tinyspeck.slackmacgap", "slack", "com.slack.Slack"]),
    app("discord", "Discord", &["com.hnc.Discord", "Discord", "com.discordapp.Discord"]),
    app("facetime", "FaceTime", &["com.apple.FaceTime"]),
    app("skype", "Skype", &["com.skype.skype", "Skype"]),
    browser("chrome", "Chrome", &["com.google.Chrome", "chrome", "chromium", "org.chromium.Chromium"]),
    browser("safari", "Safari", &["com.apple.Safari", "com.apple.WebKit.GPU"]),
    browser("firefox", "Firefox", &["org.mozilla.firefox", "firefox", "firefox-bin", "firefox-esr"]),
    browser("edge", "Edge", &["com.microsoft.edgemac", "msedge", "com.microsoft.Edge"]),
    browser("brave", "Brave", &["com.brave.Browser", "brave"]),
    browser("arc", "Arc", &["company.thebrowser.Browser", "Arc"]),
    browser("opera", "Opera", &["com.operasoftware.Opera", "opera", "com.opera.Opera"]),
    browser("vivaldi", "Vivaldi", &["com.vivaldi.Vivaldi", "vivaldi-bin"]),
];

pub fn matches(process: &str, id: &str) -> bool {
    process == id || process.strip_prefix(id).is_some_and(|rest| rest.starts_with('.'))
}

impl KnownApp {
    pub fn runs(&self, process: &AudioProcess) -> bool {
        self.apps.iter().any(|id| matches(&process.app, id))
    }

    /// The application ids to capture: every process of the program, helpers included.
    pub fn ids(&self) -> Vec<String> {
        self.apps.iter().map(|id| (*id).to_owned()).collect()
    }
}

/// The programs that were seen in a call (`AudioProcess::call`) since the app started. For them the call is the sign of
/// a meeting, and the microphone no longer is: Teams keeps its microphone open after a call, so the microphone alone
/// would make the next call look like the last one. A program that never says it is in a call (another version, or
/// a platform without the sign) keeps the microphone as its sign.
#[derive(Debug, Default)]
pub struct Calls(std::collections::HashSet<&'static str>);

impl Calls {
    /// Learns the programs that are in a call in this list.
    pub fn learn(&mut self, processes: &[AudioProcess]) {
        for known in KNOWN {
            if processes.iter().any(|process| process.call && known.runs(process)) {
                self.0.insert(known.key);
            }
        }
    }

    pub fn knows(&self, app: &KnownApp) -> bool {
        self.0.contains(app.key)
    }
}

/// Whether the program is in a call now, by the system's sign of a call.
pub fn in_call(processes: &[AudioProcess], app: &KnownApp) -> bool {
    processes.iter().any(|process| process.call && app.runs(process))
}

/// The ids of the calls that the program is in now, for a program that names them.
pub fn call_ids(processes: &[AudioProcess], app: &KnownApp) -> BTreeSet<u64> {
    processes.iter().filter(|process| app.runs(process)).flat_map(|process| process.call_ids.iter().copied()).collect()
}

/// The program that "Grabar" follows when the person presses it with no question asked: the only known program that
/// listens to the microphone, or, when none does, the only one that plays audio. Several programs, or none, give
/// `None`, and the recording takes the audio of the whole device.
pub fn meeting_to_follow(processes: &[AudioProcess]) -> Option<&'static KnownApp> {
    let using = |input: bool| -> Vec<&'static KnownApp> {
        KNOWN.iter().filter(|known| processes.iter().any(|process| known.runs(process) && if input { process.input } else { process.output })).collect()
    };
    match using(true).as_slice() {
        [one] => Some(*one),
        [] => match using(false).as_slice() {
            [one] => Some(*one),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the program still has audio open, in either direction. A program that the person muted may close its
/// microphone and still play the meeting, so only this (and not the input alone) says that the call is over.
pub fn has_audio(processes: &[AudioProcess], app: &KnownApp) -> bool {
    processes.iter().any(|process| (process.input || process.output) && app.runs(process))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(app: &str, input: bool, output: bool) -> AudioProcess {
        AudioProcess { pid: 1, app: app.into(), input, output, call: false, call_ids: Vec::new() }
    }

    fn zoom() -> &'static KnownApp {
        &KNOWN[0]
    }

    #[test]
    fn a_muted_call_that_still_plays_is_not_over_and_a_program_with_no_audio_is() {
        let zoom = zoom();
        assert!(has_audio(&[process("us.zoom.xos", true, false)], zoom));
        assert!(has_audio(&[process("us.zoom.xos", false, true)], zoom), "muted: the microphone closed, the meeting plays");
        assert!(!has_audio(&[process("us.zoom.xos", false, false)], zoom));
        assert!(!has_audio(&[process("com.google.Chrome", true, true)], zoom), "another program's audio is not this call");
        assert!(!has_audio(&[], zoom));
    }

    #[test]
    fn grabar_follows_the_only_program_in_a_call_and_the_whole_device_otherwise() {
        let key = |list: &[AudioProcess]| meeting_to_follow(list).map(|app| app.key);
        assert_eq!(key(&[process("com.microsoft.teams2", true, true), process("com.apple.Music", false, true)]), Some("teams"));
        assert_eq!(key(&[process("com.google.Chrome.helper", true, false)]), Some("chrome"));
        assert_eq!(key(&[process("com.microsoft.teams2", false, true)]), Some("teams"), "no input anywhere: the one that plays");
        assert_eq!(key(&[process("com.microsoft.teams2", true, true), process("com.google.Chrome", false, true)]), Some("teams"), "input wins over output");
        assert_eq!(key(&[process("com.apple.Music", true, true)]), None);
        assert_eq!(key(&[]), None);
        assert_eq!(key(&[process("us.zoom.xos", true, true), process("com.microsoft.teams2", true, true)]), None, "two programs listen");
        assert_eq!(key(&[process("us.zoom.xos", false, true), process("com.microsoft.teams2", false, true)]), None, "two programs play");
    }
}
