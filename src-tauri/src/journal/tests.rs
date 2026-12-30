use super::{lines::text, *};
use crate::test_support::fresh_path;
use serde_json::json;

const T0: u64 = 1_800_000_000_000;

fn folder(label: &str) -> PathBuf {
    let folder = fresh_path(label);
    platform::create_private_dir(&folder).unwrap();
    folder
}

fn kinds(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(|line| line.kind.as_str()).collect()
}

fn line(at: u64, kind: &'static str, details: &Details) -> Line {
    Line::parse(text(at, kind, details).trim_end()).expect("every written line reads back")
}

#[test]
fn a_line_reads_back_and_any_other_text_does_not() {
    let read = line(T0, "panic", &[("why", "a fixed word, with signs: \"x\"\nand a break".into()), ("line", 7u32.into())]);
    assert_eq!((read.at, read.kind.as_str(), read.get("line")), (T0, "panic", Some("7")));
    assert_eq!(read.get("why"), Some("a-fixed-word--with-signs:--x--and-a-break"));
    for other in ["", "hello", "1800000000000", "1800000000000 fail op", "1800000000000 fail op=José", "1800000000000 fail op=a@b", "1800000000000 fail  op=a", "1800000000000 Fail op=a"] {
        assert_eq!(Line::parse(other), None, "{other}");
    }
    assert_eq!(Line::parse(&format!("{T0} fail op={}", "a".repeat(121))), None);
}

#[test]
fn an_error_leaves_its_type_and_never_what_it_says() {
    let secret = "/Users/maria/Clients/Acme sk-live-1234";
    assert_eq!(because::<String>("saveFailed")(secret.to_owned()), "saveFailed");
    assert_eq!(because_io("saveFailed")(io::Error::other(secret)), "saveFailed");
    assert_eq!(lines::type_word(type_name::<std::sync::PoisonError<std::sync::MutexGuard<'static, u8>>>()), "std::sync::poison::PoisonError");
    assert_eq!(lines::io_word(io::ErrorKind::StorageFull), "storageFull");
}

#[test]
fn the_place_of_a_panic_never_names_the_folder_of_who_built_the_app() {
    assert_eq!(lines::panic_place("src/meetings/mod.rs"), "meetings/mod.rs");
    assert_eq!(lines::panic_place("/Users/ana/.cargo/registry/src/index.crates.io-1949/tokio-1.54.1/src/lib.rs"), "tokio-1.54.1/src/lib.rs");
    assert_eq!(lines::panic_place("C:\\Users\\ana\\.cargo\\registry\\src\\index.crates.io-1949\\tokio-1.54.1\\src\\lib.rs"), "tokio-1.54.1\\src\\lib.rs");
    assert_eq!(lines::panic_place("/rustc/0a1b/library/core/src/option.rs"), "core/src/option.rs");
    assert_eq!(lines::panic_place("/Users/ana/work/thing.rs"), "elsewhere");
}

#[test]
fn an_operation_is_its_name_and_nothing_it_was_asked_with() {
    let asked = json!({ "command": "mailboxSendText", "args": { "id": "0123", "text": "the password is hunter2" } });
    assert_eq!(Operation::of(&asked).map(Operation::name), Some("mailboxSendText"));
    // A name that is not one of ours never gets in, whatever it says.
    for unknown in [json!({ "command": "the password is hunter2" }), json!({ "command": 4 }), json!({}), json!("getStatuses")] {
        assert_eq!(Operation::of(&unknown), None);
    }
}

#[test]
fn a_run_that_never_closed_says_what_it_was_doing() {
    let start = line(T0, "start", &[("version", "1".into())]);
    let started = |at, op: &'static str, id: u64| line(at, "do", &[("op", op.into()), ("id", id.into())]);
    let ok = line(T0 + 2, "ok", &[("op", "setTheme".into()), ("id", 1u64.into())]);
    let cut = [start.clone(), started(T0 + 1, "setTheme", 1), ok, started(T0 + 3, "startMeetingRecording", 2)];
    let (at, during) = operation::last_run(&cut).unwrap();
    assert_eq!((at, during.into_iter().map(Operation::name).collect::<Vec<_>>()), (T0 + 3, vec!["startMeetingRecording"]));
    // The same number in an older run is another operation.
    let closed = [start.clone(), started(T0 + 1, "setTheme", 1), line(T0 + 4, "end", &[])];
    assert_eq!(operation::last_run(&closed), None);
    let again = [closed.as_slice(), &[start]].concat();
    assert_eq!(operation::last_run(&again), Some((T0, vec![])));
    assert_eq!(operation::last_run(&[]), None);
}

#[test]
fn a_run_of_weeks_that_never_closed_is_still_cut() {
    let folder = folder("journal-weeks");
    let hour = 60 * 60 * 1000;
    let mut journal = Journal::open(&folder, T0).unwrap();
    journal.write(T0, "start", &[]);
    for at in 1..24 * 20 {
        journal.write(T0 + at * hour, "state", &[]);
    }
    let end = T0 + 24 * 20 * hour;
    journal.write(end, "do", &[("op", "startMeetingRecording".into()), ("id", 1u64.into())]);
    let (at, during) = operation::last_run(&Journal::lines(&folder, end + hour)).unwrap();
    assert_eq!((at, during.len()), (end, 1));
    journal.write(end + 1, "end", &[]);
    assert_eq!(operation::last_run(&Journal::lines(&folder, end + hour)), None);
}

#[test]
fn the_same_failure_many_times_is_one_line_and_a_count() {
    let folder = folder("journal-paced");
    let mut journal = Journal::open(&folder, T0).unwrap();
    for second in 0..90 {
        journal.write_paced(T0 + second * 1000, REPEAT_MS, "fail", &[("code", "linkDown".into())], &[("ms", second.into())]);
    }
    let lines = Journal::lines(&folder, T0 + 90_000);
    assert_eq!(kinds(&lines), ["fail", "fail"]);
    assert_eq!(lines[1].get("again"), Some("59"));
}

#[test]
fn it_never_holds_more_than_two_segments_nor_older_than_seven_days() {
    let folder = folder("journal-age");
    let mut journal = Journal::open(&folder, T0).unwrap();
    let day = 24 * 60 * 60 * 1000;
    for hour in 0..24 * 30 {
        journal.write(T0 + hour * 60 * 60 * 1000, "state", &[]);
        let on_disk = [Journal::read(&folder.join(BEFORE)), Journal::read(&folder.join(NOW))].concat();
        assert!(on_disk.iter().all(|line| T0 + hour * 60 * 60 * 1000 - line.at <= MAX_AGE), "hour {hour}");
    }
    let words: Vec<_> = (0..20).map(|_| ("why", Detail::Word("a word that takes some room in the line so the segment fills up sooner than it would with a short one"))).collect();
    for _ in 0..2_000 {
        journal.write(T0 + 30 * day, "state", &words);
    }
    let size = |name| fs::metadata(folder.join(name)).unwrap().len();
    assert!(size(NOW) + size(BEFORE) <= 2 * (SEGMENT_BYTES + 4096));
    // The app was closed for a month: what is too old goes when it opens.
    drop(journal);
    let _ = Journal::open(&folder, T0 + 60 * day).unwrap();
    assert!(!folder.join(BEFORE).exists());
    assert_eq!(Journal::lines(&folder, T0 + 60 * day), []);
}

#[test]
fn a_text_made_while_the_app_runs_stays_out() {
    static KEPT: OnceLock<String> = OnceLock::new();
    let name = || ["Ana", "Rivas"].join("-");
    let leaked: &'static str = name().leak();
    let kept: &'static str = KEPT.get_or_init(name);
    // The bytes themselves are in a static of the program here, not only what points to them.
    static INSIDE: OnceLock<[u8; 9]> = OnceLock::new();
    let inside = std::str::from_utf8(INSIDE.get_or_init(|| name().as_bytes().try_into().unwrap())).unwrap();
    for word in [leaked, kept, inside] {
        assert_eq!(text(7, "fault", &[("code", word.into())]), format!("7 fault code={}\n", lines::WITHHELD));
        assert!(!text(7, word, &[(word, 1u64.into())]).contains("Ana"));
    }
    assert_eq!(text(7, "fault", &[("code", "saveFailed".into())]), "7 fault code=saveFailed\n");
}
