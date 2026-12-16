//! The applications of devices that startup Quick start opens in a window here (`mirror-quick.json`), and the rule
//! that opens each one once in a run of the app.
//!
//! A mark is a device that this Mac controls and the bundle id of one of its applications. The person here sets it
//! (`SetAppMirrorQuickStart`, Local-only). Forgetting a device drops its marks.

use super::{check_private_file, identity::DeviceId, read_small, write_atomic};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, MutexGuard},
};

/// The most marks that are kept.
pub const MAX_MARKS: usize = 32;
/// What a mark past the bound answers.
pub const FULL: &str = "appMirrorQuickFull";
/// What one more mark of a device that already has as many as it shows at once answers.
pub const DEVICE_FULL: &str = "appMirrorQuickDeviceFull";
use crate::remote::server::MAX_MIRRORS_PER_PEER;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
        let bytes = serde_json::to_vec_pretty(&Data { marks: next.clone() }).map_err(|_| "remoteIo")?;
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

/// What startup Quick start still has to open: the marks of the launch, by device, until their device answers.
/// A device is handed out once, so closing its windows never opens them again in the same run.
#[derive(Default)]
pub struct Pending(Mutex<HashMap<String, Vec<String>>>, Mutex<Option<std::time::Instant>>);

/// How long after launch the app looks for a marked device on its own. After that, the device opens its
/// applications when something else finds that it answers (the Devices list, a call to it).
pub const LOOK_FOR: std::time::Duration = std::time::Duration::from_secs(10 * 60);

impl Pending {
    /// Takes the marks of this launch, in place of any earlier ones.
    pub fn arm(&self, marks: &[Mark]) {
        let mut pending: HashMap<String, Vec<String>> = HashMap::new();
        for mark in marks {
            pending.entry(mark.id.clone()).or_default().push(mark.bundle_id.clone());
        }
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = pending;
        *self.1.lock().unwrap_or_else(|error| error.into_inner()) = Some(std::time::Instant::now());
    }

    /// The devices that have not answered yet.
    pub fn devices(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).keys().cloned().collect()
    }

    /// True while the app still looks for those devices on its own: for `within` after the marks were taken.
    pub fn looking(&self, within: std::time::Duration) -> bool {
        self.1.lock().unwrap_or_else(|error| error.into_inner()).is_some_and(|armed| armed.elapsed() < within)
    }

    /// True while some device has not answered yet.
    pub fn waiting(&self) -> bool {
        !self.0.lock().unwrap_or_else(|error| error.into_inner()).is_empty()
    }

    /// The devices that answer now with their applications, each handed out once. A device that is not controlled
    /// any more (`known` says no) is dropped without being handed out.
    pub fn take(&self, answers: impl Fn(&str) -> bool, known: impl Fn(&str) -> bool) -> Vec<(String, Vec<String>)> {
        let mut pending = self.0.lock().unwrap_or_else(|error| error.into_inner());
        pending.retain(|id, _| known(id));
        let ready: Vec<String> = pending.keys().filter(|id| answers(id)).cloned().collect();
        let mut taken: Vec<_> = ready.into_iter().filter_map(|id| pending.remove(&id).map(|bundles| (id, bundles))).collect();
        taken.sort();
        taken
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
        assert!(pending.looking(LOOK_FOR) && !pending.looking(std::time::Duration::ZERO));
        pending.take(|id| id == B, |_| true);
        assert_eq!(pending.devices(), vec![A.to_owned()]);
    }
}
