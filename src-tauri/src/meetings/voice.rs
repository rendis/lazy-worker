//! "Tu voz": the person reads a short text to the microphone, and this device keeps how their voice sounds, so a later
//! meeting labels what they say "Tú" on any channel (`transcribe::voices::identify`), also when several people share one
//! room microphone.
//!
//! - Only the microphone is heard (`Source::Microphone`: the capture helper starts no tap), on the input that the person
//!   picks (never assumed to be the default), and the microphone permission is asked as a recording does.
//! - The window opens the microphone once and keeps it open (`open`), and it closes with the window (`close`). The input
//!   is opened once for the whole window: only a deliberate change (another input) sets it up again, never a poll. The view
//!   polls `progress` while its window is open, which is also the heartbeat: a window that stops asking closes it.
//! - There is no start: from the first sound the window listens, and the speech model reads the last seconds quickly
//!   (`Listening::hear_now`) every moment, so the view marks the words of the text that it hears and ends the reading by
//!   itself when it hears the end (`finish`). The audio of the last `SECONDS` waits in memory; the same model session then
//!   cuts the speech out of it, measures it, and answers one voiceprint and how much speech there was (`Listening::enroll`).
//!   The audio and the words heard are dropped as soon as the answer comes, or the window starts over or closes.
//! - A reading with too little speech is not kept: the person is asked to read again.
//! - The window needs an open vault, which it keeps open until it closes (`Vault::recording`), so the voiceprint always
//!   has somewhere to go. The voiceprint goes encrypted into the vault (`Vault::put_owner_voice`), never to the disk in
//!   plain and never off the device. Nothing else of the reading is kept: no audio, no text, no log with content.

use super::{recorder::Microphone, settings::TranscriptionEngine, vault::Vault};
use crate::platform::{Channel, Code, Command, Event, InputDevice, Language, Listening, MeetingAudio, Message, MicrophoneAccess, Source, Transcriber, Voice, SAMPLE_RATE};
use serde::Serialize;
use std::{
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

type Files = Arc<dyn Fn(TranscriptionEngine, Language) -> Result<crate::platform::ModelFiles, Code> + Send + Sync>;

/// The most audio a reading keeps, in seconds: the latest, and the most the model helper takes in one request (30 s).
pub const SECONDS: usize = 30;
/// The least speech that makes a voiceprint worth keeping, in milliseconds.
pub const MIN_SPEECH_MS: u64 = 10_000;
/// How much of the latest audio a quick reading hears, in seconds: the words just said, with room for the slowest.
const HEAR_SECONDS: usize = 6;
/// How much new audio comes between two quick readings, in samples (0.7 s): the marks follow the voice closely, and a
/// reading takes far less than this on the Macs that run Meetings.
const HEAR_EVERY: usize = SAMPLE_RATE as usize * 7 / 10;
/// How long the list of inputs may take.
const LIST_WAIT: Duration = Duration::from_secs(3);
/// A microphone that gives no audio in this time is not working. A phone used as a microphone takes about 6 s to
/// connect the first time (the system changes its format several times), so the wait leaves it room.
const FIRST_AUDIO_WAIT: Duration = Duration::from_secs(20);
/// A window that asks nothing for this long is gone: the microphone closes.
const HEARTBEAT: Duration = if cfg!(test) { Duration::from_millis(600) } else { Duration::from_secs(10) };

pub const BUSY: Code = "meetingVoiceBusy";
pub const TOO_SHORT: Code = "meetingVoiceTooShort";
pub const NO_INPUT: Code = "meetingVoiceNoInput";
const DENIED: Code = "meetingsMicrophoneDenied";
const FAILED: Code = "meetingAudioFailed";
/// The input opened and gave no sound at all.
pub const NO_SOUND: Code = "meetingVoiceNoSound";
const INPUT_GONE: Code = "meetingVoiceInputGone";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Input {
    pub id: String,
    pub name: String,
}

/// What the window shows. `state` is `idle` (closed), `asking` (the system asks for the microphone), `connecting` (the
/// input is set up and has given no sound yet), `ready` (the input gives sound: the window listens, and `heard` holds the
/// words of the last seconds), `working` (the model measures the voice), `done` or `failed` (the microphone cannot be
/// used: `error` is a message key). A reading that ends without a voiceprint (too little speech) goes back to `ready`
/// with its `error`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub state: &'static str,
    /// How loud the voice is now, `0.0..=1.0`.
    pub level: f32,
    /// Seconds of audio that a measure would take now (at most `SECONDS`).
    pub seconds: f32,
    /// The words of the latest quick reading, and how many readings there were since the window listens again
    /// (`heard_count`), so the view knows a new one from the same words. Provisional: never kept.
    pub heard: String,
    pub heard_count: u32,
    /// Whether the speech model is loaded, so the words can show.
    pub hearing: bool,
    pub error: Option<Code>,
    /// The inputs that can record, and the one in use (`None`: none chosen, nothing open).
    pub inputs: Vec<Input>,
    pub device: Option<String>,
    /// The input the person chose is gone, so nothing is open until they choose another.
    pub gone: bool,
}

impl Progress {
    fn new(state: &'static str) -> Self {
        Self { state, level: 0.0, seconds: 0.0, heard: String::new(), heard_count: 0, hearing: false, error: None, inputs: Vec::new(), device: None, gone: false }
    }

    /// The same window in another state: the inputs, the choice and the loaded model stay.
    fn then(&self, state: &'static str) -> Self {
        Self { inputs: self.inputs.clone(), device: self.device.clone(), hearing: self.hearing, ..Self::new(state) }
    }
}

/// What the view asked for, which the listening thread takes in turn.
#[derive(Default)]
struct Control {
    running: bool,
    device: Option<String>,
    device_changed: bool,
    language: Language,
    finish: bool,
    discard: bool,
    close: bool,
    beat: Option<Instant>,
    /// "Try the microphone": the window listens and shows the words, but never measures or keeps a voice and never holds the vault.
    test: bool,
}

/// What a job of the model answers, with the session it borrowed.
enum Answer {
    Heard(Result<String, Code>),
    Measured(Result<Voice, Code>),
}

type Job<'scope> = thread::ScopedJoinHandle<'scope, (Box<dyn Listening>, Answer)>;

pub struct Enrollment {
    microphone: Microphone,
    audio: Arc<dyn MeetingAudio>,
    transcriber: Arc<dyn Transcriber>,
    vault: Arc<Vault>,
    files: Files,
    progress: Mutex<Progress>,
    control: Mutex<Control>,
    first_audio_wait: Duration,
}

impl Enrollment {
    pub fn new(audio: Arc<dyn MeetingAudio>, transcriber: Arc<dyn Transcriber>, vault: Arc<Vault>, files: Files, microphone: Microphone) -> Arc<Self> {
        Arc::new(Self { audio, transcriber, vault, files, microphone, progress: Mutex::new(Progress::new("idle")), control: Mutex::new(Control::default()), first_audio_wait: FIRST_AUDIO_WAIT })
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

    /// Opens the microphone of the window on `device`, or changes the input of one that is open, and listens for the
    /// words of `language` (the language of the text). The input is the person's choice, never the system's default. The
    /// caller has checked that no recording runs and that the vault is open.
    pub fn open(self: &Arc<Self>, device: String, language: Language, engine: TranscriptionEngine) -> Result<(), Code> {
        self.start(device, language, engine, false)
    }

    /// The same window for "Try the microphone": nothing is measured or kept, and the vault is not held, so it also works
    /// while the vault is locked (it reads and writes nothing of it).
    pub fn open_test(self: &Arc<Self>, device: String, language: Language, engine: TranscriptionEngine) -> Result<(), Code> {
        self.start(device, language, engine, true)
    }

    fn start(self: &Arc<Self>, device: String, language: Language, engine: TranscriptionEngine, test: bool) -> Result<(), Code> {
        let device = Some(device);
        let mut control = self.control.lock().unwrap();
        control.beat = Some(Instant::now());
        control.language = language;
        if control.running {
            // A window that was a test cannot become a reading that keeps a voice (it holds no vault), nor the other way round.
            if control.test != test {
                return Err(FAILED);
            }
            if control.device != device {
                control.device = device;
                control.device_changed = true;
            }
            return Ok(());
        }
        let guard = self.microphone.acquire()?;
        *control = Control { running: true, device: device.clone(), language, beat: control.beat, test, ..Control::default() };
        *self.progress.lock().unwrap() = Progress { device, ..Progress::new("asking") };
        drop(control);
        let this = self.clone();
        thread::Builder::new()
            .name("meeting-enroll".into())
            .spawn(move || {
                let result = this.run(engine, language, test);
                drop(guard);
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
            .map_err(|_| {
                self.control.lock().unwrap().running = false;
                FAILED
            })?;
        Ok(())
    }

    /// Ends the reading and measures it: the view asks when it heard the end of the text, or the person does.
    pub fn finish(&self) {
        self.control.lock().unwrap().finish = true;
    }

    /// Starts over: the audio and the words heard so far are dropped, and the microphone stays open.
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

    fn state(&self) -> &'static str {
        self.progress.lock().unwrap().state
    }

    fn run(&self, engine: TranscriptionEngine, language: Language, test: bool) -> Result<(), Code> {
        // The permission belongs to this program, which starts the capture helper: the system asks from here.
        if self.audio.microphone_access() == MicrophoneAccess::NotAsked {
            self.audio.request_microphone();
        }
        if self.audio.microphone_access() == MicrophoneAccess::Denied {
            return Err(DENIED);
        }
        // The vault stays open while the window is: a lock in between (the screen locks, or the idle time ends) would
        // leave the voiceprint nowhere to go.
        let _hold = (!test).then(|| self.vault.recording());
        let session = self.audio.open()?;
        let most = SECONDS * SAMPLE_RATE as usize;
        let rate = SAMPLE_RATE as f32;
        // The latest audio while the window listens: what a measure takes, and where the quick readings look.
        let mut samples: Vec<f32> = Vec::with_capacity(most);
        // The audio that came since the last quick reading.
        let mut fresh = 0usize;
        let mut finishing = false;
        // Whether the input is open, and since when without a sound.
        let mut capturing = false;
        let mut waiting = Instant::now();
        let mut heard_sound = false;
        // The model loads beside the microphone, so it is ready by the first words. Each job borrows the one session
        // and gives it back, so the model loads once for the whole window.
        std::thread::scope(|scope| {
            let mut loading = Some(scope.spawn(|| self.transcriber.open((self.files)(engine, language)?)));
            let mut model: Option<Box<dyn Listening>> = None;
            let mut job: Option<Job<'_>> = None;
            loop {
                let (close, device, discard, finish, language) = {
                    let mut control = self.control.lock().unwrap();
                    let stale = control.beat.is_none_or(|beat| beat.elapsed() > HEARTBEAT);
                    let device = std::mem::take(&mut control.device_changed).then(|| control.device.clone());
                    (control.close || stale, device, std::mem::take(&mut control.discard), std::mem::take(&mut control.finish), control.language)
                };
                if close {
                    let _ = session.send(Command::Stop);
                    return Err("canceled");
                }
                if loading.as_ref().is_some_and(|load| load.is_finished()) {
                    model = Some(loading.take().map_or(Err(FAILED), |load| load.join().unwrap_or(Err(FAILED)))?);
                    self.set(|progress| progress.hearing = true);
                }
                if job.as_ref().is_some_and(|running| running.is_finished()) {
                    let (back, answer) = job.take().map_or(Err(FAILED), |done| done.join().map_err(|_| FAILED))?;
                    model = Some(back);
                    match answer {
                        // A reading that the window started over in the meantime is old: its words are not shown.
                        Answer::Heard(Ok(text)) => {
                            if !finishing && self.state() == "ready" && !samples.is_empty() {
                                self.set(|progress| {
                                    progress.heard = text;
                                    progress.heard_count += 1;
                                });
                            }
                        }
                        // A quick reading is provisional: one that fails changes nothing.
                        Answer::Heard(Err(_)) => {}
                        Answer::Measured(measured) => match measured.and_then(|voice| self.keep(&voice)) {
                            Ok(()) => {
                                let _ = session.send(Command::Stop);
                                return Ok(());
                            }
                            // The person can read again at once, on the input that is still open.
                            Err(code) => self.set(|progress| *progress = Progress { error: Some(code), ..progress.then("ready") }),
                        },
                    }
                }
                if let Some(device) = device {
                    // The person picked another input: the one deliberate set-up of it, and a new reading.
                    self.set(|progress| {
                        progress.device = device;
                        progress.gone = false;
                    });
                    capturing = false;
                    samples.clear();
                    fresh = 0;
                    finishing = false;
                }
                // Without a chosen input nothing is opened: the default is never assumed.
                let chosen = self.progress.lock().unwrap().device.clone();
                if !capturing && chosen.is_some() {
                    session.send(Command::Capture(Source::Microphone(chosen)))?;
                    capturing = true;
                    heard_sound = false;
                    waiting = Instant::now();
                    // Ready only once the input gives sound: the window says it connects until then.
                    self.set(|progress| *progress = progress.then("connecting"));
                }
                if discard && !finishing && self.state() == "ready" {
                    samples.clear();
                    fresh = 0;
                    self.set(|progress| *progress = progress.then("ready"));
                }
                // A test never measures: whatever asks to finish is ignored, so no voiceprint can reach the vault from it.
                finishing |= finish && !test && self.state() == "ready";
                // The measure waits for the model and for a quick reading that runs, then takes all the audio.
                if finishing && job.is_none() {
                    if let Some(mut taken) = model.take() {
                        let reading = std::mem::take(&mut samples);
                        fresh = 0;
                        finishing = false;
                        self.set(|progress| {
                            progress.state = "working";
                            progress.level = 0.0;
                            progress.heard.clear();
                        });
                        job = Some(scope.spawn(move || {
                            // The audio goes with this measure: it is dropped as soon as the model has measured it.
                            let measured = taken.enroll(&reading);
                            (taken, Answer::Measured(measured))
                        }));
                        continue;
                    }
                }
                // A quick reading of the last seconds, while the window listens and none runs.
                if !finishing && job.is_none() && fresh >= HEAR_EVERY && samples.len() >= SAMPLE_RATE as usize {
                    if let Some(mut taken) = model.take() {
                        let window = samples[samples.len().saturating_sub(HEAR_SECONDS * SAMPLE_RATE as usize)..].to_vec();
                        fresh = 0;
                        job = Some(scope.spawn(move || {
                            let heard = taken.hear_now(&window, language, "");
                            (taken, Answer::Heard(heard))
                        }));
                    }
                }
                match session.receive(Duration::from_millis(50)) {
                    Some(Message::Audio { channel: Channel::Microphone, samples: piece, .. }) => {
                        heard_sound = true;
                        let energy = (piece.iter().map(|x| x * x).sum::<f32>() / piece.len().max(1) as f32).sqrt();
                        // The audio is kept from the first sound until a measure takes it.
                        if !finishing && matches!(self.state(), "asking" | "connecting" | "ready") {
                            samples.extend_from_slice(&piece);
                            fresh += piece.len();
                            if samples.len() > most {
                                samples.drain(..samples.len() - most);
                            }
                        }
                        self.set(|progress| {
                            if matches!(progress.state, "asking" | "connecting") {
                                progress.state = "ready";
                            }
                            if progress.state == "ready" {
                                progress.level = (energy * 8.0).min(1.0);
                                progress.seconds = samples.len() as f32 / rate;
                            }
                        });
                    }
                    Some(Message::Event(Event::Inputs(list))) => self.set(|progress| progress.inputs = list.into_iter().map(|InputDevice { id, name }| Input { id, name }).collect()),
                    Some(Message::Event(Event::Failed(Channel::Microphone, INPUT_GONE))) => {
                        // The input that was chosen is gone: say so and open nothing, never another one by guess.
                        capturing = false;
                        samples.clear();
                        fresh = 0;
                        finishing = false;
                        self.set(|progress| {
                            *progress = progress.then("ready");
                            progress.device = None;
                            progress.gone = true;
                        });
                    }
                    Some(Message::Event(Event::Failed(Channel::Microphone, code))) => return Err(code),
                    Some(Message::Ended) => return Err(FAILED),
                    _ if capturing && !heard_sound && waiting.elapsed() > self.first_audio_wait => return Err(NO_SOUND),
                    _ => {}
                }
            }
        })
    }

    /// Keeps a measured voice in the vault, or says that there was too little speech.
    fn keep(&self, voice: &Voice) -> Result<(), Code> {
        if voice.speech_ms < MIN_SPEECH_MS || voice.embedding.is_empty() {
            return Err(TOO_SHORT);
        }
        self.vault.put_owner_voice(&voice.embedding)
    }
}

#[cfg(test)]
mod tests;
