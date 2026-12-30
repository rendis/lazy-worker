//! The crashes that the system wrote down, taken into the journal once each.

use super::{event, read, LastRun, MAX_AGE};
use crate::{inbox, platform};
use std::{collections::BTreeMap, sync::Mutex, thread, time::Duration};
use tauri::{AppHandle, Manager};

/// The system may still be writing the report of a crash when the app opens again.
const AGAIN: Duration = Duration::from_secs(20);
/// How far from the end of a run its crash may be, in milliseconds: the last line of the run came before it.
const NEAR: u64 = 10_000;
/// What the bell says after a crash, and the place that it opens.
pub const CLOSED_BY_ITSELF: &str = "notifyClosedByItself";
pub const REPORT_ROUTE: &str = "report";

/// Writes down the crashes that are not in the journal yet. Gives the time of the last one of the app
/// itself, when there is one.
pub fn note(reports: &dyn platform::CrashReports) -> Option<u64> {
    // One at a time, so none is written twice.
    static ONE: Mutex<()> = Mutex::new(());
    let Ok(_one) = ONE.lock() else { return None };
    let (lines, now) = read();
    let noted = |at: u64| lines.iter().any(|line| line.kind == "crash" && line.get("when") == Some(at.to_string().as_str()));
    let mut own = None;
    for crash in reports.since(now.saturating_sub(MAX_AGE)).into_iter().filter(|crash| !noted(crash.at)) {
        if crash.program == platform::PROGRAM {
            own = Some(crash.at);
        }
        event("crash", &[("program", crash.program.into()), ("kind", crash.kind.into()), ("signal", crash.signal.into()), ("when", crash.at.into())]);
        for frame in crash.frames {
            event("frame", &[("in", if frame.own { "app" } else { "system" }.into()), ("offset", frame.offset.into())]);
        }
    }
    own
}

/// After a run that did not close, looks for its crash and tells the person, who may want to report it. A kill or a device
/// that lost its power leaves no crash, so the bell stays quiet then.
pub fn follow(app: &AppHandle, last: LastRun) {
    let LastRun::Cut { at } = last else { return };
    let app = app.clone();
    thread::spawn(move || {
        let reports = app.state::<platform::System>().crash_reports.clone();
        // One of days ago is not how the last run ended.
        let crashed = || note(reports.as_ref()).is_some_and(|crash| crash + NEAR >= at);
        // Where the system keeps no report, a panic just before the end says the same.
        let panicked = || read().0.iter().any(|line| line.kind == "panic" && line.at <= at && line.at + NEAR >= at);
        let retried = || {
            thread::sleep(AGAIN);
            crashed()
        };
        if crashed() || panicked() || retried() {
            let entry = inbox::NewEntry {
                kind: inbox::Kind::Error,
                key: CLOSED_BY_ITSELF.into(),
                params: BTreeMap::from([("detail".to_owned(), "reportClosedDetail".to_owned())]),
                route: Some(REPORT_ROUTE.into()),
                live: false,
            };
            inbox::record(&app, entry, inbox::Alert::No, inbox::Repeat::Replace);
        }
    });
}
