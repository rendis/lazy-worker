//! The watcher of the meeting window against a recording with the fake audio and a fake window: pictures only of shared
//! content, names only as sightings, nothing without the settings, and nothing in the clear.

use super::*;
use crate::{
    meetings::{detect, naming::Naming, transcribe, vault::Segment},
    platform::{
        fake::{self, MeetingAudio},
        meeting_screen::{Rect, Text},
        Source,
    },
};
use std::path::PathBuf;

/// Tests run in parallel and the clock is coarse, so each folder also gets a number of its own.
static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Fixture {
    screens: Arc<Screens>,
    recorder: Arc<Recorder>,
    vault: Arc<Vault>,
    naming: Arc<Naming>,
    screen: Arc<fake::MeetingScreen>,
    events: Arc<Mutex<Vec<Event>>>,
    /// The statuses that the view heard, in order.
    statuses: Arc<Mutex<Vec<Status>>>,
    warnings: Arc<Mutex<Vec<Code>>>,
    meeting: String,
    _folder: Folder,
}

fn text(words: &str, x: f32, y: f32) -> Text {
    Text { text: words.to_owned(), rect: Rect::new(x, y, 0.02 * words.len() as f32 / 4.0, 0.03) }
}

fn slide() -> Look {
    Look {
        frame: 1,
        layout: Layout::Zoom,
        width: 4,
        height: 2,
        change: 0.6,
        faces: Vec::new(),
        tiles: Vec::new(),
        texts: vec![text("Plan del primer trimestre", 0.1, 0.25), text("Lanzamiento el 15 de enero", 0.1, 0.35), text("Precios y licencias por revisar", 0.1, 0.45), text("Equipo de soporte y guion nuevo", 0.1, 0.55)],
        highlight: None,
    }
}

fn cut(frame: u64) -> Picture {
    // 4 by 2 pixels: a white page with a dark first column.
    let rgba: Vec<u8> = (0..8).flat_map(|pixel| if pixel % 4 == 0 { [10, 10, 20, 255] } else { [250, 250, 250, 255] }).collect();
    Picture { frame, width: 4, height: 2, rgba }
}

/// A recording of Zoom with the settings, and a window that plays `script`.
fn fixture(shared_screens: bool, propose_names: bool, script: Vec<Message>) -> Fixture {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let folder = Folder(std::env::temp_dir().join(format!("lw-screens-{}-{nanos}-{}", std::process::id(), COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed))));
    let system = fake::system();
    let vault = Arc::new(Vault::new(folder.0.join("meetings"), system.secrets, system.verification, system.session_activity));
    let recorder = Recorder::new(Arc::new(MeetingAudio::default()), vault.clone());
    let settings = Settings { shared_screens, propose_names, require_touch_id: false, ..Settings::default() };
    recorder.set_settings(Arc::new(move || settings.clone()));
    let naming = Naming::new(vault.clone());
    let screen = Arc::new(fake::MeetingScreen::scripted(script));
    let screens = Screens::start(screen.clone(), recorder.clone(), vault.clone(), naming.clone());
    let reading = Settings { shared_screens, propose_names, ..Settings::default() };
    screens.set_settings(Arc::new(move || reading.clone()));
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let statuses = Arc::new(Mutex::new(Vec::new()));
    let said = statuses.clone();
    screens.set_events(Arc::new(move |event| match event {
        Event::Screen { status, .. } => said.lock().unwrap().push(status),
        picture => sink.lock().unwrap().push(picture),
    }));
    let warnings = Arc::new(Mutex::new(Vec::new()));
    let log = warnings.clone();
    screens.set_warning(Arc::new(move |code| log.lock().unwrap().push(code)));
    // The recording starts once the watcher has its settings, as in the app, where the settings are set at launch.
    let zoom = detect::KNOWN.iter().find(|app| app.key == "zoom").unwrap();
    let meeting = recorder.start(Source::Apps(zoom.ids()), Some(zoom)).unwrap().id;
    Fixture { screens, recorder, vault, naming, screen, events, statuses, warnings, meeting, _folder: folder }
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_slide_becomes_one_encrypted_webp_picture_at_its_moment_and_the_view_hears_of_it() {
    let f = fixture(true, false, vec![Message::Event(ScreenEvent::Ready), Message::Event(ScreenEvent::Window(Layout::Zoom)), Message::Look(slide()), Message::Picture(cut(1))]);
    wait_for("the picture", || !f.events.lock().unwrap().is_empty());
    let Event::Picture { meeting, picture } = f.events.lock().unwrap()[0].clone() else { panic!("a picture") };
    assert_eq!(meeting, f.meeting);
    // The status line heard that the window of Zoom is followed.
    assert!(f.statuses.lock().unwrap().contains(&Status::Following { app: Some("zoom") }));
    assert_eq!((picture.id, picture.width, picture.height, picture.mime.as_str()), (1, 4, 2, "image/webp"));
    // The commands: the watch with its programs, then the cut of the frame that the rule kept, cut to the shared area.
    let commands = f.screen.commands.all();
    assert!(matches!(&commands[0], Command::Watch { apps, browsers, pictures: true } if apps == &["us.zoom.xos"] && browsers.is_empty()), "{commands:?}");
    assert!(matches!(&commands[1], Command::Keep { frame: 1, rect } if rect.y >= 0.06 && rect.bottom() <= 0.90 + 1e-4));
    // The vault holds it sealed, and it reads back as the pixels that were cut.
    let (info, bytes) = f.vault.picture(&f.meeting, 1).unwrap();
    assert_eq!(info, picture);
    let (w, h, rgba) = super::picture::decode(&bytes).unwrap();
    assert_eq!((w, h, rgba), (4, 2, cut(1).rgba));
    assert_eq!(f.vault.read(&f.meeting).unwrap().pictures, vec![picture]);
    f.recorder.stop();
}

#[test]
fn a_frame_with_a_face_or_the_meeting_app_or_no_change_is_never_cut() {
    let mut faces = slide();
    faces.frame = 1;
    faces.faces = vec![Rect::new(0.4, 0.3, 0.15, 0.25)];
    let mut app = slide();
    app.frame = 2;
    app.texts.push(text("You are screen sharing", 0.4, 0.02));
    let mut still = slide();
    still.frame = 3;
    still.change = 0.001;
    let mut good = slide();
    good.frame = 4;
    // A picture that nobody asked for is dropped on arrival.
    let f = fixture(true, false, vec![Message::Look(faces), Message::Look(app), Message::Look(still), Message::Picture(cut(1)), Message::Look(good), Message::Picture(cut(4))]);
    wait_for("the one picture", || !f.events.lock().unwrap().is_empty());
    assert_eq!(f.events.lock().unwrap().len(), 1);
    let kept: Vec<u64> = f.screen.commands.all().iter().filter_map(|command| if let Command::Keep { frame, .. } = command { Some(*frame) } else { None }).collect();
    assert_eq!(kept, vec![4], "only the frame that was shared content was cut");
    assert_eq!(f.vault.read(&f.meeting).unwrap().pictures.len(), 1);
    f.recorder.stop();
}

#[test]
fn the_names_read_on_the_window_are_votes_and_the_frames_are_not_kept() {
    let tile = Rect::new(0.34, 0.05, 0.32, 0.30);
    let reading = || Look { frame: 0, layout: Layout::Zoom, width: 4, height: 2, change: 1.0, faces: Vec::new(), tiles: Vec::new(), texts: vec![text("Laura Méndez", 0.36, 0.31)], highlight: Some(tile) };
    let f = fixture(false, true, vec![Message::Event(ScreenEvent::Window(Layout::Zoom)), Message::Look(reading()), Message::Look(reading()), Message::Look(reading())]);
    // The transcript says that v1 talks all the while.
    f.naming.heard(&transcribe::Event::Segments { meeting: f.meeting.clone(), segments: vec![Segment { id: 1, start_ms: 0, end_ms: 600_000, speaker: Some("v1".into()), text: "hola".into() }] });
    wait_for("the proposal", || f.vault.voices(&f.meeting).map(|voices| voices.proposals.contains_key("v1")).unwrap_or(false));
    let proposal = f.vault.voices(&f.meeting).unwrap().proposals["v1"].clone();
    assert_eq!((proposal.name.as_str(), proposal.votes), ("Laura Méndez", 3));
    // Names only: the watch asks for no pictures, and nothing was cut.
    assert!(matches!(&f.screen.commands.all()[0], Command::Watch { pictures: false, .. }));
    assert!(f.vault.read(&f.meeting).unwrap().pictures.is_empty());
    f.recorder.stop();
}

#[test]
fn with_both_settings_off_the_window_is_never_opened() {
    let f = fixture(false, false, vec![Message::Look(slide()), Message::Picture(cut(1))]);
    thread::sleep(Duration::from_millis(1500));
    assert!(f.screen.commands.all().is_empty());
    assert!(f.events.lock().unwrap().is_empty());
    assert!(f.vault.read(&f.meeting).unwrap().pictures.is_empty());
    f.recorder.stop();
}

#[test]
fn a_missing_permission_is_said_once_and_nothing_is_read() {
    let f = fixture(true, true, vec![Message::Event(ScreenEvent::Denied), Message::Look(slide()), Message::Picture(cut(1))]);
    wait_for("the warning", || !f.warnings.lock().unwrap().is_empty());
    thread::sleep(Duration::from_millis(300));
    assert_eq!(*f.warnings.lock().unwrap(), vec![DENIED]);
    // The session ended with the denial, so that a retry opens a new helper process once the person has allowed it.
    assert!(f.screen.commands.all().iter().all(|command| !matches!(command, Command::Keep { .. })));
    assert!(f.events.lock().unwrap().is_empty());
    assert!(f.vault.read(&f.meeting).unwrap().pictures.is_empty());
    // The status line says why nothing is read, and the live view reads it when it opens.
    assert!(f.statuses.lock().unwrap().contains(&Status::Denied));
    assert_eq!(f.screens.status(&f.meeting), Status::Denied);
    f.recorder.stop();
}

#[test]
fn a_cut_that_the_platform_drops_does_not_block_the_next_one() {
    let mut next = slide();
    next.frame = 2;
    // The first frame was replaced before its cut: the platform says so, and the next frame still gets its picture.
    let f = fixture(true, false, vec![Message::Look(slide()), Message::Event(ScreenEvent::Dropped(1)), Message::Look(next), Message::Picture(cut(2))]);
    wait_for("the picture", || !f.events.lock().unwrap().is_empty());
    let kept: Vec<u64> = f.screen.commands.all().iter().filter_map(|command| if let Command::Keep { frame, .. } = command { Some(*frame) } else { None }).collect();
    assert_eq!(kept, vec![1, 2]);
    f.recorder.stop();
}

#[test]
fn a_recording_that_stops_ends_the_watch() {
    let f = fixture(true, false, vec![Message::Event(ScreenEvent::Ready)]);
    wait_for("the watch", || !f.screen.commands.all().is_empty());
    f.recorder.stop();
    wait_for("the end", || f.recorder.watching().is_none());
    // A second recording would open a new session; the fake gives one only, so this one is the whole story.
    assert_eq!(f.screen.commands.all().len(), 1);
    let _ = &f.screens;
}

/// Every byte under `folder`, to look for what must not be there.
fn every_file(folder: &std::path::Path) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(next).unwrap().flatten() {
            if entry.path().is_dir() {
                pending.push(entry.path());
            } else {
                found.push(std::fs::read(entry.path()).unwrap());
            }
        }
    }
    found
}

#[test]
fn a_picture_never_reaches_the_disk_in_the_clear() {
    let f = fixture(true, false, vec![Message::Look(slide()), Message::Picture(cut(1))]);
    wait_for("the picture", || !f.events.lock().unwrap().is_empty());
    f.recorder.stop();
    let (_, webp) = f.vault.picture(&f.meeting, 1).unwrap();
    let files = every_file(&f._folder.0);
    assert!(!files.is_empty());
    for bytes in &files {
        assert!(!bytes.windows(4).any(|window| window == b"RIFF"), "a WebP header is in a file");
        assert!(!bytes.windows(4).any(|window| window == b"WEBP"), "a WebP header is in a file");
        assert!(!bytes.windows(16).any(|window| window == &webp[..16]), "the picture is in a file");
        assert!(!bytes.windows(8).any(|window| window == &cut(1).rgba[..8]), "the pixels are in a file");
    }
}

#[test]
fn the_picture_scheme_answers_from_memory_with_no_store_and_only_the_main_window() {
    use super::protocol::{respond, SCHEME};
    use tauri::http::{header, StatusCode};
    let f = fixture(true, false, vec![Message::Look(slide()), Message::Picture(cut(1))]);
    wait_for("the picture", || !f.events.lock().unwrap().is_empty());
    f.recorder.stop();
    assert_eq!(SCHEME, "meeting-picture");
    let path = format!("/{}/1", f.meeting);
    let ok = respond(&f.vault, "main", &path);
    assert_eq!(ok.status(), StatusCode::OK);
    assert_eq!(ok.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(ok.headers()[header::CONTENT_TYPE], "image/webp");
    assert_eq!(ok.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(super::picture::decode(ok.body()).unwrap().2, cut(1).rgba);
    // Every refusal says no-store too, and says nothing of what exists.
    for (window, path, status) in [
        ("meeting-floating", path.as_str(), StatusCode::FORBIDDEN),
        ("remote-window", path.as_str(), StatusCode::FORBIDDEN),
        ("main", "/nothing", StatusCode::BAD_REQUEST),
        ("main", "/a/b/c", StatusCode::BAD_REQUEST),
        ("main", &format!("/{}/x", f.meeting), StatusCode::BAD_REQUEST),
        ("main", &format!("/{}/2", f.meeting), StatusCode::NOT_FOUND),
        ("main", "/0000000000000009/1", StatusCode::NOT_FOUND),
    ] {
        let refused = respond(&f.vault, window, path);
        assert_eq!(refused.status(), status, "{window} {path}");
        assert_eq!(refused.headers()[header::CACHE_CONTROL], "no-store");
        assert!(refused.body().is_empty());
    }
    // A locked vault answers as if the picture were not there.
    f.vault.lock();
    assert_eq!(respond(&f.vault, "main", &path).status(), StatusCode::NOT_FOUND);
}

#[test]
fn a_helper_that_keeps_failing_is_tried_less_often() {
    let waits: Vec<u64> = (1..=7).map(|failures| retry_after(failures).as_secs()).collect();
    assert_eq!(waits, vec![30, 60, 120, 240, 300, 300, 300]);
}
