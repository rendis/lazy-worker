//! Recorded days, replayed by hand: each second gives the list of programs that the system would give.

use super::*;

const TEAMS: &str = "com.microsoft.teams2";
const ZOOM: &str = "us.zoom.xos";
const CHROME: &str = "com.google.Chrome.helper";

fn process(app: &str, input: bool, output: bool) -> AudioProcess {
    AudioProcess { pid: 1, app: app.into(), input, output, call: false, call_ids: Vec::new() }
}

/// A helper of the program that only holds the sign of its call.
fn call(app: &str, ids: &[u64]) -> AudioProcess {
    AudioProcess { pid: 2, app: format!("{app}.helper"), input: false, output: false, call: true, call_ids: ids.to_vec() }
}

/// A day: a clock that only this test moves, and the book that reads it.
struct Day {
    now: Instant,
    book: Book,
    seen: Calls,
    list: Vec<AudioProcess>,
    turns: Vec<Turn>,
}

impl Day {
    fn new() -> Self {
        Self { now: Instant::now(), book: Book::default(), seen: Calls::default(), list: Vec::new(), turns: Vec::new() }
    }

    /// The list changes, and stays for `seconds`.
    fn list(&mut self, seconds: u64, list: &[AudioProcess]) -> &mut Self {
        self.list = list.to_vec();
        for _ in 0..seconds {
            self.seen.learn(&self.list);
            self.book.look(self.now, &self.list, &self.seen);
            self.turns.extend(self.book.expire(self.now, &self.seen));
            self.now += Duration::from_secs(1);
        }
        self
    }

    fn waiting(&self) -> Option<(&'static str, Key, Option<Key>)> {
        self.book.waiting(self.now).map(|call| (call.app.key, call.key, call.doubt))
    }

    /// The call is recorded, so it is offered no more.
    fn take(&mut self) -> Key {
        let key = self.waiting().expect("a call waits").1;
        self.book.settle(key);
        key
    }
}

fn teams(ids: &[u64]) -> Vec<AudioProcess> {
    // Teams keeps its microphone and its sound open after a call, so both are always here.
    let mut list = vec![process(TEAMS, true, true)];
    if !ids.is_empty() {
        list.push(call(TEAMS, ids));
    }
    list
}

#[test]
fn teams_calls_back_to_back_are_two_calls() {
    // As measured in meeting-transcriber: two ids for each call, and 3 to 9 seconds between one call and the next.
    for gap in [0, 3, 9] {
        let mut day = Day::new();
        day.list(1, &teams(&[10])).list(1800, &teams(&[10, 11]));
        let first = day.take();
        assert_eq!(day.waiting(), None, "the second id of the same call is no call");
        day.list(gap, &teams(&[])).list(5, &teams(&[20, 21]));
        assert!(!day.book.sounds(first), "the first call is over at once");
        let (app, second, doubt) = day.waiting().expect("the next call waits");
        assert_eq!((app, doubt), ("teams", None), "gap {gap}: nothing to ask");
        assert_ne!(first, second);
    }
}

#[test]
fn a_teams_call_that_loses_its_connection_is_the_same_call() {
    // The ids survive a drop of the network, and the audio of the program may close.
    let mut day = Day::new();
    day.list(60, &teams(&[10, 11]));
    let key = day.take();
    day.list(7, &[call(TEAMS, &[10, 11])]).list(60, &teams(&[10, 11]));
    assert!(day.book.sounds(key) && day.waiting().is_none() && day.turns.is_empty());
}

#[test]
fn the_end_of_a_teams_call_is_seen_although_its_microphone_and_window_stay() {
    let mut day = Day::new();
    day.list(60, &teams(&[10, 11]));
    let key = day.take();
    day.book.windows(day.now, key, vec!["Daily".into()]);
    day.list(1, &teams(&[]));
    assert!(!day.book.sounds(key));
    day.list(16, &teams(&[]));
    assert_eq!(day.turns, [Turn::Over { key }]);
}

#[test]
fn a_teams_call_on_hold_goes_on_when_the_other_one_ends() {
    // The ids of both calls are there while one waits.
    let mut day = Day::new();
    day.list(600, &teams(&[10, 11]));
    let daily = day.take();
    day.book.windows(day.now, daily, vec!["Daily".into()]);
    day.book.windows(day.now, daily, vec!["Daily".into(), "Carlos".into()]);
    day.list(3, &teams(&[10, 11, 20]));
    assert_eq!(day.waiting().map(|(_, _, doubt)| doubt), Some(None), "two windows and new ids: another call");
    let carlos = day.take();
    day.list(300, &teams(&[10, 11, 20, 21]));
    assert!(day.book.sounds(daily) && day.book.sounds(carlos) && day.waiting().is_none());
    day.list(2, &teams(&[10, 11]));
    assert!(day.book.sounds(daily) && !day.book.sounds(carlos));
}

#[test]
fn a_teams_call_on_hold_that_lost_its_ids_comes_back_by_its_window() {
    let mut day = Day::new();
    day.list(600, &teams(&[10, 11]));
    let daily = day.take();
    day.book.windows(day.now, daily, vec!["Daily".into()]);
    day.book.windows(day.now, daily, vec!["Daily".into(), "Carlos".into()]);
    day.list(3, &teams(&[20, 21]));
    assert!(day.book.sounds(daily), "its window is still open: it is on hold");
    let carlos = day.take();
    assert_eq!(day.book.windows(day.now, carlos, vec!["Daily".into(), "Carlos".into()]), None);
    day.list(300, &teams(&[20, 21]));
    // The other call ends, and the person takes the first one up again a minute later: Teams gives it new ids.
    day.list(60, &teams(&[]));
    day.list(2, &teams(&[30, 31]));
    let back = day.waiting().expect("a call").1;
    assert_eq!(day.book.windows(day.now, back, vec!["Daily".into()]), Some(Turn::Same { key: back, is: daily }));
    day.list(30, &teams(&[30, 31]));
    assert!(day.book.sounds(daily) && day.waiting().is_none());
}

#[test]
fn new_ids_beside_the_old_ones_with_no_window_to_read_are_asked_about() {
    let mut day = Day::new();
    day.list(600, &teams(&[10, 11]));
    let key = day.take();
    day.list(2, &teams(&[10, 11, 12]));
    let (_, other, doubt) = day.waiting().expect("a question");
    assert_eq!(doubt, Some(key));
    day.book.join(other, key);
    day.list(60, &teams(&[12]));
    assert!(day.book.sounds(key) && day.waiting().is_none(), "the person said it is the same call");
}

#[test]
fn a_zoom_call_that_comes_back_after_a_gap_is_asked_about() {
    let zoom = |on: bool| if on { vec![process(ZOOM, true, true), call(ZOOM, &[1])] } else { vec![] };
    let mut day = Day::new();
    day.list(600, &zoom(true));
    let key = day.take();
    // A blink is no question.
    day.list(2, &zoom(false)).list(30, &zoom(true));
    assert!(day.book.sounds(key) && day.waiting().is_none());
    day.list(8, &zoom(false)).list(2, &zoom(true));
    let (_, _, doubt) = day.waiting().expect("a question");
    assert_eq!(doubt, Some(key));
    // The first call stands until the answer, however long it takes.
    day.list(40, &zoom(true));
    assert_eq!(day.turns, []);
    // A gap longer than the grace leaves nothing to ask: the call was over.
    let mut day = Day::new();
    day.list(600, &zoom(true));
    let key = day.take();
    day.list(20, &zoom(false)).list(2, &zoom(true));
    assert_eq!(day.turns, [Turn::Over { key }]);
    assert_eq!(day.waiting().map(|(app, _, doubt)| (app, doubt)), Some(("zoom", None)));
}

#[test]
fn a_call_in_another_program_is_another_call_and_the_first_one_waits() {
    let mut day = Day::new();
    day.list(60, &teams(&[10, 11]));
    let daily = day.take();
    let mut both = teams(&[10, 11]);
    both.extend([process(ZOOM, true, true), call(ZOOM, &[1])]);
    day.list(2, &both);
    assert_eq!(day.waiting().map(|(app, _, doubt)| (app, doubt)), Some(("zoom", None)));
    let zoom = day.take();
    day.list(60, &both).list(2, &teams(&[10, 11]));
    assert!(day.book.sounds(daily) && !day.book.sounds(zoom));
}

#[test]
fn a_voice_note_in_a_browser_during_a_call_asks_nothing() {
    let mut day = Day::new();
    day.list(60, &teams(&[10, 11]));
    let daily = day.take();
    let mut note = teams(&[10, 11]);
    note.push(process(CHROME, true, false));
    day.list(8, &note);
    assert_eq!(day.waiting(), None, "a microphone that opens for a moment");
    day.list(5, &note);
    assert_eq!(day.waiting().map(|(app, _, doubt)| (app, doubt)), Some(("chrome", Some(daily))), "one that stays may be a meeting");
}

#[test]
fn a_meet_room_is_told_by_its_page() {
    let meet = [process(CHROME, true, true)];
    let mut day = Day::new();
    day.list(60, &meet);
    let first = day.take();
    let see = |day: &mut Day, current: Key, room: &str| day.book.windows(day.now, current, vec![room.to_owned()]);
    see(&mut day, first, "abc-defg-hij");
    day.list(60, &meet);
    // Another room: another call, and the first one waits for its grace.
    see(&mut day, first, "xyz-uvwx-rst");
    assert!(!day.book.sounds(first));
    let second = day.take();
    assert_ne!(first, second);
    see(&mut day, second, "abc-defg-hij");
    assert!(day.book.sounds(first) && !day.book.sounds(second), "back in the first room");
}

#[test]
fn a_call_known_only_by_its_audio_outlives_a_muted_microphone() {
    let mut day = Day::new();
    day.list(60, &[process(CHROME, true, true)]);
    let key = day.take();
    day.list(120, &[process(CHROME, false, true)]).list(20, &[]);
    assert_eq!(day.turns, []);
    day.list(12, &[]);
    assert_eq!(day.turns, [Turn::Over { key }]);
}

#[test]
fn what_is_no_meeting_is_never_offered() {
    let mut day = Day::new();
    // A video plays and has no microphone; a near name is another program; a call of a program that holds no meetings.
    day.list(30, &[process(CHROME, false, true), process(ZOOM, false, true)]);
    day.list(30, &[process("com.apple.Music", true, true), process("com.google.ChromeRemoteDesktop", true, false), call("com.spotify.client", &[5])]);
    assert_eq!(day.waiting(), None);
}

#[test]
fn a_no_stays_a_no_until_the_call_ends_and_programs_come_before_browsers() {
    let mut day = Day::new();
    day.list(20, &[process(CHROME, true, false), process(ZOOM, true, true)]);
    assert_eq!(day.waiting().map(|call| call.0), Some("zoom"));
    let zoom = day.take();
    day.list(600, &[process(ZOOM, true, true)]);
    assert_eq!(day.waiting(), None);
    day.list(35, &[]).list(2, &[process(ZOOM, true, true)]);
    assert!(day.waiting().is_some_and(|(app, key, _)| app == "zoom" && key != zoom));
    day.book.settle(day.waiting().unwrap().1);
    day.book.forget_answers();
    assert!(day.waiting().is_some(), "detection turned off and on again");
}
