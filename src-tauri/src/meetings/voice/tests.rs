//! The reading of the person's voice with the fake capture and the fake model helper: the input opens once for the whole
//! window, it listens from the first sound and shows the words it hears, only the microphone is heard, only the voiceprint
//! is kept, a reading with too little speech is not kept, the vault stays open, and deleting removes it.

use super::*;
use crate::meetings::settings::TranscriptionEngine;
use crate::platform::{fake, Heard, InputDevice, ModelFiles, Phrase, SpeechFiles, Voice};
use std::path::PathBuf;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn null_files() -> Files {
    Arc::new(|_, _| Ok(ModelFiles { speech: SpeechFiles::Whisper(crate::test_support::empty_file()), voice_segmentation: crate::test_support::empty_file(), voice_embedding: crate::test_support::empty_file(), voice_activity: crate::test_support::empty_file() }))
}

struct Fixture {
    enrollment: Arc<Enrollment>,
    vault: Arc<Vault>,
    transcriber: Arc<fake::Transcriber>,
    audio: Arc<fake::MeetingAudio>,
    activity: Arc<fake::SessionActivity>,
    _folder: Folder,
}

/// The words that the fake model hears in a quick reading.
const WORDS: &str = "buenos días a todos";

/// A window whose audio is `seconds` of microphone, in which the model finds `speech_ms` of speech and hears `WORDS`.
/// The audio waits (`hold`) until the test lets it play.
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
    let transcriber = Arc::new(fake::Transcriber::answering(move |_, _, voices| {
        if !voices {
            return Heard { phrases: vec![Phrase { start_ms: 0, end_ms: 1000, text: WORDS.into(), language: Some("es".into()), voice: None }], voices: vec![] };
        }
        let mut embedding = vec![0.0; 8];
        embedding[3] = 1.0;
        Heard { phrases: vec![], voices: vec![Voice { id: 0, speech_ms, embedding }] }
    }));
    let enrollment = Enrollment::new(audio.clone(), transcriber.clone(), vault.clone(), null_files(), Microphone::default());
    Fixture { enrollment, vault, transcriber, audio, activity, _folder: folder }
}

impl Fixture {
    fn open(&self, device: &str) {
        self.enrollment.open(device.into(), Language::Es, TranscriptionEngine::Whisper).unwrap();
    }

    fn play(&self) {
        self.audio.hold.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// Waits for a state, asking as the window does (which is also its heartbeat).
    fn until(&self, wanted: &str) -> Progress {
        self.wait(|progress| progress.state == wanted)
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

    /// Plays all the audio and waits until the window holds all of it.
    fn read_all(&self, seconds: usize) {
        self.play();
        self.wait(|progress| progress.seconds >= seconds.min(SECONDS) as f32);
    }
}

#[test]
fn a_reading_opens_the_input_once_keeps_only_the_voiceprint_and_hears_only_the_microphone() {
    let f = fixture(SECONDS, 20_000, MicrophoneAccess::Allowed);
    f.open("mic");
    f.until("ready");
    f.read_all(SECONDS);
    f.enrollment.finish();
    f.until("done");
    // One start for the whole window, one stop: polling and reading never set the input up again.
    assert_eq!(f.audio.commands.all(), vec![Command::Capture(Source::Microphone(Some("mic".into()))), Command::Stop]);
    // The model measured the latest 30 s of microphone audio (the stray frames of the meeting were left out).
    assert_eq!(*f.transcriber.enrolled.lock().unwrap(), vec![SECONDS * SAMPLE_RATE as usize]);
    // The vault holds the voiceprint, a unit vector of the model, and nothing else of the reading: no meeting, no known voice.
    let mut print = vec![0.0; 8];
    print[3] = 1.0;
    assert_eq!(f.vault.owner_voice().unwrap(), Some(print));
    assert!(f.vault.voiceprints(None).unwrap().is_empty());
    assert!(f.vault.list(&crate::meetings::model::Filter::default()).unwrap().meetings.is_empty());
}

#[test]
fn trying_the_microphone_needs_no_vault_hears_the_words_and_never_measures_or_keeps_a_voice() {
    let f = fixture(10, 20_000, MicrophoneAccess::Allowed);
    // The vault is locked: a test reads and writes nothing of it, so it opens all the same.
    f.vault.lock();
    f.enrollment.open_test("mic".into(), Language::Es, TranscriptionEngine::Whisper).unwrap();
    f.until("ready");
    f.play();
    let progress = f.wait(|progress| progress.heard_count >= 1);
    assert!(progress.heard.starts_with(WORDS));
    // A finish that arrives anyway (a stale view) is ignored: the model measures nothing and the vault gets no voiceprint.
    f.enrollment.finish();
    thread::sleep(Duration::from_millis(300));
    assert_eq!(f.enrollment.progress().state, "ready");
    assert!(f.transcriber.enrolled.lock().unwrap().is_empty());
    f.enrollment.close();
    f.until("idle");
    assert!(f.vault.state().locked);
}

#[test]
fn the_window_listens_from_the_first_sound_and_shows_the_words_of_the_last_seconds() {
    let f = fixture(10, 20_000, MicrophoneAccess::Allowed);
    f.open("mic");
    f.until("ready");
    // Two seconds come first and the rest after they were heard. A busy device could otherwise read all of it at once.
    f.audio.pass.store(40, std::sync::atomic::Ordering::SeqCst);
    f.wait(|progress| progress.heard_count >= 1);
    f.play();
    let progress = f.wait(|progress| progress.heard_count >= 2);
    assert!(progress.hearing, "the model is loaded");
    assert_eq!(progress.heard, format!("{WORDS}…"));
    // Each quick reading hears at most the last seconds, in the language of the text, and with no prompt.
    let glimpsed = f.transcriber.glimpsed.lock().unwrap().clone();
    assert!(glimpsed.iter().all(|&length| length >= SAMPLE_RATE as usize && length <= HEAR_SECONDS * SAMPLE_RATE as usize), "{glimpsed:?}");
    assert!(f.transcriber.prompts.lock().unwrap().iter().all(String::is_empty));
    // Listening keeps nothing: no measure, no voiceprint, until the reading ends.
    assert!(f.transcriber.enrolled.lock().unwrap().is_empty());
    assert_eq!(f.vault.owner_voice().unwrap(), None);
}

#[test]
fn many_polls_and_the_same_input_never_open_it_again() {
    let f = fixture(2, 20_000, MicrophoneAccess::Allowed);
    f.open("usb");
    f.play();
    f.until("ready");
    for _ in 0..30 {
        f.open("usb");
        f.enrollment.progress();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(f.audio.commands.all(), vec![Command::Capture(Source::Microphone(Some("usb".into())))]);
    // Another input is the one deliberate set-up.
    f.open("built-in");
    f.wait(|progress| progress.device.as_deref() == Some("built-in"));
    for _ in 0..30 {
        f.enrollment.progress();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(f.captures(), 2);
}

#[test]
fn closing_the_window_keeps_nothing() {
    let f = fixture(2, 20_000, MicrophoneAccess::Allowed);
    f.open("mic");
    f.play();
    f.until("ready");
    f.wait(|progress| progress.level > 0.0);
    f.enrollment.close();
    f.until("idle");
    assert!(f.transcriber.enrolled.lock().unwrap().is_empty());
    assert_eq!(f.enrollment.progress().heard, "");
    assert_eq!(f.audio.commands.all().last(), Some(&Command::Stop));
}

#[test]
fn the_inputs_reach_the_window_and_a_chosen_input_that_is_gone_says_so_and_opens_nothing() {
    let inputs = Message::Event(Event::Inputs(vec![InputDevice { id: "a".into(), name: "Built-in".into() }, InputDevice { id: "b".into(), name: "USB".into() }]));
    let gone = Message::Event(Event::Failed(Channel::Microphone, INPUT_GONE));
    let f = fixture_with(1, 20_000, MicrophoneAccess::Allowed, vec![inputs, gone]);
    f.open("b");
    f.play();
    let now = f.wait(|progress| progress.gone);
    assert_eq!(now.inputs.len(), 2);
    assert_eq!(now.inputs[1], Input { id: "b".into(), name: "USB".into() });
    assert!(now.device.is_none());
    // Nothing opened again: the default is never assumed.
    assert_eq!(f.audio.commands.all(), vec![Command::Capture(Source::Microphone(Some("b".into())))]);
}

#[test]
fn starting_over_drops_the_audio_and_the_words_and_keeps_the_input_open() {
    let f = fixture(12, 20_000, MicrophoneAccess::Allowed);
    f.open("mic");
    f.until("ready");
    f.read_all(12);
    f.wait(|progress| !progress.heard.is_empty());
    f.enrollment.cancel();
    let progress = f.wait(|progress| progress.heard.is_empty() && progress.seconds == 0.0);
    assert_eq!(progress.state, "ready");
    assert!(f.transcriber.enrolled.lock().unwrap().is_empty(), "a reading that starts over is never measured");
    assert_eq!(f.vault.owner_voice().unwrap(), None);
    assert_eq!(f.captures(), 1, "starting over keeps the input open");
}

#[test]
fn a_reading_with_too_little_speech_is_not_kept_and_asks_to_read_again() {
    let f = fixture(SECONDS, MIN_SPEECH_MS - 1, MicrophoneAccess::Allowed);
    f.open("mic");
    f.until("ready");
    f.read_all(SECONDS);
    f.enrollment.finish();
    let progress = f.wait(|progress| progress.error.is_some());
    assert_eq!((progress.state, progress.error), ("ready", Some(TOO_SHORT)));
    assert_eq!(f.vault.owner_voice().unwrap(), None);
    assert_eq!(f.captures(), 1, "the input stays open for the next reading");
    // The measure took the audio: the next reading starts from nothing, with no old words.
    assert_eq!((progress.seconds, progress.heard.as_str()), (0.0, ""));
}

#[test]
fn the_microphone_is_asked_for_once_and_a_refusal_ends_the_window_before_anything_is_heard() {
    let asked = fixture(SECONDS, 20_000, MicrophoneAccess::NotAsked);
    asked.open("mic");
    asked.play();
    asked.until("ready");
    assert_eq!(asked.audio.asked.load(std::sync::atomic::Ordering::SeqCst), 1);

    let denied = fixture(SECONDS, 20_000, MicrophoneAccess::Denied);
    denied.open("mic");
    let progress = denied.until("failed");
    assert_eq!(progress.error, Some("meetingsMicrophoneDenied"));
    assert!(denied.audio.commands.all().is_empty() && denied.transcriber.enrolled.lock().unwrap().is_empty());
}

#[test]
fn a_window_that_stops_asking_closes_the_microphone() {
    let f = fixture(2, 20_000, MicrophoneAccess::Allowed);
    f.open("mic");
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
    f.vault.put_voiceprint(None, &crate::meetings::vault::Voiceprint { id: "k1".into(), name: Some("Ana".into()), embedding: vec![1.0, 0.0], ..Default::default() }).unwrap();
    f.open("mic");
    f.until("ready");
    f.read_all(SECONDS);
    f.enrollment.finish();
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
    let mut enrollment = Enrollment::new(audio.clone(), transcriber, vault, null_files(), Microphone::default());
    Arc::get_mut(&mut enrollment).unwrap().first_audio_wait = Duration::ZERO;
    enrollment.open("iphone".into(), Language::Es, TranscriptionEngine::Whisper).unwrap();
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
fn the_vault_stays_open_while_the_window_listens_and_the_input_stays_open_while_it_is_measured() {
    let f = fixture(SECONDS, 20_000, MicrophoneAccess::Allowed);
    f.open("iphone");
    f.until("ready");
    // The screen locks while the person reads: the window keeps the vault open until its voiceprint is kept.
    f.activity.locked.store(true, std::sync::atomic::Ordering::SeqCst);
    f.vault.tick(true, crate::meetings::settings::Relock::Idle10);
    assert!(!f.vault.state().locked);
    f.read_all(SECONDS);
    f.enrollment.finish();
    f.until("done");
    assert!(f.vault.owner_voice().unwrap().is_some());
    // One set-up of the input for the reading and the measure, then the window lets the vault lock.
    assert_eq!(f.audio.commands.all(), vec![Command::Capture(Source::Microphone(Some("iphone".into()))), Command::Stop]);
    f.vault.tick(true, crate::meetings::settings::Relock::Idle10);
    assert!(f.vault.state().locked);
}

#[test]
fn enrollment_and_recording_take_the_same_exclusive_microphone() {
    let f = fixture(2, 20_000, MicrophoneAccess::Allowed);
    let guard = f.enrollment.microphone.acquire().unwrap();
    assert_eq!(f.enrollment.open("mic".into(), Language::Es, TranscriptionEngine::Whisper).unwrap_err(), crate::meetings::recorder::BUSY);
    assert!(f.audio.commands.all().is_empty());
    drop(guard);
    f.open("mic");
    f.until("ready");
    assert!(f.enrollment.microphone.acquire().is_err());
    f.enrollment.close();
    f.until("idle");
    assert!(f.enrollment.microphone.acquire().is_ok());
}
