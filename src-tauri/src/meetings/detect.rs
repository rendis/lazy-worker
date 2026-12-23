//! Meeting detection: which program of a meeting listens to the microphone now, and when to ask the person.
//!
//! A meeting is a known meeting program (or a browser) that has the microphone open. A program that only plays sound,
//! such as a video in a browser, has no input, so it never counts. The rules read the list of audio programs that the
//! platform gives (`platform::AudioProcess`) and know nothing of the system. The clock comes in as an argument, so a
//! test moves time by hand.

use crate::platform::AudioProcess;
use std::time::{Duration, Instant};

/// How long the question stays before it counts as "Ahora no".
pub const PROMPT: Duration = Duration::from_secs(20);

/// A program that holds meetings.
#[derive(Debug, PartialEq, Eq)]
pub struct KnownApp {
    /// Stored as the program of the meeting.
    pub key: &'static str,
    /// What the person calls it.
    pub name: &'static str,
    /// Its application ids: the bundles of macOS, and on Linux the program and the id of its Flatpak. A process of the
    /// program has one of them, or one that starts with it and a dot.
    pub apps: &'static [&'static str],
    /// A browser gives all its audio as one, so the whole of it is heard and the question says so.
    pub browser: bool,
    /// Its window may show a screen that someone shares (S7): the program's meeting window has a layout that the
    /// watcher knows. A program whose window is also its chat (Slack, Discord) never counts: a picture of a
    /// chat is not shared content. Teams counts: its call window is told apart from its chat, and its stage is cut
    /// strictly (`screens::rule`).
    pub shares: bool,
}

const fn app(key: &'static str, name: &'static str, apps: &'static [&'static str]) -> KnownApp {
    KnownApp { key, name, apps, browser: false, shares: false }
}

/// A program whose meeting window the watcher of shared screens reads.
const fn meeting_app(key: &'static str, name: &'static str, apps: &'static [&'static str]) -> KnownApp {
    KnownApp { key, name, apps, browser: false, shares: true }
}

const fn browser(key: &'static str, name: &'static str, apps: &'static [&'static str]) -> KnownApp {
    KnownApp { key, name, apps, browser: true, shares: true }
}

/// Programs first, then browsers: a call in Zoom while Chrome has a page open names Zoom.
pub static KNOWN: &[KnownApp] = &[
    meeting_app("zoom", "Zoom", &["us.zoom.xos", "zoom", "ZoomWebviewHost", "us.zoom.Zoom"]),
    meeting_app("teams", "Microsoft Teams", &["com.microsoft.teams2", "com.microsoft.teams", "teams-for-linux", "com.github.IsmaelMartinez.teams_for_linux"]),
    app("webex", "Webex", &["Cisco-Systems.Spark", "com.webex.meetingmanager", "CiscoCollabHost"]),
    app("slack", "Slack", &["com.tinyspeck.slackmacgap", "slack", "com.slack.Slack"]),
    app("discord", "Discord", &["com.hnc.Discord", "Discord", "com.discordapp.Discord"]),
    app("facetime", "FaceTime", &["com.apple.FaceTime"]),
    app("skype", "Skype", &["com.skype.skype"]),
    browser("chrome", "Chrome", &["com.google.Chrome", "chrome", "chromium", "org.chromium.Chromium"]),
    browser("safari", "Safari", &["com.apple.Safari", "com.apple.WebKit.GPU"]),
    browser("firefox", "Firefox", &["org.mozilla.firefox", "firefox", "firefox-bin", "firefox-esr"]),
    browser("edge", "Edge", &["com.microsoft.edgemac", "msedge", "com.microsoft.Edge"]),
    browser("brave", "Brave", &["com.brave.Browser", "brave"]),
    browser("arc", "Arc", &["company.thebrowser.Browser"]),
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

/// The known program in a meeting now: one in a call, or one that listens to the microphone and was never seen in a call.
pub fn meeting_in(processes: &[AudioProcess], calls: &Calls) -> Option<&'static KnownApp> {
    KNOWN.iter().find(|known| processes.iter().any(|process| known.runs(process) && (process.call || (process.input && !calls.knows(known)))))
}

/// Whether the program is in a call now, by the system's sign of a call.
pub fn in_call(processes: &[AudioProcess], app: &KnownApp) -> bool {
    processes.iter().any(|process| process.call && app.runs(process))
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

/// What the caller does after it showed the detector a new list.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Ask the person.
    Ask(&'static KnownApp),
    /// The setting says to record without asking.
    Record(&'static KnownApp),
    /// Take the question away: it timed out or the program stopped listening.
    Withdraw,
}

#[derive(Debug, PartialEq, Eq)]
enum State {
    Idle,
    Asked { app: &'static KnownApp, since: Instant },
    /// The person said no, or the question timed out. It stays quiet until the program stops listening.
    Declined(&'static KnownApp),
    Recording,
}

#[derive(Debug)]
pub struct Detector {
    state: State,
}

impl Default for Detector {
    fn default() -> Self {
        Self { state: State::Idle }
    }
}

impl Detector {
    /// Shows the detector what listens now. `auto` is the setting "Grabar automáticamente", and `recording` says
    /// whether a recording runs (from the button, the menu, or a past answer), which never gets a question.
    pub fn observe(&mut self, now: Instant, found: Option<&'static KnownApp>, auto: bool, recording: bool) -> Option<Step> {
        if recording {
            let withdraw = matches!(self.state, State::Asked { .. });
            self.state = State::Recording;
            return withdraw.then_some(Step::Withdraw);
        }
        match (&self.state, found) {
            // A recording ended. A program that still listens is the same call: no new question.
            (State::Recording, found) => {
                self.state = found.map_or(State::Idle, State::Declined);
                None
            }
            (State::Idle, Some(app)) if auto => {
                self.state = State::Recording;
                Some(Step::Record(app))
            }
            (State::Idle, Some(app)) => {
                self.state = State::Asked { app, since: now };
                Some(Step::Ask(app))
            }
            (State::Asked { app, .. }, found) if found != Some(*app) => {
                self.state = State::Idle;
                Some(Step::Withdraw)
            }
            (State::Asked { app, since }, _) if now.duration_since(*since) >= PROMPT => {
                self.state = State::Declined(app);
                Some(Step::Withdraw)
            }
            (State::Declined(app), found) if found != Some(*app) => {
                self.state = State::Idle;
                None
            }
            _ => None,
        }
    }

    /// The question runs out of time between two lists too. True when it did.
    pub fn expire(&mut self, now: Instant) -> bool {
        match self.state {
            State::Asked { app, since } if now.duration_since(since) >= PROMPT => {
                self.state = State::Declined(app);
                true
            }
            _ => false,
        }
    }

    /// The answer of the person. The program to record when it is "Grabar" and a question waits.
    pub fn answer(&mut self, record: bool) -> Option<&'static KnownApp> {
        let State::Asked { app, .. } = self.state else { return None };
        self.state = if record { State::Recording } else { State::Declined(app) };
        record.then_some(app)
    }

    /// The program that the question names now.
    #[cfg(test)]
    pub fn asking(&self) -> Option<&'static KnownApp> {
        match self.state {
            State::Asked { app, .. } => Some(app),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(app: &str, input: bool, output: bool) -> AudioProcess {
        AudioProcess { pid: 1, app: app.into(), input, output, call: false }
    }

    fn calling(app: &str) -> AudioProcess {
        AudioProcess { pid: 2, app: app.into(), input: false, output: false, call: true }
    }

    #[test]
    fn the_next_teams_call_is_asked_about_although_the_microphone_stayed_open() {
        let mut calls = Calls::default();
        let mut detector = Detector::default();
        let now = Instant::now();
        let see = |list: &[AudioProcess], calls: &mut Calls, detector: &mut Detector| {
            calls.learn(list);
            detector.observe(now, meeting_in(list, calls), false, false)
        };
        let call = [process("com.microsoft.teams2", true, true), calling("com.microsoft.teams2.helper")];
        assert_eq!(see(&call, &mut calls, &mut detector), Some(Step::Ask(&KNOWN[1])));
        assert_eq!(detector.answer(false), None);
        // The call ends; Teams keeps its microphone. The "no" was for that call only.
        assert_eq!(see(&[process("com.microsoft.teams2", true, true)], &mut calls, &mut detector), None);
        assert_eq!(see(&call, &mut calls, &mut detector), Some(Step::Ask(&KNOWN[1])), "a new call, a new question");
    }

    #[test]
    fn a_program_seen_in_a_call_is_a_meeting_only_while_the_call_lasts() {
        let mut calls = Calls::default();
        // Before Teams ever says it is in a call, its open microphone is the sign, as before.
        assert_eq!(meeting_in(&[process("com.microsoft.teams2", true, false)], &calls).map(|app| app.key), Some("teams"));
        // In a call: a helper of Teams holds it, with no audio of its own.
        let call = [process("com.microsoft.teams2", true, true), calling("com.microsoft.teams2.helper")];
        calls.learn(&call);
        assert_eq!(meeting_in(&call, &calls).map(|app| app.key), Some("teams"));
        assert!(in_call(&call, &KNOWN[1]));
        // The call ended and Teams keeps its microphone: no meeting, so the next call is asked about.
        let after = [process("com.microsoft.teams2", true, true)];
        assert_eq!(meeting_in(&after, &calls), None);
        assert!(!in_call(&after, &KNOWN[1]));
        // Zoom was never seen in a call: its microphone still counts.
        assert_eq!(meeting_in(&[process("us.zoom.xos", true, false)], &calls), Some(zoom()));
        assert_eq!(meeting_in(&[calling("com.spotify.client")], &calls), None, "only a known program's call counts");
    }

    fn zoom() -> &'static KnownApp {
        &KNOWN[0]
    }

    fn chrome() -> &'static KnownApp {
        KNOWN.iter().find(|known| known.key == "chrome").unwrap()
    }

    #[test]
    fn a_known_program_with_the_microphone_open_is_a_meeting() {
        assert_eq!(meeting_in(&[process("us.zoom.xos", true, true)], &Calls::default()), Some(zoom()));
        assert_eq!(meeting_in(&[process("com.microsoft.teams2", true, false)], &Calls::default()).map(|app| app.key), Some("teams"));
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
    fn a_video_that_only_plays_sound_is_never_a_meeting() {
        // YouTube in Chrome plays: output, no input.
        assert_eq!(meeting_in(&[process("com.google.Chrome", false, true), process("com.google.Chrome.helper", false, true)], &Calls::default()), None);
        assert_eq!(meeting_in(&[process("us.zoom.xos", false, true)], &Calls::default()), None);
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

    #[test]
    fn programs_that_are_not_meeting_programs_are_ignored() {
        let others = [process("com.apple.Music", true, true), process("com.rendis.lazyworker", true, false), process("com.apple.dictation", true, false)];
        assert_eq!(meeting_in(&others, &Calls::default()), None);
        // A near name is not the program: `com.google.Chrome` must not match `com.google.ChromeRemoteDesktop`.
        assert_eq!(meeting_in(&[process("com.google.ChromeRemoteDesktop", true, false)], &Calls::default()), None);
    }

    #[test]
    fn a_helper_process_of_a_browser_counts_as_the_browser_and_says_so() {
        let found = meeting_in(&[process("com.google.Chrome.helper.Renderer", true, false)], &Calls::default()).unwrap();
        assert_eq!(found, chrome());
        assert!(found.browser && !zoom().browser);
    }

    #[test]
    fn a_program_wins_over_a_browser_that_also_listens() {
        let both = [process("com.google.Chrome", true, false), process("us.zoom.xos", true, true)];
        assert_eq!(meeting_in(&both, &Calls::default()), Some(zoom()));
    }

    #[test]
    fn the_person_is_asked_once_and_a_no_stays_a_no_until_the_call_ends() {
        let start = Instant::now();
        let mut detector = Detector::default();
        assert_eq!(detector.observe(start, Some(zoom()), false, false), Some(Step::Ask(zoom())));
        assert_eq!(detector.asking(), Some(zoom()));
        // The same call does not ask again.
        assert_eq!(detector.observe(start + Duration::from_secs(1), Some(zoom()), false, false), None);
        assert_eq!(detector.answer(false), None);
        assert_eq!(detector.asking(), None);
        assert_eq!(detector.observe(start + Duration::from_secs(60), Some(zoom()), false, false), None);
        // The call ends, and the next call asks again.
        assert_eq!(detector.observe(start + Duration::from_secs(70), None, false, false), None);
        assert_eq!(detector.observe(start + Duration::from_secs(80), Some(zoom()), false, false), Some(Step::Ask(zoom())));
    }

    #[test]
    fn a_question_nobody_answers_closes_after_twenty_seconds_as_no() {
        let start = Instant::now();
        let mut detector = Detector::default();
        detector.observe(start, Some(zoom()), false, false);
        assert!(!detector.expire(start + Duration::from_secs(19)));
        assert!(detector.expire(start + Duration::from_secs(20)));
        assert_eq!(detector.answer(true), None, "a late Grabar records nothing");
        assert_eq!(detector.observe(start + Duration::from_secs(21), Some(zoom()), false, false), None);

        // The list can also be the one that finds the question late.
        let mut other = Detector::default();
        other.observe(start, Some(zoom()), false, false);
        assert_eq!(other.observe(start + PROMPT, Some(zoom()), false, false), Some(Step::Withdraw));
        assert_eq!(other.asking(), None);
    }

    #[test]
    fn grabar_starts_and_a_call_that_ends_withdraws_the_question() {
        let start = Instant::now();
        let mut detector = Detector::default();
        detector.observe(start, Some(chrome()), false, false);
        assert_eq!(detector.answer(true), Some(chrome()));
        assert_eq!(detector.observe(start, Some(chrome()), false, true), None);

        let mut gone = Detector::default();
        gone.observe(start, Some(zoom()), false, false);
        assert_eq!(gone.observe(start + Duration::from_secs(2), None, false, false), Some(Step::Withdraw));
    }

    #[test]
    fn with_grabar_automaticamente_the_detector_records_without_asking() {
        let start = Instant::now();
        let mut detector = Detector::default();
        assert_eq!(detector.observe(start, Some(zoom()), true, false), Some(Step::Record(zoom())));
        // While it records, nothing asks.
        assert_eq!(detector.observe(start, Some(zoom()), true, true), None);
        // After it stops, the same call does not start another recording.
        assert_eq!(detector.observe(start + Duration::from_secs(5), Some(zoom()), true, false), None);
        assert_eq!(detector.observe(start + Duration::from_secs(6), Some(zoom()), true, false), None);
        // A new call does.
        detector.observe(start + Duration::from_secs(7), None, true, false);
        assert_eq!(detector.observe(start + Duration::from_secs(8), Some(zoom()), true, false), Some(Step::Record(zoom())));
    }

    #[test]
    fn a_recording_that_the_person_started_withdraws_a_question_and_stops_new_ones() {
        let start = Instant::now();
        let mut detector = Detector::default();
        detector.observe(start, Some(zoom()), false, false);
        assert_eq!(detector.observe(start, Some(zoom()), false, true), Some(Step::Withdraw));
        assert_eq!(detector.observe(start, Some(zoom()), false, true), None);
    }
}
