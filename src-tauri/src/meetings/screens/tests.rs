//! The watcher of the meeting window against a recording with the fake audio and a fake window: pictures only of shared
//! content, names only as sightings, nothing without the settings, and nothing in the clear.

use super::*;
use crate::{
    meetings::{detect, naming::Naming, transcribe, vault::Segment},
    platform::{
        fake::{self, MeetingAudio},
        meeting_screen::{Analysis, Rect, Text, Thumb},
        Source,
    },
};
use std::{collections::HashMap, path::PathBuf};

/// What the engine says of each frame in a test: a frame that is not named is clearly shared content in `STAGE`.
pub(crate) type Answers = HashMap<u64, super::Seen>;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) struct Fixture {
    screens: Arc<Screens>,
    pub(crate) recorder: Arc<Recorder>,
    pub(crate) vault: Arc<Vault>,
    naming: Arc<Naming>,
    screen: Arc<fake::MeetingScreen>,
    events: Arc<Mutex<Vec<Event>>>,
    /// The statuses that the view heard, in order.
    statuses: Arc<Mutex<Vec<Status>>>,
    warnings: Arc<Mutex<Vec<Code>>>,
    pub(crate) meeting: String,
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
    fixture_with(shared_screens, propose_names, script, None)
}

/// The same, with the answer of the store of models (`None`: no models, no complaint).
fn fixture_with(shared_screens: bool, propose_names: bool, script: Vec<Message>, models: Option<Code>) -> Fixture {
    prepared(shared_screens, propose_names, script, Some(Answers::new()), models, Arc::new(MeetingAudio::default()), |_, _| {})
}

fn prepared(
    shared_screens: bool,
    propose_names: bool,
    script: Vec<Message>,
    // `None`: no engine of shared screens is chosen.
    answers: Option<Answers>,
    models: Option<Code>,
    audio: Arc<MeetingAudio>,
    prepare: impl FnOnce(&Recorder, Arc<Vault>),
) -> Fixture {
    let folder = Folder(crate::test_support::fresh_path("lw-screens"));
    let system = fake::system();
    let vault = Arc::new(Vault::new(folder.0.join("meetings"), system.secrets, system.verification, system.session_activity));
    let recorder = Recorder::new(audio, vault.clone());
    prepare(&recorder, vault.clone());
    use crate::meetings::settings::{Engine, Plan, Profile};
    let engine = if answers.is_some() { Engine::Plan { plan: Plan::Copilot, model: None } } else { Engine::Unset };
    let (slides, answers) = (Profile { engine, effort: None }, answers.unwrap_or_default());
    let settings = Settings { shared_screens, propose_names, require_touch_id: false, slides: slides.clone(), ..Settings::default() };
    recorder.set_settings(Arc::new(move || settings.clone()));
    let naming = Naming::new(vault.clone());
    let app = if matches!(script.first(), Some(Message::Event(ScreenEvent::Window(Layout::Teams)))) { "teams" } else { "zoom" };
    let screen = Arc::new(fake::MeetingScreen::scripted(script));
    let screens = Screens::start(screen.clone(), recorder.clone(), vault.clone(), naming.clone());
    screens.set_analyze_every(Duration::ZERO);
    screens.set_again_after(AGAIN);
    if let Some(code) = models {
        screens.set_models(Arc::new(move || Err(code)));
    }
    // The engine answers at once, before the window's next message: the order of a test is the order of its script.
    screens.set_eyes(Arc::new(move |_, glance, reply| reply(answers.get(&glance.frame).cloned().unwrap_or(Ok(Some(Analysis { shared: true, people: false, rect: Some(STAGE) }))))));
    let reading = Settings { shared_screens, propose_names, slides, ..Settings::default() };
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
    let program = detect::KNOWN.iter().find(|known| known.key == app).unwrap();
    let meeting = recorder.start(Source::Apps(program.ids()), Some(program)).unwrap().id;
    Fixture { screens, recorder, vault, naming, screen, events, statuses, warnings, meeting, _folder: folder }
}

pub(crate) fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + crate::test_support::WAIT_BOUND;
    while !done() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// A small frame of a window: dark, with a slide whose blocks follow `seed`. Another seed is another slide.
fn thumb(frame: u64, seed: u32) -> Thumb {
    let (width, height) = (64u32, 36u32);
    let mut rgba = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let on = (y >= 8 && (4..60).contains(&x)) && ((x / 7) * (seed + 3) + (y / 5) * (seed * 5 + 1)).is_multiple_of(3);
            let value = if y >= 8 && (4..60).contains(&x) { if on { 30 } else { 240 } } else { 40 };
            rgba.extend([value, value, value, 255]);
        }
    }
    Thumb { frame, width, height, rgba }
}

/// The frame that the adapter shows the engine (its faces covered).
pub(crate) fn glance(frame: u64) -> Message {
    Message::Glance(Picture { frame, width: 4, height: 2, rgba: vec![128; 32] })
}

/// The frame for the engine and the face gate for `frame`. The engine's answer comes from the fixture's `Answers`.
fn answers(frame: u64, scores: Option<Vec<f32>>) -> Vec<Message> {
    vec![glance(frame), Message::Event(ScreenEvent::Faces { frame, scores })]
}

/// The wait before a lost frame is looked at again, in these tests: longer than a script takes to play.
const AGAIN: Duration = Duration::from_millis(250);
const STAGE: Rect = Rect { x: 0.05, y: 0.22, w: 0.9, h: 0.76 };

fn keeps(f: &Fixture) -> Vec<u64> {
    f.screen.commands.all().iter().filter_map(|command| if let Command::Keep { frame, .. } = command { Some(*frame) } else { None }).collect()
}

#[test]
fn the_call_window_names_the_meeting() {
    let script = vec![Message::Event(ScreenEvent::Ready), Message::Event(ScreenEvent::Call { open: true, title: Some("Weekly sync".into()), windows: vec![] }), Message::Event(ScreenEvent::Call { open: false, title: None, windows: vec![] })];
    let f = fixture(true, false, script);
    wait_for("the proposal", || f.vault.read(&f.meeting).unwrap().item.suggested_title.is_some());
    assert_eq!(f.vault.read(&f.meeting).unwrap().item.suggested_title.as_deref(), Some("Weekly sync"));
}

#[test]
fn a_slide_becomes_one_encrypted_webp_picture_at_its_moment_and_the_view_hears_of_it() {
    let mut script = vec![Message::Event(ScreenEvent::Ready), Message::Event(ScreenEvent::Window(Layout::Zoom)), Message::Frame(thumb(1, 1))];
    script.extend(answers(1, Some(vec![])));
    script.push(Message::Picture(cut(1)));
    let f = fixture(true, false, script);
    wait_for("the picture", || !f.events.lock().unwrap().is_empty());
    let Event::Picture { meeting, picture } = f.events.lock().unwrap()[0].clone() else { panic!("a picture") };
    assert_eq!(meeting, f.meeting);
    // The status line heard that the window of Zoom is followed.
    assert!(f.statuses.lock().unwrap().iter().any(|status| matches!(status, Status::Following { app: Some("zoom"), .. })));
    // No reason is left once there is a picture.
    wait_for("the reason to go", || f.screens.status(&f.meeting) == Status::Following { app: Some("zoom"), why: None });
    assert_eq!(f.vault.read(&f.meeting).unwrap().no_pictures, None);
    assert_eq!((picture.id, picture.width, picture.height, picture.mime.as_str()), (1, 4, 2, "image/webp"));
    // The commands: the watch, the analysis of the changed frame, the face gate on the model's box, and the cut of that box.
    let commands = f.screen.commands.all();
    assert!(matches!(&commands[0], Command::Watch { apps, browsers, pictures: true } if apps.iter().any(|app| app == "us.zoom.xos") && browsers.is_empty()), "{commands:?}");
    assert_eq!(commands[1], Command::Analyze { frame: 1 });
    assert_eq!(commands[2], Command::Screen { frame: 1, rect: STAGE });
    assert_eq!(commands[3], Command::Keep { frame: 1, rect: STAGE });
    // The vault holds it sealed, and it reads back as the pixels that were cut.
    let (info, bytes) = f.vault.picture(&f.meeting, 1).unwrap();
    assert_eq!(info, picture);
    let (w, h, rgba) = super::picture::decode(&bytes).unwrap();
    assert_eq!((w, h, rgba), (4, 2, cut(1).rgba));
    assert_eq!(f.vault.read(&f.meeting).unwrap().pictures, vec![picture]);
    f.recorder.stop();
}

#[test]
fn an_answer_that_is_not_a_clear_yes_never_cuts_a_picture() {
    // Each frame is another slide; each one ends at a different step: no answer, not shared, people in it, a bad box,
    // a face, a doubtful face, no gate. Then one clear frame.
    let said = Answers::from([
        (1, Ok(None)),
        (2, Ok(Some(Analysis { shared: false, people: false, rect: None }))),
        (3, Ok(Some(Analysis { shared: true, people: true, rect: Some(STAGE) }))),
        (4, Ok(Some(Analysis { shared: true, people: false, rect: Some(Rect::new(0.5, 0.5, 0.9, 0.9)) }))),
    ]);
    let mut script = Vec::new();
    for frame in 1..=4u64 {
        script.push(Message::Frame(thumb(frame, frame as u32)));
        script.push(glance(frame));
    }
    for (frame, scores) in [(5u64, Some(vec![0.9])), (6, Some(vec![0.31])), (7, None)] {
        script.push(Message::Frame(thumb(frame, frame as u32)));
        script.extend(answers(frame, scores));
    }
    script.push(Message::Frame(thumb(8, 8)));
    script.extend(answers(8, Some(vec![0.1])));
    script.push(Message::Picture(cut(8)));
    let f = prepared(true, false, script, Some(said), None, Arc::new(MeetingAudio::default()), |_, _| {});
    wait_for("the one picture", || !f.events.lock().unwrap().is_empty());
    assert_eq!(keeps(&f), vec![8], "only the frame that was clearly shared content with no face was cut");
    assert_eq!(f.vault.read(&f.meeting).unwrap().pictures.len(), 1);
    f.recorder.stop();
}

#[test]
fn a_window_that_did_not_change_is_not_analyzed_and_a_same_slide_is_not_kept_twice() {
    // Frame 2 is frame 1 again (a ring or a cursor changed nothing of the picture); frame 3 is another slide.
    let mut script = vec![Message::Frame(thumb(1, 1))];
    script.extend(answers(1, Some(vec![])));
    script.push(Message::Picture(cut(1)));
    script.push(Message::Frame(thumb(2, 1)));
    script.push(Message::Frame(thumb(3, 2)));
    script.extend(answers(3, Some(vec![])));
    script.push(Message::Picture(cut(3)));
    let f = fixture(true, false, script);
    wait_for("two pictures", || f.events.lock().unwrap().len() == 2);
    let analyzed: Vec<u64> = f.screen.commands.all().iter().filter_map(|command| if let Command::Analyze { frame } = command { Some(*frame) } else { None }).collect();
    assert_eq!(analyzed, vec![1, 3], "the unchanged window was not sent to the model");
    assert_eq!(keeps(&f), vec![1, 3]);
    f.recorder.stop();
}

#[test]
fn the_names_read_on_the_window_are_votes_and_the_frames_are_not_kept() {
    let tile = Rect::new(0.34, 0.05, 0.32, 0.30);
    let reading = || Look { frame: 0, layout: Layout::Zoom, width: 4, height: 2, faces: Vec::new(), tiles: Vec::new(), texts: vec![text("Laura Méndez", 0.36, 0.31)], highlight: Some(tile) };
    let f = fixture(false, true, vec![Message::Event(ScreenEvent::Window(Layout::Zoom)), Message::Look(reading()), Message::Look(reading()), Message::Look(reading())]);
    // The transcript says that v1 talks all the while.
    f.naming.heard(&transcribe::Event::Segments { meeting: f.meeting.clone(), segments: vec![Segment { id: 1, start_ms: 0, end_ms: 600_000, speaker: Some("v1".into()), text: "hola".into(), tentative: false, model: None }] });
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
fn a_window_that_the_person_chose_is_forgotten_with_the_recording_or_when_they_choose_again() {
    let f = fixture(false, true, Vec::new());
    let screens = |f: &Fixture| f.screens.status(&f.meeting);
    wait_for("the first watch", || !f.screen.commands.all().is_empty());
    assert!(!f.screens.choose_window(), "this system finds the window by itself");
    f.screen.asks.store(true, std::sync::atomic::Ordering::SeqCst);
    f.screen.then(vec![Message::Event(ScreenEvent::Denied)]);
    assert!(f.screens.choose_window());
    wait_for("the refusal", || screens(&f) == Status::Denied);
    wait_for("the warning", || *f.warnings.lock().unwrap() == [NOT_CHOSEN]);
    let before = f.screen.forgotten.all().len();
    f.screen.then(vec![Message::Event(ScreenEvent::Window(Layout::Meet))]);
    assert!(f.screens.choose_window());
    // At once, and not after the wait of a session that failed.
    wait_for("the window", || matches!(screens(&f), Status::Following { app: Some("meet"), .. }));
    assert_eq!(f.screen.forgotten.all().len(), before + 1);
    f.recorder.stop();
    wait_for("the end", || f.screen.forgotten.all().len() == before + 2);
}

#[test]
fn missing_screen_models_are_told_once_and_the_session_still_opens() {
    let f = fixture_with(true, false, Vec::new(), Some(crate::meetings::models::MISSING));
    wait_for("the warning", || !f.warnings.lock().unwrap().is_empty());
    assert_eq!(f.warnings.lock().unwrap().as_slice(), ["meetingsScreenModelsMissing"]);
    wait_for("the watch", || f.screen.commands.all().iter().any(|command| matches!(command, Command::Watch { pictures: true, .. })));
    // Without the setting there is nothing to download, so there is no complaint either.
    let quiet = fixture_with(false, true, Vec::new(), Some(crate::meetings::models::MISSING));
    wait_for("the watch", || !quiet.screen.commands.all().is_empty());
    assert!(quiet.warnings.lock().unwrap().is_empty());
}

/// Play the native model test's decoded meeting into the watcher. The last marker is a barrier:
/// no check races a frame that the watcher has not processed yet.
pub(crate) fn check_video(mut script: Vec<Message>, answers: Answers, expected: Picture, audio: Arc<MeetingAudio>, prepare: impl FnOnce(&Recorder, Arc<Vault>)) -> Fixture {
    script.push(Message::Event(ScreenEvent::Call { open: true, title: Some("End of video".into()), windows: vec![] }));
    let f = prepared(true, false, script, Some(answers), None, audio, prepare);
    wait_for("the end of the video", || f.vault.read(&f.meeting).unwrap().item.suggested_title.as_deref() == Some("End of video"));
    let commands = f.screen.commands.all();
    let analyzed: Vec<_> = commands.iter().filter_map(|c| if let Command::Analyze { frame } = c { Some(*frame) } else { None }).collect();
    assert_eq!(analyzed, [1, 3, 4], "the duplicate should not reach the model");
    assert!(commands.iter().any(|c| matches!(c, Command::Screen { frame: 3, .. })), "the face gate was exercised");
    assert_eq!(keeps(&f), [expected.frame], "only the slide can be kept");
    assert_eq!(f.vault.read(&f.meeting).unwrap().pictures.len(), 1);
    let (_, bytes) = f.vault.picture(&f.meeting, 1).unwrap();
    let (width, height, rgba) = super::picture::decode(&bytes).unwrap();
    assert_eq!((width, height), (expected.width, expected.height));
    assert!(rgba == expected.rgba, "the vault must return the exact cut");
    f
}

#[test]
fn an_engine_that_fails_is_said_once_and_without_an_engine_no_frame_is_judged() {
    // Two frames the engine fails on, then a clear one: the person hears of the failure once, and the clear one is kept.
    let mut script = Vec::new();
    for frame in 1..=2u64 {
        script.push(Message::Frame(thumb(frame, frame as u32)));
        script.push(glance(frame));
    }
    script.push(Message::Frame(thumb(3, 3)));
    script.extend(answers(3, Some(vec![])));
    script.push(Message::Picture(cut(3)));
    let failing = Answers::from([(1, Err(super::look::FAILED)), (2, Err(super::look::FAILED))]);
    let f = prepared(true, false, script, Some(failing), None, Arc::new(MeetingAudio::default()), |_, _| {});
    wait_for("the picture", || !f.events.lock().unwrap().is_empty());
    assert_eq!(f.warnings.lock().unwrap().as_slice(), [super::look::FAILED]);
    assert_eq!(keeps(&f), vec![3]);
    f.recorder.stop();
    // No engine: said once, the window is watched without frames, and none is analyzed.
    let script = vec![Message::Frame(thumb(1, 1)), glance(1)];
    let f = prepared(true, false, script, None, None, Arc::new(MeetingAudio::default()), |_, _| {});
    wait_for("the warning", || !f.warnings.lock().unwrap().is_empty());
    assert_eq!(f.warnings.lock().unwrap().as_slice(), [super::NO_ENGINE]);
    thread::sleep(Duration::from_millis(200));
    let commands = f.screen.commands.all();
    assert!(matches!(&commands[0], Command::Watch { pictures: false, .. }), "{commands:?}");
    assert!(!commands.iter().any(|command| matches!(command, Command::Analyze { .. })));
    f.recorder.stop();
}

fn analyzed(f: &Fixture) -> Vec<u64> {
    f.screen.commands.all().iter().filter_map(|command| if let Command::Analyze { frame } = command { Some(*frame) } else { None }).collect()
}

/// A fixture whose engine answers the first asks with `said`, in order, and then with clear shared content. The window shows the
/// frame again for each ask, as the real adapter does.
fn retried(said: Vec<Seen>, script: Vec<Message>) -> Fixture {
    let f = prepared(true, false, vec![Message::Event(ScreenEvent::Window(Layout::Teams))], Some(Answers::new()), None, Arc::new(MeetingAudio::default()), |_, _| {});
    let said = Mutex::new(std::collections::VecDeque::from(said));
    f.screens.set_eyes(Arc::new(move |_, _, reply| reply(said.lock().unwrap().pop_front().unwrap_or(Ok(Some(Analysis { shared: true, people: false, rect: Some(STAGE) }))))));
    wait_for("the watch", || !f.screen.commands.all().is_empty());
    f.screen.feed(script);
    f
}

#[test]
fn a_slide_that_nobody_moves_is_kept_after_the_engine_failed_on_it() {
    // One frame only, as a still window gives. The engine fails twice, and answers the third time.
    let mut script = vec![Message::Frame(thumb(1, 1)), glance(1), glance(1)];
    script.extend(answers(1, Some(vec![])));
    script.push(Message::Picture(cut(1)));
    let f = retried(vec![Err(look::FAILED), Err(look::FAILED)], script);
    wait_for("the reason", || f.vault.read(&f.meeting).unwrap().no_pictures.as_deref() == Some("engine"));
    wait_for("the picture", || !f.events.lock().unwrap().is_empty());
    assert_eq!(analyzed(&f), [1, 1, 1]);
    wait_for("the reason to go", || f.vault.read(&f.meeting).unwrap().no_pictures.is_none());
    assert_eq!(f.warnings.lock().unwrap().as_slice(), [look::FAILED], "said once");
    f.recorder.stop();
}

#[test]
fn a_window_that_changed_its_size_under_a_frame_is_looked_at_again() {
    // The platform no longer has frame 1. The new stream shows the same slide as frame 2, which alone would not be a change.
    let mut script = vec![Message::Frame(thumb(1, 1)), Message::Event(ScreenEvent::Dropped(1)), Message::Frame(thumb(2, 1))];
    script.extend(answers(2, Some(vec![])));
    script.push(Message::Picture(cut(2)));
    let f = retried(Vec::new(), script);
    wait_for("the picture", || !f.events.lock().unwrap().is_empty());
    assert_eq!(analyzed(&f), [1, 2]);
    f.recorder.stop();
}

#[test]
fn an_unclear_answer_is_asked_for_again_twice_and_then_the_window_is_left_until_it_changes() {
    let f = retried(vec![Ok(None), Ok(None), Ok(None)], vec![Message::Frame(thumb(1, 1)), glance(1), glance(1), glance(1)]);
    wait_for("three looks", || analyzed(&f).len() == 3);
    thread::sleep(AGAIN * 5);
    assert_eq!(analyzed(&f).len(), 3);
    assert_eq!(f.vault.read(&f.meeting).unwrap().no_pictures.as_deref(), Some("unclear"));
    // Another slide starts anew.
    let mut script = vec![Message::Frame(thumb(2, 2))];
    script.extend(answers(2, Some(vec![])));
    script.push(Message::Picture(cut(2)));
    f.screen.feed(script);
    wait_for("the picture", || !f.events.lock().unwrap().is_empty());
    f.recorder.stop();
}

#[test]
fn a_clear_no_is_not_asked_again_and_its_reason_stays_in_the_meeting() {
    for (said, scores, why) in [
        (Analysis { shared: false, people: false, rect: None }, None, "nobody"),
        (Analysis { shared: true, people: true, rect: Some(STAGE) }, None, "people"),
        (Analysis { shared: true, people: false, rect: Some(STAGE) }, Some(vec![0.9]), "people"),
    ] {
        let script = if scores.is_some() { answers(1, scores) } else { vec![glance(1)] };
        let f = retried(vec![Ok(Some(said))], [vec![Message::Frame(thumb(1, 1))], script].concat());
        wait_for(why, || f.vault.read(&f.meeting).unwrap().no_pictures.as_deref() == Some(why));
        // The meeting keeps the reason just before the views get it.
        wait_for("the reason in the views", || f.screens.status(&f.meeting) == Status::Following { app: Some("teams"), why: Some(why) });
        thread::sleep(AGAIN * 2);
        assert_eq!(analyzed(&f), [1]);
        f.recorder.stop();
        assert_eq!(f.vault.read(&f.meeting).unwrap().no_pictures.as_deref(), Some(why), "it stays when the recording ends");
    }
}

#[test]
fn a_pause_never_makes_a_new_picture_take_the_place_of_an_earlier_one() {
    let slide = |frame: u64, seed: u32| {
        let mut script = vec![Message::Event(ScreenEvent::Window(Layout::Zoom)), Message::Frame(thumb(frame, seed))];
        script.extend(answers(frame, Some(vec![])));
        script.push(Message::Picture(cut(frame)));
        script
    };
    let f = fixture(true, false, slide(1, 1));
    wait_for("the first picture", || f.events.lock().unwrap().len() == 1);
    f.screen.then(slide(2, 2));
    f.recorder.pause(true).unwrap();
    wait_for("the pause", || f.screens.status(&f.meeting) == Status::Paused);
    f.recorder.pause(false).unwrap();
    wait_for("the second picture", || f.events.lock().unwrap().len() == 2);
    let ids: Vec<u64> = f.vault.read(&f.meeting).unwrap().pictures.iter().map(|picture| picture.id).collect();
    assert_eq!(ids, [1, 2], "both pictures are in the meeting");
    f.recorder.stop();
}
