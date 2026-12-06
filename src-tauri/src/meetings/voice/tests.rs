//! The reading of the person's voice with the fake capture and the fake model helper: the input opens once for the whole
//! window, only the microphone is heard, only the voiceprint is kept, a reading with too little speech is not kept, and
//! deleting removes it.

use super::*;
use crate::platform::{fake, Heard, InputDevice, ModelFiles, Voice};
use std::{fs::File, path::PathBuf};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn null_files() -> Files {
    Arc::new(|| Ok(ModelFiles { speech: File::open("/dev/null").unwrap(), voice_segmentation: File::open("/dev/null").unwrap(), voice_embedding: File::open("/dev/null").unwrap(), voice_activity: File::open("/dev/null").unwrap() }))
}

struct Fixture {
    enrollment: Arc<Enrollment>,
    vault: Arc<Vault>,
    transcriber: Arc<fake::Transcriber>,
    audio: Arc<fake::MeetingAudio>,
    activity: Arc<fake::SessionActivity>,
    _folder: Folder,
}

/// A window whose audio is `seconds` of microphone, in which the model finds `speech_ms` of speech. The audio waits
/// (`hold`) until the test lets it play.
fn fixture(seconds: usize, speech_ms: u64, access: MicrophoneAccess) -> Fixture {
    fixture_with(seconds, speech_ms, access, vec![])
}

fn fixture_with(seconds: usize, speech_ms: u64, access: MicrophoneAccess, first: Vec<Message>) -> Fixture {
    let folder = Folder(crate::test_support::fresh_path("lw-voice"));
    let system = fake::system();
    let activity = Arc::new(fake::SessionActivity::default());
    let vault = Arc::new(Vault::new(folder.0.join("meetings"), system.secrets, system.verification, activity.clone()));
    vault.unlock(false).unwrap();
    let step = SAMPLE_RATE as usize / 10;
    // The first sound of the input (silence) comes even while the audio is held: it makes the input ready.
    let mut messages = vec![Message::Event(Event::Ready), Message::Event(Event::Started), Message::Audio { channel: Channel::Microphone, at_ns: 0, samples: vec![0.0; step] }];
    messages.extend(first);
    for at in 0..seconds * 10 {
        // The meeting channel is never heard in a reading, but a stray frame of it must not count.
        messages.push(Message::Audio { channel: Channel::Meeting, at_ns: at as u64, samples: vec![0.9; step] });
        messages.push(Message::Audio { channel: Channel::Microphone, at_ns: at as u64, samples: vec![0.1; step] });
    }
    let audio = Arc::new(fake::MeetingAudio::scripted(messages));
    audio.hold.store(true, std::sync::atomic::Ordering::SeqCst);
    audio.pass.store(1, std::sync::atomic::Ordering::SeqCst);
    *audio.microphone.lock().unwrap() = access;
    let transcriber = Arc::new(fake::Transcriber::answering(move |_, _, _| {
        let mut embedding = vec![0.0; 8];
        embedding[3] = 1.0;
        Heard { phrases: vec![], voices: vec![Voice { id: 0, speech_ms, embedding }] }
    }));
    let enrollment = Enrollment::new(audio.clone(), transcriber.clone(), vault.clone(), null_files());
    Fixture { enrollment, vault, transcriber, audio, activity, _folder: folder }
}

impl Fixture {
    fn play(&self) {
        self.audio.hold.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// Waits for a state, asking as the window does (which is also its heartbeat).
    fn until(&self, wanted: &str) -> Progress {
        let bound = std::time::Instant::now() + crate::test_support::WAIT_BOUND;
        while std::time::Instant::now() < bound {
            let progress = self.enrollment.progress();
            if progress.state == wanted {
                return progress;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("never reached {wanted}: {:?}", self.enrollment.progress());
    }

    /// Waits until `check` holds for the progress.
    fn wait(&self, check: impl Fn(&Progress) -> bool) -> Progress {
        let bound = std::time::Instant::now() + crate::test_support::WAIT_BOUND;
        while std::time::Instant::now() < bound {
            let progress = self.enrollment.progress();
            if check(&progress) {
                return progress;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("never reached: {:?}", self.enrollment.progress());
    }

    fn captures(&self) -> usize {
        self.audio.commands.all().iter().filter(|command| matches!(command, Command::Capture(_))).count()
    }
}

#[test]
fn a_reading_opens_the_input_once_keeps_only_the_voiceprint_and_hears_only_the_microphone() {
    let f = fixture(SECONDS, 20_000, MicrophoneAccess::Allowed);
    f.enrollment.open("mic".into()).unwrap();
    f.until("ready");
    f.enrollment.start().unwrap();
    f.until("recording");
    f.play();
    f.until("done");
    // One start for the whole window, one stop: polling and reading never set the input up again.
    assert_eq!(f.audio.commands.all(), vec![Command::Capture(Source::Microphone(Some("mic".into()))), Command::Stop]);
    // The model measured exactly the microphone audio of the reading (the stray frame of the meeting was left out).
    assert_eq!(*f.transcriber.enrolled.lock().unwrap(), vec![SECONDS * SAMPLE_RATE as usize]);
    // The vault holds the voiceprint, a unit vector of the model, and nothing else of the reading: no meeting, no known voice.
    let mut print = vec![0.0; 8];
    print[3] = 1.0;
    assert_eq!(f.vault.owner_voice().unwrap(), Some(print));
    assert!(f.vault.voiceprints(None).unwrap().is_empty());
    assert!(f.vault.list(&crate::meetings::model::Filter::default()).unwrap().meetings.is_empty());
}

#[test]
fn many_polls_and_the_same_input_never_open_it_again() {
    let f = fixture(2, 20_000, MicrophoneAccess::Allowed);
    f.enrollment.open("usb".into()).unwrap();
    f.play();
    f.until("ready");
    for _ in 0..30 {
        f.enrollment.open("usb".into()).unwrap();
        f.enrollment.progress();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(f.audio.commands.all(), vec![Command::Capture(Source::Microphone(Some("usb".into())))]);
    // Another input is the one deliberate set-up.
    f.enrollment.open("built-in".into()).unwrap();
    f.wait(|progress| progress.device.as_deref() == Some("built-in"));
    for _ in 0..30 {
        f.enrollment.progress();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(f.captures(), 2);
}

#[test]
fn the_level_shows_before_a_reading_starts_and_nothing_is_kept() {
    let f = fixture(2, 20_000, MicrophoneAccess::Allowed);
    f.enrollment.open("mic".into()).unwrap();
    f.play();
    f.until("ready");
    f.wait(|progress| progress.level > 0.0);
    assert_eq!(f.enrollment.progress().seconds, 0.0);
    f.enrollment.close();
    f.until("idle");
    assert!(f.transcriber.enrolled.lock().unwrap().is_empty());
    assert_eq!(f.audio.commands.all().last(), Some(&Command::Stop));
}

#[test]
fn the_inputs_reach_the_window_and_a_chosen_input_that_is_gone_says_so_and_opens_nothing() {
    let inputs = Message::Event(Event::Inputs(vec![InputDevice { id: "a".into(), name: "Built-in".into() }, InputDevice { id: "b".into(), name: "USB".into() }]));
    let gone = Message::Event(Event::Failed(Channel::Microphone, INPUT_GONE));
    let f = fixture_with(1, 20_000, MicrophoneAccess::Allowed, vec![inputs, gone]);
    f.enrollment.open("b".into()).unwrap();
    f.play();
    let now = f.wait(|progress| progress.gone);
    assert_eq!(now.inputs.len(), 2);
    assert_eq!(now.inputs[1], Input { id: "b".into(), name: "USB".into() });
    assert!(now.device.is_none());
    // Nothing opened again: the default is never assumed.
    assert_eq!(f.audio.commands.all(), vec![Command::Capture(Source::Microphone(Some("b".into())))]);
}

#[test]
fn a_reading_ends_early_only_with_enough_speech_and_cancelling_drops_it() {
    // 5 s of speech: not enough to finish.
    let f = fixture(5, 20_000, MicrophoneAccess::Allowed);
    f.enrollment.open("mic".into()).unwrap();
    f.until("ready");
    f.enrollment.start().unwrap();
    f.until("recording");
    f.play();
    f.wait(|progress| progress.speech >= 4.9);
    f.enrollment.finish();
    thread::sleep(Duration::from_millis(300));
    assert_eq!(f.enrollment.progress().state, "recording", "5 s of speech is not enough");
    f.enrollment.cancel();
    f.until("ready");
    assert!(f.transcriber.enrolled.lock().unwrap().is_empty(), "a cancelled reading is never measured");
    assert_eq!(f.vault.owner_voice().unwrap(), None);
    assert_eq!(f.captures(), 1, "cancelling keeps the input open");

    // 12 s of speech: enough, and the person ends it.
    let g = fixture(12, 20_000, MicrophoneAccess::Allowed);
    g.enrollment.open("mic".into()).unwrap();
    g.until("ready");
    g.enrollment.start().unwrap();
    g.until("recording");
    g.play();
    g.wait(|progress| progress.speech >= 10.0);
    g.enrollment.finish();
    g.until("done");
    let measured = g.transcriber.enrolled.lock().unwrap().clone();
    assert_eq!(measured.len(), 1);
    assert!(measured[0] >= 10 * SAMPLE_RATE as usize && measured[0] <= 12 * SAMPLE_RATE as usize);
}

#[test]
fn a_reading_with_too_little_speech_is_not_kept_and_asks_to_read_again() {
    let f = fixture(SECONDS, MIN_SPEECH_MS - 1, MicrophoneAccess::Allowed);
    f.enrollment.open("mic".into()).unwrap();
    f.until("ready");
    f.enrollment.start().unwrap();
    f.until("recording");
    f.play();
    let progress = f.wait(|progress| progress.error.is_some());
    assert_eq!((progress.state, progress.error), ("ready", Some(TOO_SHORT)));
    assert_eq!(f.vault.owner_voice().unwrap(), None);
    assert_eq!(f.captures(), 1, "the input stays open for the next reading");
    // The person can read again at once.
    assert!(f.enrollment.start().is_ok());
}

#[test]
fn the_microphone_is_asked_for_once_and_a_refusal_ends_the_window_before_anything_is_heard() {
    let asked = fixture(SECONDS, 20_000, MicrophoneAccess::NotAsked);
    asked.enrollment.open("mic".into()).unwrap();
    asked.play();
    asked.until("ready");
    assert_eq!(asked.audio.asked.load(std::sync::atomic::Ordering::SeqCst), 1);

    let denied = fixture(SECONDS, 20_000, MicrophoneAccess::Denied);
    denied.enrollment.open("mic".into()).unwrap();
    let progress = denied.until("failed");
    assert_eq!(progress.error, Some("meetingsMicrophoneDenied"));
    assert!(denied.audio.commands.all().is_empty() && denied.transcriber.enrolled.lock().unwrap().is_empty());
    // A window that is closed has nothing to start.
    assert_eq!(denied.enrollment.start(), Err(CLOSED));
}

#[test]
fn a_window_that_stops_asking_closes_the_microphone() {
    let f = fixture(2, 20_000, MicrophoneAccess::Allowed);
    f.enrollment.open("mic".into()).unwrap();
    f.play();
    f.until("ready");
    thread::sleep(HEARTBEAT * 3);
    assert_eq!(f.enrollment.progress().state, "idle");
    assert_eq!(f.audio.commands.all().last(), Some(&Command::Stop));
}

#[test]
fn deleting_the_voice_removes_the_print_and_keeps_the_rest_of_the_library() {
    let f = fixture(SECONDS, 20_000, MicrophoneAccess::Allowed);
    f.vault.put_glossary(&["Laura".to_owned()]).unwrap();
    f.vault.put_voiceprint(None, &crate::meetings::vault::Voiceprint { id: "k1".into(), name: Some("Ana".into()), embedding: vec![1.0, 0.0] }).unwrap();
    f.enrollment.open("mic".into()).unwrap();
    f.until("ready");
    f.enrollment.start().unwrap();
    f.until("recording");
    f.play();
    f.until("done");
    assert!(f.vault.owner_voice().unwrap().is_some());
    f.vault.delete_owner_voice().unwrap();
    assert_eq!(f.vault.owner_voice().unwrap(), None);
    assert_eq!(f.vault.glossary().unwrap(), vec!["Laura".to_owned()], "the words stay");
    assert_eq!(f.vault.voiceprints(None).unwrap().len(), 1, "the known voices stay");
    // Deleting a known voice does not take the person's own voice or the words with it.
    f.vault.put_owner_voice(&[0.0, 1.0]).unwrap();
    f.vault.delete_known_voice("k1").unwrap();
    assert!(f.vault.owner_voice().unwrap().is_some());
    assert_eq!(f.vault.glossary().unwrap(), vec!["Laura".to_owned()]);
}

#[test]
fn listing_the_inputs_opens_no_input_and_hears_nothing() {
    let inputs = Message::Event(Event::Inputs(vec![InputDevice { id: "a".into(), name: "Built-in".into() }, InputDevice { id: "b".into(), name: "USB".into() }]));
    let f = fixture_with(1, 20_000, MicrophoneAccess::Allowed, vec![inputs]);
    let list = f.enrollment.inputs().unwrap();
    assert_eq!(list, vec![Input { id: "a".into(), name: "Built-in".into() }, Input { id: "b".into(), name: "USB".into() }]);
    assert!(f.audio.commands.all().is_empty());
    assert_eq!(f.audio.asked.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn an_input_connects_until_it_gives_sound_and_one_that_gives_none_says_so() {
    // Started is not ready: the window connects until the first sound.
    let audio = Arc::new(fake::MeetingAudio::scripted(vec![Message::Event(Event::Ready), Message::Event(Event::Started)]));
    let folder = Folder(crate::test_support::fresh_path("lw-voice"));
    let system = fake::system();
    let vault = Arc::new(Vault::new(folder.0.join("meetings"), system.secrets, system.verification, system.session_activity));
    vault.unlock(false).unwrap();
    let transcriber = Arc::new(fake::Transcriber::answering(|_, _, _| Heard { phrases: vec![], voices: vec![] }));
    let mut enrollment = Enrollment::new(audio.clone(), transcriber, vault, null_files());
    Arc::get_mut(&mut enrollment).unwrap().first_audio_wait = Duration::ZERO;
    enrollment.open("iphone".into()).unwrap();
    let bound = std::time::Instant::now() + crate::test_support::WAIT_BOUND;
    let mut seen = Vec::new();
    while std::time::Instant::now() < bound {
        let progress = enrollment.progress();
        if seen.last() != Some(&progress.state) {
            seen.push(progress.state);
        }
        if progress.state == "failed" {
            assert_eq!(progress.error, Some(NO_SOUND));
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(seen.last(), Some(&"failed"));
    assert!(!seen.contains(&"ready"), "an input with no sound is never ready: {seen:?}");
}

#[test]
fn the_vault_stays_open_from_a_reading_to_its_voiceprint_and_the_input_stays_open_while_it_is_measured() {
    let f = fixture(SECONDS, 20_000, MicrophoneAccess::Allowed);
    f.enrollment.open("iphone".into()).unwrap();
    f.until("ready");
    f.enrollment.start().unwrap();
    f.until("recording");
    // The screen locks while the person reads: the reading keeps the vault open until its voiceprint is kept.
    f.activity.locked.store(true, std::sync::atomic::Ordering::SeqCst);
    f.vault.tick(true, crate::meetings::settings::Relock::Idle10);
    assert!(!f.vault.state().locked);
    f.play();
    f.until("done");
    assert!(f.vault.owner_voice().unwrap().is_some());
    // One set-up of the input for the reading and the measure, then the window lets the vault lock.
    assert_eq!(f.audio.commands.all(), vec![Command::Capture(Source::Microphone(Some("iphone".into()))), Command::Stop]);
    f.vault.tick(true, crate::meetings::settings::Relock::Idle10);
    assert!(f.vault.state().locked);
}
