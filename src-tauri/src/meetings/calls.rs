//! Which call is which. A device can hold several calls: one ends and the next begins seconds later, or one waits on
//! hold while another is answered. `Book` reads the list of audio programs (`platform::AudioProcess`) and the names of
//! the call windows, and says when a call begins, when it is over, and when one that waited is the one that sounds again.
//!
//! Teams takes new power assertions for each call and keeps them for the whole of it, so their ids name the call. That
//! rule, and the time after which a call that lost them is over, are the ones that meeting-transcriber measured
//! (github.com/pasrom/meeting-transcriber, MIT, `docs/architecture/detection.md`, "Back-to-back calls"). The other programs
//! have no such id: a call that comes back after a gap may be the same one, so the book says it is not sure and the person
//! answers. Nothing here knows the system or keeps a name after its call: the clock and the lists come in as arguments,
//! so a test replays a recorded day by hand.

use super::detect::{self, Calls, KnownApp, KNOWN};
use crate::platform::AudioProcess;
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

/// Teams takes the assertions of one call a moment apart: an id that comes this soon after a call began is part of it.
const SETTLE: Duration = Duration::from_secs(10);
/// A shorter silence of a program is a change of device or of connection, not another call.
const BLIP: Duration = Duration::from_secs(3);
/// A call whose program says when it is in one is over this long after the sign went (meeting-transcriber's grace).
pub const CALL_GRACE: Duration = Duration::from_secs(15);
/// A call known only by its audio is over after this long without any.
pub const AUDIO_GRACE: Duration = Duration::from_secs(30);
/// A call that was seen on hold waits this long for its turn once the other one is over: the person takes it up by hand.
const HOLD_GRACE: Duration = Duration::from_secs(120);

/// The number of a call in the book, for as long as the app runs.
pub type Key = u64;

#[derive(Debug)]
struct Track {
    key: Key,
    app: &'static KnownApp,
    /// The ids that the system gave the call, for a program that names its calls (`KnownApp::names_calls`).
    ids: BTreeSet<u64>,
    /// What its window says (the meeting's name, or the room of a page). It lives as long as the call.
    window: Option<String>,
    began: Instant,
    /// Since when nothing of the call is there.
    gone: Option<Instant>,
    /// Only its window told that it is there, beside the ids of another call: it is on hold.
    on_hold: bool,
    /// It may be this other call going on, or no call at all beside it: the person says.
    doubt: Option<Key>,
    /// The person does not want it recorded, or its recording ended before it did: never offered again.
    settled: bool,
}

/// A call that nobody recorded or refused yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub key: Key,
    pub app: &'static KnownApp,
    /// It may be this other call going on: the person says.
    pub doubt: Option<Key>,
}

/// What became of a call.
#[derive(Debug, PartialEq, Eq)]
pub enum Turn {
    /// `key` turned out to be `is`, an earlier call that came back. `key` is no more.
    Same { key: Key, is: Key },
    Over { key: Key },
}

#[derive(Debug, Default)]
pub struct Book {
    tracks: Vec<Track>,
    last: Key,
    /// The names of the call windows of a program, while something reads them.
    windows: Option<(&'static str, Vec<String>)>,
}

impl Book {
    /// Reads the programs that have audio, or a call, now. `seen` are the programs that say when they are in a call.
    pub fn look(&mut self, now: Instant, processes: &[AudioProcess], seen: &Calls) {
        for app in KNOWN {
            let ids = detect::call_ids(processes, app);
            if app.names_calls && (!ids.is_empty() || self.of(app).any(|track| !track.ids.is_empty())) {
                self.named(now, app, &ids);
            } else {
                self.unnamed(now, app, processes, seen);
            }
        }
    }

    /// A program whose calls have ids.
    fn named(&mut self, now: Instant, app: &'static KnownApp, ids: &BTreeSet<u64>) {
        let known: BTreeSet<u64> = self.of(app).flat_map(|track| track.ids.iter().copied()).collect();
        let fresh: BTreeSet<u64> = ids.difference(&known).copied().collect();
        let windows = self.windows_of(app).to_vec();
        for track in self.tracks.iter_mut().filter(|track| track.app == app) {
            let heard = !track.ids.is_disjoint(ids);
            // A window may stay open after its call. It only tells of a call on hold, and that takes another call.
            let holds = !heard && !ids.is_empty() && track.window.as_ref().is_some_and(|name| windows.contains(name));
            track.on_hold = holds || (track.on_hold && !heard);
            track.gone = if heard || holds { None } else { track.gone.or(Some(now)) };
        }
        if fresh.is_empty() {
            return;
        }
        // A recording that began before the program said it was in a call: this is its call.
        if let Some(track) = self.tracks.iter_mut().filter(|track| track.app == app && track.ids.is_empty()).max_by_key(|track| track.key) {
            track.ids = fresh;
            track.gone = None;
            return;
        }
        let going = self.tracks.iter_mut().filter(|track| track.app == app && !track.ids.is_disjoint(ids)).max_by_key(|track| track.began);
        match going {
            Some(track) if now.duration_since(track.began) < SETTLE => track.ids.extend(fresh),
            going => {
                // Every id of the last call went and new ones came: another call. New ids beside the old ones are another call
                // too when two call windows are open; without them the system never told us so, and the person is asked.
                let doubt = going.map(|track| track.key).filter(|_| windows.len() < 2);
                self.begin(now, app, fresh, doubt);
            }
        }
    }

    /// A program that only says that it is in a call, or that only uses the microphone.
    fn unnamed(&mut self, now: Instant, app: &'static KnownApp, processes: &[AudioProcess], seen: &Calls) {
        let calling = detect::in_call(processes, app);
        let begins = calling || (!seen.knows(app) && processes.iter().any(|process| process.input && app.runs(process)));
        // A person who is muted may close the microphone of the program, so a call goes on while there is any audio. A program
        // that says when it is in a call is out of it when it stops saying so: its microphone may stay open after it.
        let goes_on = calling || (!seen.knows(app) && detect::has_audio(processes, app));
        let last = self.tracks.iter_mut().filter(|track| track.app == app).max_by_key(|track| (track.gone.is_none(), track.key));
        let Some(track) = last else {
            if begins {
                // The microphone alone may be a voice note or a page: beside another call that is no proof of a second one.
                let beside = self.tracks.iter().find(|track| track.gone.is_none()).map(|track| track.key);
                self.begin(now, app, BTreeSet::new(), beside.filter(|_| !calling));
            }
            return;
        };
        match track.gone {
            _ if !goes_on => track.gone = track.gone.or(Some(now)),
            Some(since) if now.duration_since(since) >= BLIP && begins => {
                let after = track.key;
                self.begin(now, app, BTreeSet::new(), Some(after));
            }
            // It only plays after a gap: the call has not come back yet.
            Some(since) if now.duration_since(since) >= BLIP => {}
            _ => track.gone = None,
        }
    }

    fn begin(&mut self, now: Instant, app: &'static KnownApp, ids: BTreeSet<u64>, doubt: Option<Key>) {
        self.last += 1;
        self.tracks.push(Track { key: self.last, app, ids, window: None, began: now, gone: None, on_hold: false, doubt, settled: false });
    }

    /// The names of the call windows of the program of `current`, the call that is heard now.
    pub fn windows(&mut self, now: Instant, current: Key, names: Vec<String>) -> Option<Turn> {
        let app = self.track(current)?.app;
        self.windows = Some((app.key, names.clone()));
        let taken: Vec<&String> = self.of(app).filter(|track| track.key != current).filter_map(|track| track.window.as_ref()).collect();
        let free: Vec<&String> = names.iter().filter(|name| !taken.contains(name)).collect();
        let own = self.track(current).and_then(|track| track.window.clone());
        match (own, names.as_slice(), free.as_slice()) {
            (Some(own), all, _) if all.contains(&own) => {}
            // A window that already belongs to a call that waited: this is that call, back with new ids.
            (None, [only], []) => {
                let known = self.of(app).find(|track| track.key != current && track.window.as_ref() == Some(only)).map(|track| track.key);
                if let Some(is) = known {
                    self.join(current, is);
                    return Some(Turn::Same { key: current, is });
                }
            }
            (None, _, [only]) => {
                let name = (*only).clone();
                self.set_window(current, name);
            }
            // The room of a browser changed. Its page is the only name that a browser's call has.
            (Some(_), [only], _) if app.browser => {
                let known = self.of(app).find(|track| track.key != current && track.window.as_ref() == Some(only)).map(|track| track.key);
                if let Some(track) = self.track_mut(current) {
                    track.gone = Some(now);
                }
                match known {
                    Some(key) => {
                        if let Some(track) = self.track_mut(key) {
                            track.gone = None;
                        }
                    }
                    None => {
                        let name = only.clone();
                        self.begin(now, app, BTreeSet::new(), None);
                        self.set_window(self.last, name);
                    }
                }
            }
            // The program gave the window of the same call another name.
            (Some(_), _, [only]) => {
                let name = (*only).clone();
                self.set_window(current, name);
            }
            _ => {}
        }
        None
    }

    /// Nothing reads the windows now, so what they said is old.
    pub fn unread(&mut self) {
        self.windows = None;
    }

    /// `key` is the call `is` going on, or no call to record when another program holds it.
    pub fn join(&mut self, key: Key, is: Key) {
        if self.track(key).map(|track| track.app) != self.track(is).map(|track| track.app) {
            return self.settle(key);
        }
        let Some(at) = self.tracks.iter().position(|track| track.key == key) else { return };
        let gone = self.tracks.remove(at);
        if let Some(track) = self.track_mut(is) {
            track.ids.extend(gone.ids);
            track.gone = gone.gone;
        }
    }

    /// The calls whose time is over, which leave the book.
    pub fn expire(&mut self, now: Instant, seen: &Calls) -> Vec<Turn> {
        // A call that the person is being asked about stands until the answer.
        let asked: Vec<Key> = self.tracks.iter().filter(|track| track.gone.is_none() && !track.settled).filter_map(|track| track.doubt).collect();
        let over = |track: &Track| {
            let grace = if track.on_hold { HOLD_GRACE } else if track.app.names_calls || seen.knows(track.app) { CALL_GRACE } else { AUDIO_GRACE };
            !asked.contains(&track.key) && track.gone.is_some_and(|since| now.duration_since(since) >= grace)
        };
        let turns = self.tracks.iter().filter(|track| over(track)).map(|track| Turn::Over { key: track.key }).collect();
        self.tracks.retain(|track| !over(track));
        turns
    }

    /// The call to offer: the newest of the first program in `KNOWN`'s order that has one.
    pub fn waiting(&self, now: Instant) -> Option<Waiting> {
        let open = |track: &&Track| {
            // The microphone of a program beside a call may be a voice note: only one that stays open is worth a question.
            let brief = track.doubt.and_then(|other| self.track(other)).is_some_and(|other| other.app != track.app) && now.duration_since(track.began) < SETTLE;
            !track.settled && track.gone.is_none() && !brief
        };
        KNOWN.iter().find_map(|app| self.of(app).filter(open).max_by_key(|track| track.key)).map(|track| {
            // The call that it was mistaken for is over: nothing is left to doubt.
            Waiting { key: track.key, app: track.app, doubt: track.doubt.filter(|other| self.track(*other).is_some()) }
        })
    }

    /// The call of a program that goes on now.
    fn of_program(&self, app: &KnownApp) -> Option<Key> {
        self.of(app).filter(|track| track.gone.is_none()).max_by_key(|track| track.key).map(|track| track.key)
    }

    /// The call that a recording started by the person follows: the one of its program, begun here when none was seen yet.
    pub fn follow(&mut self, now: Instant, app: &'static KnownApp) -> Key {
        let key = self.of_program(app).unwrap_or_else(|| {
            self.begin(now, app, BTreeSet::new(), None);
            self.last
        });
        self.settle(key);
        key
    }

    /// Never offers this call (again).
    pub fn settle(&mut self, key: Key) {
        if let Some(track) = self.track_mut(key) {
            track.settled = true;
        }
    }

    /// Detection was turned off: what the person refused is asked about again when it comes back on.
    pub fn forget_answers(&mut self) {
        self.tracks.iter_mut().for_each(|track| track.settled = false);
    }

    /// Whether the call is there now. A call that left the book is not.
    pub fn sounds(&self, key: Key) -> bool {
        self.track(key).is_some_and(|track| track.gone.is_none())
    }

    /// How long nothing of the call has been there.
    pub fn quiet_for(&self, key: Key, now: Instant) -> Option<Duration> {
        self.track(key)?.gone.map(|since| now.duration_since(since))
    }

    fn of<'a>(&'a self, app: &'a KnownApp) -> impl Iterator<Item = &'a Track> + 'a {
        self.tracks.iter().filter(move |track| track.app == app)
    }

    fn track(&self, key: Key) -> Option<&Track> {
        self.tracks.iter().find(|track| track.key == key)
    }

    fn track_mut(&mut self, key: Key) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|track| track.key == key)
    }

    fn set_window(&mut self, key: Key, name: String) {
        if let Some(track) = self.track_mut(key) {
            track.window = Some(name);
        }
    }

    fn windows_of(&self, app: &KnownApp) -> &[String] {
        self.windows.as_ref().filter(|(key, _)| *key == app.key).map_or(&[], |(_, names)| names)
    }
}

#[cfg(test)]
mod tests;
#[cfg(all(test, target_os = "macos"))]
mod real_tests;
