//! "Tu voz": the person reads a short text to the microphone, and this device keeps how their voice sounds, so a later
//! meeting labels what they say "Tú" on any channel (`transcribe::voices::identify`), also when several people share one
//! room microphone.
//!
//! - Only the microphone is heard (`Source::Microphone`: the capture helper starts no tap), on the input that the person
//!   picks (never assumed to be the default), and the microphone permission is asked as a recording does.
//! - The window opens the microphone once and keeps it open, so the person sees the level of the input they picked before
//!   they start (`open`), and it closes with the window (`close`). The input is opened once for the whole window: only a
//!   deliberate change (another input, a new reading after a measure) sets it up again, never a poll. The view polls
//!   `progress` while its window is open, which is also the heartbeat: a window that stops asking closes the microphone.
//! - The audio waits in memory for the whole reading. The sandboxed model helper cuts the speech out of it, measures it in
//!   windows, and answers one voiceprint (the average) and how much speech there was (`Listening::enroll`). The audio is
//!   dropped as soon as the answer comes, or the reading fails or is cancelled.
//! - A reading with too little speech is not kept: the person is asked to read again.
//! - The voiceprint goes encrypted into the vault (`Vault::put_owner_voice`), never to the disk in plain and never off
//!   the device. Nothing else of the reading is kept: no audio, no text, no log with content.

use super::{transcribe::Files, vault::Vault};
use crate::platform::{Channel, Code, Command, Event, InputDevice, MeetingAudio, Message, MicrophoneAccess, Source, Transcriber, SAMPLE_RATE};
use serde::Serialize;
use std::{
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

/// How long the person reads, in seconds, and the most the model helper takes in one request (30 s).
pub const SECONDS: usize = 30;
/// The least speech that makes a voiceprint worth keeping, in milliseconds.
pub const MIN_SPEECH_MS: u64 = 10_000;
/// How long the list of inputs may take.
const LIST_WAIT: Duration = Duration::from_secs(3);
/// A microphone that gives no audio in this time is not working. A phone used as a microphone takes about 6 s to
/// connect the first time (the system changes its format several times), so the wait leaves it room.
const FIRST_AUDIO_WAIT: Duration = Duration::from_secs(20);
/// A window that asks nothing for this long is gone: the microphone closes.
const HEARTBEAT: Duration = if cfg!(test) { Duration::from_millis(600) } else { Duration::from_secs(10) };
/// A piece of audio whose level is above this counts as speech for the "enough" mark (the model decides for real).
const SPEAKING: f32 = 0.015;

pub const BUSY: Code = "meetingVoiceBusy";
pub const TOO_SHORT: Code = "meetingVoiceTooShort";
pub const NO_INPUT: Code = "meetingVoiceNoInput";
const DENIED: Code = "meetingsMicrophoneDenied";
const FAILED: Code = "meetingAudioFailed";
/// The input opened and gave no sound at all.
pub const NO_SOUND: Code = "meetingVoiceNoSound";
const INPUT_GONE: Code = "meetingVoiceInputGone";
const CLOSED: Code = "meetingVoiceClosed";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Input {
    pub id: String,
    pub name: String,
}

/// What the window shows. `state` is `idle` (closed), `asking` (the system asks for the microphone), `connecting` (the
/// input is set up and has given no sound yet), `ready` (the input gives sound, its level shows, nothing is kept), `recording`, `working` (the model measures the voice), `done` or `failed`
/// (the microphone cannot be used: `error` is a message key). A reading that ends without a voiceprint (too little speech)
/// goes back to `ready` with its `error`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub state: &'static str,
    /// How loud the voice is now, `0.0..=1.0`.
    pub level: f32,
    /// Seconds recorded, and how many of them hold speech.
    pub seconds: f32,
    pub speech: f32,
    pub total: usize,
    /// The seconds of speech that the reading needs.
    pub enough: usize,
    pub error: Option<Code>,
    /// The inputs that can record, and the one in use (`None`: none chosen, nothing open).
    pub inputs: Vec<Input>,
    pub device: Option<String>,
    /// The input the person chose is gone, so nothing is open until they choose another.
    pub gone: bool,
}

impl Progress {
    fn new(state: &'static str) -> Self {
        Self { state, level: 0.0, seconds: 0.0, speech: 0.0, total: SECONDS, enough: (MIN_SPEECH_MS / 1000) as usize, error: None, inputs: Vec::new(), device: None, gone: false }
    }

    /// The same window in another state: the inputs and the choice stay.
    fn then(&self, state: &'static str) -> Self {
        Self { inputs: self.inputs.clone(), device: self.device.clone(), ..Self::new(state) }
    }
}

/// What the view asked for, which the listening thread takes in turn.
#[derive(Default)]
struct Control {
    running: bool,
    device: Option<String>,
    device_changed: bool,
    begin: bool,
    finish: bool,
    discard: bool,
    close: bool,
    beat: Option<Instant>,
}

pub struct Enrollment {
    audio: Arc<dyn MeetingAudio>,
    transcriber: Arc<dyn Transcriber>,
    vault: Arc<Vault>,
    files: Files,
    progress: Mutex<Progress>,
    control: Mutex<Control>,
    first_audio_wait: Duration,
}

impl Enrollment {
    pub fn new(audio: Arc<dyn MeetingAudio>, transcriber: Arc<dyn Transcriber>, vault: Arc<Vault>, files: Files) -> Arc<Self> {
        Arc::new(Self { audio, transcriber, vault, files, progress: Mutex::new(Progress::new("idle")), control: Mutex::new(Control::default()), first_audio_wait: FIRST_AUDIO_WAIT })
    }

    /// The progress. Asking is the heartbeat of the window.
    pub fn progress(&self) -> Progress {
        self.control.lock().unwrap().beat = Some(Instant::now());
        self.progress.lock().unwrap().clone()
    }

    /// The inputs that can record, with none opened: the session only watches (it starts no capture), so no audio is
    /// heard and no microphone indicator lights. The caller has checked that no recording runs.
    pub fn inputs(&self) -> Result<Vec<Input>, Code> {
        let session = self.audio.open()?;
        let until = Instant::now() + LIST_WAIT;
        while Instant::now() < until {
            match session.receive(Duration::from_millis(50)) {
                Some(Message::Event(Event::Inputs(list))) => return Ok(list.into_iter().map(|InputDevice { id, name }| Input { id, name }).collect()),
                Some(Message::Ended) => break,
                _ => {}
            }
        }
        Err(FAILED)
    }

    /// Opens the microphone of the window on `device`, or changes the input of one that is open. The input is the
    /// person's choice, never the system's default. The caller has checked that no recording runs and that the vault opens.
    pub fn open(self: &Arc<Self>, device: String) -> Result<(), Code> {
        let device = Some(device);
        let mut control = self.control.lock().unwrap();
        control.beat = Some(Instant::now());
        if control.running {
            if control.device != device {
                control.device = device;
                control.device_changed = true;
            }
            return Ok(());
        }
        *control = Control { running: true, device: device.clone(), beat: control.beat, ..Control::default() };
        *self.progress.lock().unwrap() = Progress { device, ..Progress::new("asking") };
        drop(control);
        let this = self.clone();
        thread::Builder::new()
            .name("meeting-enroll".into())
            .spawn(move || {
                let result = this.run();
                let mut progress = this.progress.lock().unwrap();
                *progress = match result {
                    Ok(()) => progress.then("done"),
                    // A window that closed is not an error.
                    Err("canceled") => Progress::new("idle"),
                    Err(code) => Progress { error: Some(code), ..progress.then("failed") },
                };
                drop(progress);
                this.control.lock().unwrap().running = false;
            })
            .map_err(|_| FAILED)?;
        Ok(())
    }

    /// Begins a reading on the open microphone.
    pub fn start(&self) -> Result<(), Code> {
        let mut control = self.control.lock().unwrap();
        if !control.running {
            return Err(CLOSED);
        }
        control.begin = true;
        Ok(())
    }

    /// Ends the reading early (once there is enough speech), and measures it.
    pub fn finish(&self) {
        self.control.lock().unwrap().finish = true;
    }

    /// Drops a reading that runs: nothing of it is kept, and the microphone stays open.
    pub fn cancel(&self) {
        self.control.lock().unwrap().discard = true;
    }

    /// Closes the microphone and ends everything of the window.
    pub fn close(&self) {
        self.control.lock().unwrap().close = true;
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
        let target = SECONDS * SAMPLE_RATE as usize;
        let rate = SAMPLE_RATE as f32;
        let mut samples: Vec<f32> = Vec::with_capacity(target);
        let mut speech = 0usize;
        let mut recording = false;
        // Whether the input is open, and since when without a sound.
        let mut capturing = false;
        let mut waiting = Instant::now();
        let mut heard = false;
        // The vault stays open from the start of a reading until its voiceprint is kept: a lock in between (the screen
        // locks, or the idle time ends) would lose the reading.
        let mut hold = None;
        // The model measures on its own thread, so the input stays open meanwhile: a phone used as a microphone would
        // connect again after a pause, and a reading that was too short starts again at once.
        std::thread::scope(|scope| {
            let mut measuring: Option<std::thread::ScopedJoinHandle<'_, Result<(), Code>>> = None;
            loop {
                let (close, device, discard, begin, finish) = {
                    let mut control = self.control.lock().unwrap();
                    let stale = control.beat.is_none_or(|beat| beat.elapsed() > HEARTBEAT);
                    let device = std::mem::take(&mut control.device_changed).then(|| control.device.clone());
                    (control.close || stale, device, std::mem::take(&mut control.discard), std::mem::take(&mut control.begin), std::mem::take(&mut control.finish))
                };
                if close {
                    let _ = session.send(Command::Stop);
                    return Err("canceled");
                }
                if measuring.as_ref().is_some_and(|measure| measure.is_finished()) {
                    let outcome = measuring.take().map_or(Err(FAILED), |measure| measure.join().unwrap_or(Err(FAILED)));
                    hold = None;
                    match outcome {
                        Ok(()) => {
                            let _ = session.send(Command::Stop);
                            return Ok(());
                        }
                        // The person can read again at once, on the input that is still open.
                        Err(code) => self.set(|progress| *progress = Progress { error: Some(code), ..progress.then("ready") }),
                    }
                }
                if let Some(device) = device {
                    // The person picked another input: the one deliberate set-up of it.
                    self.set(|progress| {
                        progress.device = device;
                        progress.gone = false;
                    });
                    capturing = false;
                }
                // Without a chosen input nothing is opened: the default is never assumed.
                let chosen = self.progress.lock().unwrap().device.clone();
                if !capturing && chosen.is_some() {
                    session.send(Command::Capture(Source::Microphone(chosen)))?;
                    capturing = true;
                    heard = false;
                    waiting = Instant::now();
                    // Ready only once the input gives sound: the window says it connects until then.
                    if !recording {
                        self.set(|progress| progress.state = "connecting");
                    }
                }
                if discard && recording {
                    recording = false;
                    hold = None;
                    samples.clear();
                    speech = 0;
                    self.set(|progress| *progress = progress.then("ready"));
                }
                if begin && capturing && !recording && self.progress.lock().unwrap().state == "ready" {
                    samples.clear();
                    speech = 0;
                    recording = true;
                    hold = Some(self.vault.recording());
                    self.set(|progress| {
                        progress.state = "recording";
                        progress.error = None;
                        progress.seconds = 0.0;
                        progress.speech = 0.0;
                    });
                }
                let enough = speech as u64 * 1000 / u64::from(SAMPLE_RATE) >= MIN_SPEECH_MS;
                if recording && (samples.len() >= target || (finish && enough)) {
                    self.set(|progress| {
                        progress.state = "working";
                        progress.level = 0.0;
                    });
                    // The audio goes with this measure: it is dropped as soon as the model has measured it, or has failed to.
                    let reading = std::mem::take(&mut samples);
                    measuring = Some(scope.spawn(move || self.measure(&reading)));
                    speech = 0;
                    recording = false;
                    continue;
                }
                match session.receive(Duration::from_millis(100)) {
                    Some(Message::Audio { channel: Channel::Microphone, samples: piece, .. }) => {
                        heard = true;
                        let energy = (piece.iter().map(|x| x * x).sum::<f32>() / piece.len().max(1) as f32).sqrt();
                        if recording {
                            let room = target - samples.len();
                            samples.extend_from_slice(&piece[..piece.len().min(room)]);
                            if energy > SPEAKING {
                                speech += piece.len().min(room);
                            }
                        }
                        self.set(|progress| {
                            progress.level = (energy * 8.0).min(1.0);
                            if recording {
                                progress.seconds = samples.len() as f32 / rate;
                                progress.speech = speech as f32 / rate;
                            } else if matches!(progress.state, "asking" | "connecting") {
                                progress.state = "ready";
                            }
                        });
                    }
                    Some(Message::Event(Event::Inputs(list))) => self.set(|progress| progress.inputs = list.into_iter().map(|InputDevice { id, name }| Input { id, name }).collect()),
                    Some(Message::Event(Event::Failed(Channel::Microphone, INPUT_GONE))) => {
                        // The input that was chosen is gone: say so and open nothing, never another one by guess.
                        capturing = false;
                        recording = false;
                        samples.clear();
                        speech = 0;
                        self.set(|progress| {
                            progress.device = None;
                            progress.gone = true;
                            progress.state = "ready";
                        });
                    }
                    Some(Message::Event(Event::Failed(Channel::Microphone, code))) => return Err(code),
                    Some(Message::Ended) => return Err(FAILED),
                    _ if capturing && !heard && waiting.elapsed() > self.first_audio_wait => return Err(NO_SOUND),
                    _ => {}
                }
            }
        })
    }

    /// The model measures the reading, and the vault keeps the voiceprint.
    fn measure(&self, samples: &[f32]) -> Result<(), Code> {
        let voice = {
            let mut listening = self.transcriber.open((self.files)()?)?;
            listening.enroll(samples)?
        };
        if voice.speech_ms < MIN_SPEECH_MS || voice.embedding.is_empty() {
            return Err(TOO_SHORT);
        }
        self.vault.put_owner_voice(&voice.embedding)
    }
}

#[cfg(test)]
mod tests;
