//! "Tu voz": the person reads a short text to the microphone, and this device keeps how their voice sounds, so a later
//! meeting labels what they say "Tú" on any channel (`transcribe::voices::identify`), also when several people share one
//! room microphone.
//!
//! - Only the microphone is heard (`Source::Microphone`: the capture helper starts no tap), through the same capture path
//!   and the same input device as a recording, and the microphone permission is asked the same way.
//! - The audio waits in memory for the whole reading. The sandboxed model helper cuts the speech out of it, measures it in
//!   windows, and answers one voiceprint (the average) and how much speech there was (`Listening::enroll`). The audio is
//!   dropped as soon as the answer comes, or the reading fails or is cancelled.
//! - A reading with too little speech is not kept: the person is asked to read again.
//! - The voiceprint goes encrypted into the vault (`Vault::put_owner_voice`), never to the disk in plain and never off
//!   the device. Nothing else of the reading is kept: no audio, no text, no log with content.
//!
//! The view polls `progress` while its window is open (the level of the voice, the seconds, and how it ended).

use super::{transcribe::Files, vault::Vault};
use crate::platform::{Channel, Code, Command, Event, MeetingAudio, Message, MicrophoneAccess, Source, Transcriber, SAMPLE_RATE};
use serde::Serialize;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// How long the person reads, in seconds, and the most the model helper takes in one request (30 s).
pub const SECONDS: usize = 30;
/// The least speech that makes a voiceprint worth keeping, in milliseconds.
pub const MIN_SPEECH_MS: u64 = 10_000;
/// A microphone that gives no audio in this time is not working.
const FIRST_AUDIO_WAIT: Duration = Duration::from_secs(8);

pub const BUSY: Code = "meetingVoiceBusy";
pub const TOO_SHORT: Code = "meetingVoiceTooShort";
const DENIED: Code = "meetingsMicrophoneDenied";
const FAILED: Code = "meetingAudioFailed";

/// What the window shows. `state` is `idle`, `asking` (the system asks for the microphone), `listening`, `working` (the
/// model measures the voice), `done` or `failed` (with `error`, a message key).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub state: &'static str,
    /// How loud the voice is now, `0.0..=1.0`.
    pub level: f32,
    pub seconds: f32,
    pub total: usize,
    pub error: Option<Code>,
}

impl Progress {
    fn new(state: &'static str) -> Self {
        Self { state, level: 0.0, seconds: 0.0, total: SECONDS, error: None }
    }
}

pub struct Enrollment {
    audio: Arc<dyn MeetingAudio>,
    transcriber: Arc<dyn Transcriber>,
    vault: Arc<Vault>,
    files: Files,
    progress: Mutex<Progress>,
    cancel: AtomicBool,
}

impl Enrollment {
    pub fn new(audio: Arc<dyn MeetingAudio>, transcriber: Arc<dyn Transcriber>, vault: Arc<Vault>, files: Files) -> Arc<Self> {
        Arc::new(Self { audio, transcriber, vault, files, progress: Mutex::new(Progress::new("idle")), cancel: AtomicBool::new(false) })
    }

    pub fn progress(&self) -> Progress {
        self.progress.lock().unwrap().clone()
    }

    /// Starts a reading in the background. The caller has checked that no recording runs and that the vault opens.
    pub fn start(self: &Arc<Self>) -> Result<(), Code> {
        let mut progress = self.progress.lock().unwrap();
        if matches!(progress.state, "asking" | "listening" | "working") {
            return Err(BUSY);
        }
        *progress = Progress::new("asking");
        self.cancel.store(false, Ordering::Release);
        drop(progress);
        let this = self.clone();
        thread::Builder::new()
            .name("meeting-enroll".into())
            .spawn(move || {
                let result = this.run();
                *this.progress.lock().unwrap() = match result {
                    Ok(()) => Progress::new("done"),
                    // A reading that the person cancelled is not an error.
                    Err("canceled") => Progress::new("idle"),
                    Err(code) => Progress { error: Some(code), ..Progress::new("failed") },
                };
            })
            .map_err(|_| FAILED)?;
        Ok(())
    }

    /// Stops a reading that listens. One that is already measuring ends by itself.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    fn set(&self, change: impl FnOnce(&mut Progress)) {
        change(&mut self.progress.lock().unwrap());
    }

    fn run(&self) -> Result<(), Code> {
        // The permission belongs to this program, which starts the capture helper: the system asks from here.
        if self.audio.microphone_access() == MicrophoneAccess::NotAsked {
            self.audio.request_microphone();
        }
        if self.audio.microphone_access() == MicrophoneAccess::Denied {
            return Err(DENIED);
        }
        let session = self.audio.open()?;
        session.send(Command::Capture(Source::Microphone))?;
        self.set(|progress| progress.state = "listening");
        let target = SECONDS * SAMPLE_RATE as usize;
        let mut samples: Vec<f32> = Vec::with_capacity(target);
        let began = Instant::now();
        while samples.len() < target {
            if self.cancel.load(Ordering::Acquire) {
                let _ = session.send(Command::Stop);
                return Err("canceled");
            }
            match session.receive(Duration::from_millis(100)) {
                Some(Message::Audio { channel: Channel::Microphone, samples: heard, .. }) => {
                    let energy = (heard.iter().map(|x| x * x).sum::<f32>() / heard.len().max(1) as f32).sqrt();
                    samples.extend_from_slice(&heard);
                    samples.truncate(target);
                    let seconds = samples.len() as f32 / SAMPLE_RATE as f32;
                    self.set(|progress| {
                        progress.level = (energy * 8.0).min(1.0);
                        progress.seconds = seconds;
                    });
                }
                Some(Message::Event(Event::Failed(Channel::Microphone, code))) => return Err(code),
                Some(Message::Ended) => return Err(FAILED),
                _ if samples.is_empty() && began.elapsed() > FIRST_AUDIO_WAIT => return Err(FAILED),
                _ => {}
            }
        }
        let _ = session.send(Command::Stop);
        drop(session);
        self.set(|progress| {
            progress.state = "working";
            progress.level = 0.0;
        });
        // The audio goes with this function: it is dropped as soon as the model has measured it, or has failed to.
        let voice = {
            let mut listening = self.transcriber.open((self.files)()?)?;
            listening.enroll(&samples)?
        };
        drop(samples);
        if voice.speech_ms < MIN_SPEECH_MS || voice.embedding.is_empty() {
            return Err(TOO_SHORT);
        }
        self.vault.put_owner_voice(&voice.embedding)
    }
}

#[cfg(test)]
mod tests;
