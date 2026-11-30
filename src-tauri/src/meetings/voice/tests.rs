//! The reading of the person's voice with the fake capture and the fake model helper: only the microphone is heard, only
//! the voiceprint is kept, a reading with too little speech is not kept, and deleting removes it.

use super::*;
use crate::platform::{fake, Heard, ModelFiles, Voice};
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
    _folder: Folder,
}

/// A reading of `seconds` of microphone audio, in which the model finds `speech_ms` of speech.
fn fixture(seconds: usize, speech_ms: u64, access: MicrophoneAccess) -> Fixture {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let folder = Folder(std::env::temp_dir().join(format!("lw-voice-{}-{nanos}", std::process::id())));
    let system = fake::system();
    let vault = Arc::new(Vault::new(folder.0.join("meetings"), system.secrets, system.verification, system.session_activity));
    vault.unlock(false).unwrap();
    let step = SAMPLE_RATE as usize / 10;
    let mut messages = vec![Message::Event(Event::Ready), Message::Event(Event::Started)];
    for at in 0..seconds * 10 {
        // The meeting channel is never heard in a reading, but a stray frame of it must not count.
        messages.push(Message::Audio { channel: Channel::Meeting, at_ns: at as u64, samples: vec![0.9; step] });
        messages.push(Message::Audio { channel: Channel::Microphone, at_ns: at as u64, samples: vec![0.1; step] });
    }
    let audio = Arc::new(fake::MeetingAudio::scripted(messages));
    *audio.microphone.lock().unwrap() = access;
    let transcriber = Arc::new(fake::Transcriber::answering(move |_, _, _| {
        let mut embedding = vec![0.0; 8];
        embedding[3] = 1.0;
        Heard { phrases: vec![], voices: vec![Voice { id: 0, speech_ms, embedding }] }
    }));
    let enrollment = Enrollment::new(audio.clone(), transcriber.clone(), vault.clone(), null_files());
    Fixture { enrollment, vault, transcriber, audio, _folder: folder }
}

fn finish(f: &Fixture) -> Progress {
    for _ in 0..1000 {
        let progress = f.enrollment.progress();
        if matches!(progress.state, "done" | "failed" | "idle") && progress.state != "idle" {
            return progress;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("the reading did not end: {:?}", f.enrollment.progress());
}

#[test]
fn a_reading_keeps_only_the_voiceprint_and_hears_only_the_microphone() {
    let f = fixture(SECONDS, 20_000, MicrophoneAccess::Allowed);
    f.enrollment.start().unwrap();
    assert_eq!(finish(&f), Progress { state: "done", level: 0.0, seconds: 0.0, total: SECONDS, error: None });
    // The microphone alone was asked for, then stopped.
    assert_eq!(f.audio.commands.all(), vec![Command::Capture(Source::Microphone), Command::Stop]);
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
fn a_reading_with_too_little_speech_is_not_kept_and_asks_to_read_again() {
    let f = fixture(SECONDS, MIN_SPEECH_MS - 1, MicrophoneAccess::Allowed);
    f.enrollment.start().unwrap();
    let progress = finish(&f);
    assert_eq!((progress.state, progress.error), ("failed", Some(TOO_SHORT)));
    assert_eq!(f.vault.owner_voice().unwrap(), None);
    // The person can read again at once.
    assert!(f.enrollment.start().is_ok());
}

#[test]
fn the_microphone_is_asked_for_once_and_a_refusal_ends_the_reading_before_anything_is_heard() {
    let asked = fixture(SECONDS, 20_000, MicrophoneAccess::NotAsked);
    asked.enrollment.start().unwrap();
    assert_eq!(finish(&asked).state, "done");
    assert_eq!(asked.audio.asked.load(std::sync::atomic::Ordering::SeqCst), 1);

    let denied = fixture(SECONDS, 20_000, MicrophoneAccess::Denied);
    denied.enrollment.start().unwrap();
    let progress = finish(&denied);
    assert_eq!((progress.state, progress.error), ("failed", Some("meetingsMicrophoneDenied")));
    assert!(denied.audio.commands.all().is_empty() && denied.transcriber.enrolled.lock().unwrap().is_empty());
}

#[test]
fn a_reading_that_runs_refuses_a_second_one_and_can_be_cancelled() {
    // Audio that never reaches the end: 5 s of a 30 s reading.
    let f = fixture(5, 20_000, MicrophoneAccess::Allowed);
    f.enrollment.start().unwrap();
    assert_eq!(f.enrollment.start(), Err(BUSY));
    f.enrollment.cancel();
    for _ in 0..500 {
        if f.enrollment.progress().state == "idle" {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(f.enrollment.progress().state, "idle");
    assert!(f.transcriber.enrolled.lock().unwrap().is_empty(), "a cancelled reading is never measured");
    assert_eq!(f.vault.owner_voice().unwrap(), None);
}

#[test]
fn deleting_the_voice_removes_the_print_and_keeps_the_rest_of_the_library() {
    let f = fixture(SECONDS, 20_000, MicrophoneAccess::Allowed);
    f.vault.put_glossary(&["Laura".to_owned()]).unwrap();
    f.vault.put_voiceprint(None, &crate::meetings::vault::Voiceprint { id: "k1".into(), name: Some("Ana".into()), embedding: vec![1.0, 0.0] }).unwrap();
    f.enrollment.start().unwrap();
    assert_eq!(finish(&f).state, "done");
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
