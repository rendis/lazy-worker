//! The book on what macOS really gives: the capture helper of the app reads a program that takes the signs of a Teams call
//! (`native/capture/tests/CallSimulator.swift`). No sound, no microphone and no window. `npm run test:calls` runs it.

use super::*;
use crate::platform::{Event, Message};
use std::io::Write;

const PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.microsoft.teams2</string><key>CFBundleExecutable</key><string>teams</string><key>CFBundlePackageType</key><string>APPL</string><key>LSUIElement</key><true/></dict></plist>"#;

struct Simulator {
    child: std::process::Child,
    folder: std::path::PathBuf,
}

impl Simulator {
    fn start() -> Self {
        let folder = crate::test_support::fresh_path("lw-calls");
        let app = folder.join("Simulated Teams.app/Contents");
        std::fs::create_dir_all(app.join("MacOS")).unwrap();
        std::fs::write(app.join("Info.plist"), PLIST).unwrap();
        let program = app.join("MacOS/teams");
        let built = crate::spawn::command("xcrun")
            .args(["swiftc", "-module-cache-path"])
            .arg(folder.join("cache"))
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/native/capture/tests/CallSimulator.swift"))
            .arg("-o")
            .arg(&program)
            .status()
            .unwrap();
        assert!(built.success());
        let child = crate::spawn::command(&program).stdin(std::process::Stdio::piped()).spawn().unwrap();
        Self { child, folder }
    }

    fn say(&mut self, line: &str) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{line}").unwrap();
    }
}

impl Drop for Simulator {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// The real session and the book that follows it.
struct Watch {
    session: Box<dyn crate::platform::AudioSession>,
    book: Book,
    seen: Calls,
}

impl Watch {
    fn until(&mut self, what: &str, done: impl Fn(&Book) -> bool) {
        let end = Instant::now() + Duration::from_secs(15);
        while !done(&self.book) {
            assert!(Instant::now() < end, "timed out waiting for {what}");
            if let Some(Message::Event(Event::Processes(list))) = self.session.receive(Duration::from_millis(100)) {
                self.seen.learn(&list);
                self.book.look(Instant::now(), &list, &self.seen);
            }
        }
    }

    fn teams(&self) -> Option<Waiting> {
        self.book.waiting(Instant::now()).filter(|call| call.app.key == "teams")
    }
}

#[test]
#[ignore = "reads the real signs of macOS, which another copy of the app on this Mac sees too: npm run test:calls"]
fn macos_tells_two_calls_apart_and_one_on_hold() {
    let mut teams = Simulator::start();
    let mut watch = Watch { session: crate::platform::system().meeting_audio.open().unwrap(), book: Book::default(), seen: Calls::default() };
    let teams_waits = |book: &Book| book.waiting(Instant::now()).is_some_and(|call| call.app.key == "teams");

    teams.say("start daily");
    watch.until("the first call", teams_waits);
    let daily = watch.teams().unwrap().key;
    watch.book.settle(daily);

    // The person hangs up and another call begins at once, between two readings of the list.
    teams.say("end daily");
    teams.say("start planning");
    watch.until("the next call", teams_waits);
    let planning = watch.teams().unwrap();
    assert!(planning.key != daily && planning.doubt.is_none() && !watch.book.sounds(daily));
    watch.book.settle(planning.key);

    // Its window is known, and a second one opens for a call that is answered while this one waits.
    watch.book.windows(Instant::now(), planning.key, vec!["Planning".into()]);
    std::thread::sleep(SETTLE);
    watch.book.windows(Instant::now(), planning.key, vec!["Planning".into(), "Carlos".into()]);
    teams.say("start carlos");
    watch.until("the call that is answered", teams_waits);
    let carlos = watch.teams().unwrap();
    assert!(carlos.doubt.is_none() && watch.book.sounds(planning.key));
    watch.book.settle(carlos.key);
    teams.say("end carlos");
    watch.until("the call that waited", |book| !book.sounds(carlos.key));
    assert!(watch.book.sounds(planning.key));

    teams.say("end planning");
    watch.until("the end", |book| !book.sounds(planning.key));
}
