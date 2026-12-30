//! The applications of devices that open in a window here by themselves: the ones that startup Quick start marks
//! (`mirror-quick.json`), the windows that were open when the app ended (`mirror-open.json`), and the rule that opens
//! each one once.
//!
//! A mark is a device that this Mac controls and the bundle id of one of its applications. The person here sets it
//! (`SetAppMirrorQuickStart`, Local-only). Forgetting a device drops its marks.

use super::{check_private_file, identity::DeviceId, read_small, write_atomic};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// The most marks that are kept.
pub const MAX_MARKS: usize = 32;
/// What a mark past the bound answers.
pub const FULL: &str = "appMirrorQuickFull";
/// What one more mark of a device that already has as many as it shows at once answers.
pub const DEVICE_FULL: &str = "appMirrorQuickDeviceFull";
use crate::remote::server::MAX_MIRRORS_PER_PEER;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mark {
    pub id: String,
    pub bundle_id: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    marks: Vec<Mark>,
}

pub struct Marks {
    path: PathBuf,
    data: Mutex<Data>,
}

impl Marks {
    /// Reads the file. A missing file is no marks.
    pub fn open(path: PathBuf) -> Result<Self, &'static str> {
        let data = match read_small(&path)? {
            None => Data::default(),
            Some(text) => {
                check_private_file(&path)?;
                let data: Data = serde_json::from_str(&text).map_err(|_| "remoteFileInvalid")?;
                // A file that was edited by hand never gets past the bounds or the names.
                if data.marks.len() > MAX_MARKS || data.marks.iter().any(|mark| !valid(&mark.id, &mark.bundle_id)) {
                    return Err("remoteFileInvalid");
                }
                data
            }
        };
        Ok(Self { path, data: Mutex::new(data) })
    }

    fn lock(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Every check of an edit runs here, under the lock, so two changes at once never pass a bound together.
    fn change(&self, edit: impl FnOnce(&mut Vec<Mark>) -> Result<(), &'static str>) -> Result<(), &'static str> {
        let mut data = self.lock();
        let mut next = data.marks.clone();
        edit(&mut next)?;
        if next == data.marks {
            return Ok(());
        }
        let bytes = serde_json::to_vec_pretty(&Data { marks: next.clone() }).map_err(crate::journal::because("remoteIo"))?;
        write_atomic(&self.path, &bytes)?;
        data.marks = next;
        Ok(())
    }

    pub fn list(&self) -> Vec<Mark> {
        self.lock().marks.clone()
    }

    /// Marks or unmarks one application. `controlled` says whether the device is one that this Mac controls now.
    /// Unmarking needs neither a current device nor room.
    pub fn set(&self, id: &str, bundle_id: &str, on: bool, controlled: impl Fn(&str) -> bool) -> Result<(), &'static str> {
        if !valid(id, bundle_id) {
            return Err("badRequest");
        }
        if !on {
            return self.change(|marks| {
                marks.retain(|mark| !(mark.id == id && mark.bundle_id == bundle_id));
                Ok(())
            });
        }
        if !controlled(id) {
            return Err("notPaired");
        }
        self.change(|marks| {
            if marks.iter().any(|mark| mark.id == id && mark.bundle_id == bundle_id) {
                return Ok(());
            }
            if marks.len() >= MAX_MARKS {
                return Err(FULL);
            }
            // A device shows this many at once, so one more mark of it could never open.
            if marks.iter().filter(|mark| mark.id == id).count() >= MAX_MIRRORS_PER_PEER {
                return Err(DEVICE_FULL);
            }
            marks.push(Mark { id: id.to_owned(), bundle_id: bundle_id.to_owned() });
            Ok(())
        })
    }

    pub fn has(&self, mark: &Mark) -> bool {
        self.lock().marks.contains(mark)
    }

    /// Drops every mark.
    pub fn clear(&self) -> Result<(), &'static str> {
        self.change(|marks| {
            marks.clear();
            Ok(())
        })
    }

    /// Drops every mark of a device that is not controlled any more.
    pub fn drop_device(&self, id: &str) -> Result<(), &'static str> {
        self.change(|marks| {
            marks.retain(|mark| mark.id != id);
            Ok(())
        })
    }
}

fn valid(id: &str, bundle_id: &str) -> bool {
    DeviceId::parse(id).is_ok() && crate::platform::valid_bundle_id(bundle_id)
}

/// The applications that open by themselves once their device answers: at launch the marks of Quick start and the windows
/// that were open when the app last ended, and later a window whose connection was lost. An application is handed out
/// once for each time that it is added, so closing its window never opens it again in the same run.
#[derive(Default)]
pub struct Pending(Mutex<Waiting>);

#[derive(Default)]
struct Waiting {
    /// By device, with the moment before which each application is not tried.
    devices: HashMap<String, Vec<(String, Instant)>>,
    /// Applications that ended at their device: `Pending::ended`.
    ended: HashMap<Mark, Instant>,
    /// Applications that `take` handed out and nobody opened yet: the person may open or close one meanwhile.
    handed: HashSet<Mark>,
    /// How many times in a row the window of each was lost soon after it opened.
    short: HashMap<Mark, u32>,
    /// The ones of which the person here heard that their device is locked.
    told: HashSet<Mark>,
    /// When the app last had a reason to look for the devices on its own.
    armed: Option<Instant>,
}

/// How long after that the app looks for a device that waits on its own. After that, the device opens its
/// applications when something else finds that it answers (the Devices list, a call to it).
pub const LOOK_FOR: Duration = Duration::from_secs(10 * 60);
/// How old an answer of a device can be (`controlled::CHECK_EVERY`, and the check itself): one that is read this long
/// after an application ended was given after it.
const FRESH: Duration = Duration::from_secs(45);
/// How long a device has to go away after an application ended there, for that end to be the device shutting down.
const SHUTS_DOWN: Duration = Duration::from_secs(150);
/// How long a window must have been open for its loss to be the first one again.
const LIVED: Duration = Duration::from_secs(60);
/// How long a lost window waits before the first try: a device that restarts Lazy Worker needs a moment.
const COMES_BACK: Duration = Duration::from_secs(5);
/// The longest wait of a window that is lost again and again.
const LONGEST: Duration = Duration::from_secs(30 * 60);
/// How long a window that the system here closed waits: this app ends first, unless the person cancels the shutdown.
const CANCELED: Duration = Duration::from_secs(60);

impl Pending {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Takes what this launch opens, in place of anything earlier.
    pub fn arm(&self, marks: &[Mark]) {
        *self.lock() = Waiting::default();
        for mark in marks {
            self.add(mark, Duration::ZERO);
        }
    }

    /// Opens it again once its device answers, `after` at the earliest, and looks for that device.
    pub fn add(&self, mark: &Mark, after: Duration) {
        let mut waiting = self.lock();
        waiting.armed = Some(Instant::now());
        waiting.put(mark, after);
    }

    /// Tries it again later. The time that the app looks for the device goes on.
    pub fn again(&self, mark: &Mark, after: Duration) {
        self.lock().put(mark, after);
    }

    /// The window was lost after it was open for `lived`. It opens again, and one that never lasts waits twice as long
    /// each time.
    pub fn lost(&self, mark: &Mark, lived: Duration) {
        let mut waiting = self.lock();
        waiting.told.remove(mark);
        if lived >= LIVED {
            waiting.short.remove(mark);
            waiting.armed = Some(Instant::now());
            return waiting.put(mark, COMES_BACK);
        }
        let times = waiting.short.get(mark).map_or(1, |times| times + 1).min(16);
        waiting.short.insert(mark.clone(), times);
        if times == 1 {
            waiting.armed = Some(Instant::now());
        }
        waiting.put(mark, (COMES_BACK * (1 << times)).min(LONGEST));
    }

    /// The system here closed the window with every other one. When the app is still here later, the person canceled the
    /// shutdown, and the window opens again.
    pub fn closed_by_system(&self, mark: &Mark) {
        self.add(mark, CANCELED);
    }

    /// The application ended at its device. A device that shuts down closes its applications first, so `settle` says
    /// later which of the two it was.
    pub fn ended(&self, mark: &Mark) {
        self.lock().ended.insert(mark.clone(), Instant::now());
    }

    /// It does not open by itself any more: the person opened it, closed it or no longer controls its device.
    pub fn forget(&self, id: &str, bundle_id: Option<&str>) {
        let gone = |bundle: &str| bundle_id.is_none_or(|one| one == bundle);
        let mut waiting = self.lock();
        let stays = |mark: &Mark| mark.id != id || !gone(&mark.bundle_id);
        waiting.ended.retain(|mark, _| stays(mark));
        waiting.handed.retain(stays);
        waiting.short.retain(|mark, _| stays(mark));
        waiting.told.retain(stays);
        if let Some(bundles) = waiting.devices.get_mut(id) {
            bundles.retain(|(bundle, _)| !gone(bundle));
        }
        waiting.devices.retain(|_, bundles| !bundles.is_empty());
    }

    /// Decides about the applications that ended at their devices. One whose device went away after it opens again
    /// when the device is back. The others are over, and are given back. `answers` is the last answer of a device.
    pub fn settle(&self, answers: impl Fn(&str) -> Option<bool>) -> Vec<Mark> {
        let ended: Vec<(Mark, Duration)> = self.lock().ended.iter().map(|(mark, at)| (mark.clone(), at.elapsed())).collect();
        let mut over = Vec::new();
        for (mark, age) in ended {
            let away = age >= FRESH && answers(&mark.id) == Some(false);
            if !away && age < SHUTS_DOWN {
                continue;
            }
            // Opened or closed by the person meanwhile: there is nothing to decide.
            if self.lock().ended.remove(&mark).is_none() {
                continue;
            }
            if away {
                self.add(&mark, Duration::ZERO);
            } else {
                over.push(mark);
            }
        }
        over
    }

    /// The devices that have not answered yet, and the ones that `settle` asks about.
    pub fn devices(&self) -> Vec<String> {
        let waiting = self.lock();
        let mut devices: Vec<String> = waiting.ended.keys().map(|mark| &mark.id).chain(waiting.devices.keys()).cloned().collect();
        devices.sort();
        devices.dedup();
        devices
    }

    /// True while the app still looks for those devices on its own: for `within` after the last reason to.
    pub fn looking(&self, within: Duration) -> bool {
        let waiting = self.lock();
        !waiting.ended.is_empty() || waiting.armed.is_some_and(|armed| armed.elapsed() < within)
    }

    /// True while something waits for its device.
    pub fn waiting(&self) -> bool {
        let waiting = self.lock();
        !waiting.devices.is_empty() || !waiting.ended.is_empty()
    }

    /// The devices that answer now with their applications, each handed out once. A device that is not controlled
    /// any more (`known` says no) is dropped without being handed out.
    pub fn take(&self, answers: impl Fn(&str) -> bool, known: impl Fn(&str) -> bool) -> Vec<(String, Vec<String>)> {
        let mut waiting = self.lock();
        waiting.devices.retain(|id, _| known(id));
        let now = Instant::now();
        let mut taken = Vec::new();
        for (id, bundles) in &mut waiting.devices {
            if bundles.iter().all(|(_, at)| *at > now) || !answers(id) {
                continue;
            }
            let (ready, later): (Vec<_>, Vec<_>) = std::mem::take(bundles).into_iter().partition(|(_, at)| *at <= now);
            *bundles = later;
            taken.push((id.clone(), ready.into_iter().map(|(bundle, _)| bundle).collect::<Vec<_>>()));
        }
        for (id, bundles) in &taken {
            waiting.handed.extend(bundles.iter().map(|bundle| Mark { id: id.clone(), bundle_id: bundle.clone() }));
        }
        waiting.devices.retain(|_, bundles| !bundles.is_empty());
        taken.sort();
        taken
    }

    /// Whether to say now that its device is locked: once, however many tries it takes until the window opens.
    pub fn tells_locked(&self, mark: &Mark) -> bool {
        self.lock().told.insert(mark.clone())
    }

    /// Asked right before an application that `take` handed out opens. False when the person opened it, closed it or
    /// forgot its device meanwhile.
    pub fn still(&self, mark: &Mark) -> bool {
        self.lock().handed.remove(mark)
    }
}

impl Waiting {
    fn put(&mut self, mark: &Mark, after: Duration) {
        self.ended.remove(mark);
        self.handed.remove(mark);
        let bundles = self.devices.entry(mark.id.clone()).or_default();
        bundles.retain(|(bundle, _)| *bundle != mark.bundle_id);
        bundles.push((mark.bundle_id.clone(), Instant::now() + after));
    }
}

/// What to do after a window could not open by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retry {
    After(Duration),
    GiveUp,
}

/// `looking` says whether the app still looks for devices on its own (`Pending::looking`).
pub fn retry(code: &str, looking: bool) -> Retry {
    let pause = Duration::from_secs(if looking { 30 } else { 120 });
    match code {
        // The device answered and does not share it: only a person changes that.
        "useApplicationsNotAllowed" | "notPermitted" | "notPaired" | "appNotFound" | "appRouteOff" | "badRequest"
        | crate::platform::MIRROR_NEEDS_SHELL | crate::platform::MIRROR_UNSUPPORTED => Retry::GiveUp,
        // The person there locks and unlocks the device, and stops using the application, whenever they do.
        crate::platform::MIRROR_LOCKED | crate::platform::MIRROR_IN_USE => Retry::After(pause),
        // A device that has just started may share it in a moment.
        "appRouteFailed" | "busy" | crate::platform::MIRROR_FAILED | crate::platform::MIRROR_NOT_ALLOWED if !looking => Retry::GiveUp,
        _ => Retry::After(pause),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const TEXT: &str = "com.apple.TextEdit";

    fn marks(label: &str) -> (Marks, PathBuf) {
        let dir = crate::remote::testing::scratch(label);
        let path = dir.join("mirror-quick.json");
        (Marks::open(path.clone()).unwrap(), path)
    }

    fn mark(id: &str, bundle: &str) -> Mark {
        Mark { id: id.into(), bundle_id: bundle.into() }
    }

    #[test]
    fn a_mark_is_kept_once_across_launches_in_a_private_file() {
        let (marks, path) = marks("quick-keep");
        assert!(marks.list().is_empty());
        marks.set(A, TEXT, true, |_| true).unwrap();
        marks.set(A, TEXT, true, |_| true).unwrap();
        marks.set(B, "com.apple.Notes", true, |_| true).unwrap();
        // `check_private_file` refuses anything but the owner's file with no access for others.
        assert_eq!(check_private_file(&path), Ok(()));
        let again = Marks::open(path.clone()).unwrap();
        assert_eq!(again.list(), vec![mark(A, TEXT), mark(B, "com.apple.Notes")]);
        again.set(A, TEXT, false, |_| false).unwrap();
        again.set(A, TEXT, false, |_| false).unwrap();
        assert_eq!(Marks::open(path).unwrap().list(), vec![mark(B, "com.apple.Notes")]);
    }

    #[test]
    fn a_mark_needs_a_plain_device_id_a_plain_bundle_id_and_a_controlled_device() {
        let (marks, _) = marks("quick-valid");
        for (id, bundle) in [("nope", TEXT), (A, "../x"), (A, "--bundle"), (A, "com.a b"), (A, "")] {
            assert_eq!(marks.set(id, bundle, true, |_| true), Err("badRequest"), "{id} {bundle}");
        }
        assert_eq!(marks.set(A, TEXT, true, |_| false), Err("notPaired"));
        assert!(marks.list().is_empty());
    }

    #[test]
    fn marks_are_bounded_and_a_marked_one_is_still_removed_when_full() {
        let (marks, _) = marks("quick-bound");
        let device = |number: usize| format!("{:032x}", number / MAX_MIRRORS_PER_PEER + 1);
        for number in 0..MAX_MARKS {
            marks.set(&device(number), &format!("com.example.app{number}"), true, |_| true).unwrap();
        }
        assert_eq!(marks.set(A, "com.example.extra", true, |_| true), Err(FULL));
        // The same mark again is no new mark.
        marks.set(&device(3), "com.example.app3", true, |_| true).unwrap();
        assert_eq!(marks.list().len(), MAX_MARKS);
        marks.set(&device(3), "com.example.app3", false, |_| false).unwrap();
        // The device of the freed mark has room again; one that shows all it can at once has none.
        assert_eq!(marks.set(&device(4), "com.example.extra", true, |_| true), Err(DEVICE_FULL));
        marks.set(&device(3), "com.example.extra", true, |_| true).unwrap();
        assert_eq!(marks.list().len(), MAX_MARKS);
    }

    #[test]
    fn forgetting_a_device_drops_its_marks_only() {
        let (marks, path) = marks("quick-forget");
        marks.set(A, TEXT, true, |_| true).unwrap();
        marks.set(A, "com.apple.Notes", true, |_| true).unwrap();
        marks.set(B, TEXT, true, |_| true).unwrap();
        marks.drop_device(A).unwrap();
        assert_eq!(Marks::open(path).unwrap().list(), vec![mark(B, TEXT)]);
    }

    #[test]
    fn a_file_with_a_bad_name_or_too_many_marks_is_refused() {
        for (label, text) in [
            ("quick-bad-name", format!(r#"{{"marks":[{{"id":"{A}","bundleId":"../x"}}]}}"#)),
            ("quick-extra", format!(r#"{{"marks":[{{"id":"{A}","bundleId":"{TEXT}","path":"/x"}}]}}"#)),
            (
                "quick-many",
                format!(
                    r#"{{"marks":[{}]}}"#,
                    (0..=MAX_MARKS).map(|n| format!(r#"{{"id":"{A}","bundleId":"com.example.a{n}"}}"#)).collect::<Vec<_>>().join(",")
                ),
            ),
        ] {
            let dir = crate::remote::testing::scratch(label);
            let path = dir.join("mirror-quick.json");
            crate::remote::write_atomic(&path, text.as_bytes()).unwrap();
            assert!(Marks::open(path).is_err(), "{label}");
        }
    }

    #[test]
    fn a_device_is_opened_once_when_it_first_answers_and_never_again() {
        let pending = Pending::default();
        pending.arm(&[mark(A, TEXT), mark(A, "com.apple.Notes"), mark(B, TEXT)]);
        let known = |_: &str| true;
        // Only B answers at launch.
        assert_eq!(pending.take(|id| id == B, known), vec![(B.to_owned(), vec![TEXT.to_owned()])]);
        // Asked again while B still answers (the person closed its window): nothing.
        assert!(pending.take(|id| id == B, known).is_empty());
        assert!(pending.waiting());
        // A answers later in the same run: its applications open, in the order they were marked.
        assert_eq!(pending.take(|_| true, known), vec![(A.to_owned(), vec![TEXT.to_owned(), "com.apple.Notes".to_owned()])]);
        assert!(!pending.waiting());
        assert!(pending.take(|_| true, known).is_empty());
    }

    #[test]
    fn a_device_that_is_forgotten_before_it_answers_is_dropped_unopened() {
        let pending = Pending::default();
        pending.arm(&[mark(A, TEXT)]);
        assert!(pending.take(|_| true, |_| false).is_empty());
        assert!(!pending.waiting());
    }

    #[test]
    fn only_the_devices_that_wait_are_looked_for_and_only_for_a_while() {
        let pending = Pending::default();
        assert!(!pending.looking(LOOK_FOR));
        pending.arm(&[mark(A, TEXT), mark(B, TEXT)]);
        assert!(pending.looking(LOOK_FOR) && !pending.looking(Duration::ZERO));
        pending.take(|id| id == B, |_| true);
        assert_eq!(pending.devices(), vec![A.to_owned()]);
    }

    /// Moves the end of every application back in time.
    fn age(pending: &Pending, by: Duration) {
        for at in pending.lock().ended.values_mut() {
            *at -= by;
        }
    }

    #[test]
    fn a_lost_window_opens_again_after_its_pause_and_not_once_the_person_closed_it() {
        let pending = Pending::default();
        let known = |_: &str| true;
        pending.add(&mark(A, TEXT), Duration::from_secs(60));
        assert!(pending.waiting() && pending.looking(LOOK_FOR));
        assert!(pending.take(|_| true, known).is_empty(), "it waits for its pause");
        pending.again(&mark(A, TEXT), Duration::ZERO);
        pending.again(&mark(A, "com.apple.Notes"), Duration::from_secs(60));
        assert_eq!(pending.take(|_| true, known), vec![(A.to_owned(), vec![TEXT.to_owned()])], "each has its own pause, and is there once");
        assert!(pending.waiting());
        pending.forget(A, Some("com.apple.Notes"));
        assert!(!pending.waiting());
    }

    /// How long the one application of `A` waits now, to the second.
    fn waits(pending: &Pending) -> u64 {
        let at = pending.lock().devices[A][0].1;
        at.saturating_duration_since(Instant::now()).as_secs_f64().round() as u64
    }

    #[test]
    fn a_window_that_never_lasts_waits_longer_each_time_and_one_that_lasted_starts_over() {
        let pending = Pending::default();
        let lose = |lived: u64| {
            pending.lost(&mark(A, TEXT), Duration::from_secs(lived));
            waits(&pending)
        };
        assert_eq!([lose(3), lose(59), lose(0), lose(0)], [10, 20, 40, 80]);
        assert_eq!([lose(60), lose(3)], [5, 10]);
        let longest = (0..40).map(|_| lose(0)).max();
        assert_eq!(longest, Some(30 * 60));
        // The person opened or closed it: what came before does not count.
        pending.forget(A, Some(TEXT));
        assert!(!pending.waiting());
        assert_eq!(lose(3), 10);
    }

    #[test]
    fn a_window_lost_soon_is_looked_for_once_and_not_for_ever() {
        let pending = Pending::default();
        pending.lost(&mark(A, TEXT), Duration::ZERO);
        let first = pending.lock().armed;
        assert!(first.is_some());
        pending.lost(&mark(A, TEXT), Duration::ZERO);
        assert_eq!(pending.lock().armed, first);
    }

    #[test]
    fn a_window_that_the_system_closed_opens_again_when_the_shutdown_was_canceled() {
        let pending = Pending::default();
        pending.closed_by_system(&mark(A, TEXT));
        assert_eq!(waits(&pending), CANCELED.as_secs());
    }

    #[test]
    fn what_was_handed_out_opens_only_if_the_person_did_not_open_or_close_it_meanwhile() {
        let pending = Pending::default();
        let notes = mark(A, "com.apple.Notes");
        pending.arm(&[mark(A, TEXT), notes.clone(), mark(B, TEXT)]);
        assert_eq!(pending.take(|_| true, |_| true).len(), 2);
        assert!(pending.still(&mark(A, TEXT)));
        assert!(!pending.still(&mark(A, TEXT)), "once");
        pending.forget(A, Some(&notes.bundle_id));
        assert!(!pending.still(&notes));
        pending.forget(B, None);
        assert!(!pending.still(&mark(B, TEXT)));
    }

    #[test]
    fn an_application_that_ended_opens_again_only_when_its_device_went_away_after_it() {
        let pending = Pending::default();
        pending.ended(&mark(A, TEXT));
        // An answer from before the end says nothing.
        assert!(pending.settle(|_| Some(false)).is_empty());
        assert!(pending.take(|_| true, |_| true).is_empty() && pending.looking(Duration::ZERO));
        age(&pending, FRESH);
        assert!(pending.settle(|_| Some(true)).is_empty() && pending.settle(|_| None).is_empty());
        assert!(pending.settle(|_| Some(false)).is_empty());
        assert_eq!(pending.take(|_| true, |_| true), vec![(A.to_owned(), vec![TEXT.to_owned()])]);

        // The device stayed: someone quit the application there.
        pending.ended(&mark(A, TEXT));
        age(&pending, SHUTS_DOWN);
        assert_eq!(pending.settle(|_| Some(true)), vec![mark(A, TEXT)]);
        assert!(!pending.waiting());

        // The person opened it again meanwhile.
        pending.ended(&mark(A, TEXT));
        pending.forget(A, None);
        age(&pending, SHUTS_DOWN);
        assert!(pending.settle(|_| Some(false)).is_empty() && !pending.waiting());
    }

    #[test]
    fn a_locked_device_is_told_once_for_each_time_its_window_was_open() {
        let pending = Pending::default();
        let (text, other) = (mark(A, TEXT), mark(B, TEXT));
        assert!(pending.tells_locked(&text) && !pending.tells_locked(&text));
        pending.again(&text, Duration::ZERO);
        assert!(!pending.tells_locked(&text) && pending.tells_locked(&other));
        pending.lost(&text, LIVED);
        assert!(pending.tells_locked(&text));
        pending.forget(A, None);
        assert!(pending.tells_locked(&text) && !pending.tells_locked(&other));
    }

    #[test]
    fn only_what_time_can_change_is_tried_again() {
        assert_eq!(retry("appMirrorNeedsShell", true), Retry::GiveUp);
        assert_eq!(retry("useApplicationsNotAllowed", true), Retry::GiveUp);
        assert_eq!(retry("appMirrorFailed", true), Retry::After(Duration::from_secs(30)));
        assert_eq!(retry("appMirrorFailed", false), Retry::GiveUp);
        assert_eq!(retry("sshUnreachable", false), Retry::After(Duration::from_secs(120)));
        // These two are of the person there, and never a missing permission.
        for code in ["screenLocked", "appMirrorInUse"] {
            assert_eq!(retry(code, true), Retry::After(Duration::from_secs(30)));
            assert_eq!(retry(code, false), Retry::After(Duration::from_secs(120)));
        }
    }
}
