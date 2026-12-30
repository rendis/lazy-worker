//! Meetings: follows a meeting on this device and leaves a private record of it.
//!
//! This is the skeleton that the later stages fill (see `docs/design/meetings/build-plan.md`):
//! - `settings`: the rows of the Ajustes tab, saved in the preferences file.
//! - `model`: the shapes of the library that the vault stores and the library view (S6) shows.
//! - `vault`: the encrypted file where every meeting lives (S1), behind Touch ID and the Keychain.
//! - `capture`, `detect`, `recorder`: what this device hears of a meeting, how it notices one, and the recording (S2).
//! - `models`, `transcribe`: the models that are downloaded on demand, and the transcript and voices of a recording (S3).
//! - `engine`, `summary`: the AI engine (a plan, or a provider server of Proxy, Ollama and LM Studio included) and the live formatting
//!   and the summaries it writes from transcript text (S5).
//! - this file: the tool (`Meetings`, its status for the header) and `run`, which answers every `Meetings*` request
//!   of `dispatch::Request`. A request whose stage is not built answers `NOT_YET`.
//!
//! Hard rules for every stage: nothing of a meeting reaches the disk in plain, audio lives in memory only while it is
//! transcribed, only the person at this device starts a recording (`Access::LocalOnly`), and no log, title or
//! notification holds the content of a meeting: ids only.

pub mod capture;
pub mod calls;
pub mod detect;
pub mod diagnostics;
pub mod engine;
pub mod export;
pub mod floating;
pub mod glossary;
pub mod model;
pub mod models;
pub mod naming;
pub mod organize;
pub mod recorder;
pub mod screens;
pub mod search;
pub mod settings;
pub mod summary;
pub mod transcribe;
pub mod vault;
pub mod voice;

use crate::{dispatch::Request, platform, Controller};
use serde::Serialize;
use serde_json::Value;
use std::{sync::Arc, time::Instant};

pub use models::ModelStore;
pub use recorder::Recorder;
pub use settings::Settings;
pub use vault::Vault;

/// The answer of a request that needs a device that supports meetings.
pub const UNSUPPORTED: &str = "meetingsUnsupported";
/// The answer for an id that names no meeting.
pub const NOT_FOUND: &str = "meetingNotFound";
/// "Delete the transcript" waits while the meeting is being recorded or its end pass reads it.
pub const TRANSCRIPT_IN_USE: &str = "meetingsTranscriptInUse";
/// The answer to a device that reads the meeting that is still recording: its transcript is never live there.
pub const RECORDING: &str = "meetingRecording";

/// The state of the tool for the header and for Tools, in the shape of every tool's status. The tool is on while
/// meeting detection is on. A recording does not need it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub mode: &'static str,
    pub supported: bool,
    pub seconds_left: Option<u64>,
    pub elapsed_seconds: Option<u64>,
    pub error: Option<&'static str>,
    /// A recording runs. The tool can be off while one does: detection and recording are separate.
    pub recording: bool,
}

/// A recording that runs now.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub id: String,
    pub seconds: u64,
    pub paused: bool,
    /// Another call paused it: it goes on by itself when its own call does.
    pub held: bool,
    /// The times when it waited so far.
    pub pauses: Vec<vault::Pause>,
    pub microphone_only: bool,
    pub partial: bool,
    /// The helper is unavailable now. Earlier gaps stay in partial after it recovers.
    pub transcription_interrupted: bool,
    /// First possibly missing instant on the meeting clock, including after a successful retry.
    pub first_loss_ms: Option<u64>,
    /// Something that stops the recording from hearing the person or the meeting, as a message key.
    pub warning: Option<&'static str>,
    /// The name of the input device of the microphone ("Brio"), as the system calls it, so the live view says which one
    /// the person is heard on. It follows the input device of the meeting program.
    pub input: Option<String>,
    /// The program that the recording follows (Teams, Chrome), or `None` for the audio of the whole device.
    pub app: Option<&'static str>,
    /// The program is a browser, which gives all its audio as one.
    pub browser: bool,
    /// The name of the call window, which waits for the person's yes.
    pub suggested_title: Option<String>,
    /// The title that the person accepted or typed, or that the AI gave, while the recording runs, read from the vault, so a
    /// view that loads again still names the meeting by it. `None` while the title is the recorder's own.
    pub title: Option<String>,
    /// The AI gave that title, and the person has not said yes to it yet.
    pub title_suggested: bool,
    /// The speech model that writes the lines now (`TranscriptionEngine::id`), or the one it is changing to. Meetings::recording
    /// adds it from the writer.
    pub speech_model: Option<&'static str>,
}

/// What the Meetings view reads about this device: whether it supports meetings and why not, whether detection is
/// on, the recording, and the models. Later stages add the vault state.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub supported: bool,
    pub reason: Option<platform::Reason>,
    pub detecting: bool,
    pub recording: Option<Recording>,
    /// The recordings that wait while another call is recorded, the last one left first.
    pub held: Vec<Recording>,
    /// The question about a call that waits for the person.
    pub prompt: Option<recorder::Prompt>,
    pub models: model::Models,
    /// The speech models that this system offers, the first as what a new device uses.
    pub speech_models: &'static [settings::TranscriptionEngine],
    /// The plans that sign in inside the app, and the sign-in that waits for the person.
    pub plans: engine::plans::PlansState,
    /// Whether the vault exists, is locked, and has a recovery phrase.
    pub vault: vault::VaultState,
    /// The original text of the summary instructions, which "Restaurar original" brings back.
    pub summary_instructions: &'static str,
    /// The model that each plan suggests for each job.
    pub suggested: engine::effort::Suggested,
    /// Whether the system lets Lazy Worker use the microphone: `allowed`, `notAsked`, or `denied`.
    pub microphone: &'static str,
    /// Whether the system already lets Lazy Worker read the screen, so a recording that keeps shared screens or reads
    /// voice names needs no question. The app explains it before a recording asks.
    pub screen_recording: bool,
}

fn microphone(access: platform::MicrophoneAccess) -> &'static str {
    match access {
        platform::MicrophoneAccess::Allowed => "allowed",
        platform::MicrophoneAccess::NotAsked => "notAsked",
        platform::MicrophoneAccess::Denied => "denied",
    }
}

pub struct Meetings {
    support: Arc<dyn platform::MeetingSupport>,
    vault: Arc<Vault>,
    recorder: Arc<Recorder>,
    models: Arc<ModelStore>,
    transcription: Arc<transcribe::Transcription>,
    engines: Arc<engine::Engines>,
    summaries: Arc<summary::Summaries>,
    search: Arc<search::Search>,
    naming: Arc<naming::Naming>,
    screens: Arc<screens::Screens>,
    /// The system's screen, which says whether it may be read.
    screen: Arc<dyn platform::MeetingScreen>,
    /// The reading of the person's own voice.
    voice: Arc<voice::Enrollment>,
    /// The system's audio, which says whether the microphone may be used.
    audio: Arc<dyn platform::MeetingAudio>,
    /// When detection turned on.
    detecting: Option<Instant>,
}

impl Meetings {
    /// `models` is the folder of the downloaded models.
    // One handle for each system service, passed once at launch; a struct would only rename them.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        support: Arc<dyn platform::MeetingSupport>,
        vault: Arc<Vault>,
        audio: Arc<dyn platform::MeetingAudio>,
        screen: Arc<dyn platform::MeetingScreen>,
        transcriber: Arc<dyn platform::Transcriber>,
        speakers: Arc<dyn platform::Speakers>,
        language_model: Arc<dyn platform::LanguageModel>,
        model_servers: Arc<dyn platform::ModelServers>,
        secrets: Arc<dyn platform::SecretStore>,
        models: std::path::PathBuf,
    ) -> Self {
        let recorder = Recorder::new(audio.clone(), vault.clone());
        let models = ModelStore::new(models);
        models.remove_retired();
        let files = models.clone();
        let enrolling = models.clone();
        let voice = voice::Enrollment::new(
            audio.clone(), transcriber.clone(), vault.clone(),
            Arc::new(move |engine, language| enrolling.open_for(engine, language)), recorder.microphone.clone()
        );
        let transcription = transcribe::Transcription::new(transcriber, vault.clone(), Arc::new(move |settings| {
            files.open_for(settings.transcription_engine, settings.language())
        }));
        let speaker_files = models.clone();
        transcription.set_speakers(speakers, Arc::new(move || speaker_files.open_speakers()));
        recorder.set_consumer(transcription.consumer());
        let check = transcription.clone();
        recorder.set_preflight(Arc::new(move |settings| check.check_files(settings)));
        let naming = naming::Naming::new(vault.clone());
        transcription.set_naming(naming.clone());
        let screens = screens::Screens::start(screen.clone(), recorder.clone(), vault.clone(), naming.clone());
        let screen_models = models.clone();
        // Missing models are told once through the warning of the screens, and the names still work.
        screens.set_models(Arc::new(move || screen_models.open_screens().map(Some)));
        let search = search::Search::new(vault.clone(), language_model.clone(), models.clone());
        let engines = engine::Engines::new(secrets.clone(), engine::plans::Plans::new(secrets), model_servers);
        // The downloads of models leave the same way as the calls of the engine.
        models.set_exit(engines.exit_fn());
        let summaries = summary::Summaries::new(engines.clone(), vault.clone());
        // The engine of shared screens judges each new frame on a thread of its own; what the call used is kept in the meeting.
        let (looking, used) = (engines.clone(), vault.clone());
        screens.set_eyes(Arc::new(move |meeting, glance, reply| {
            let (looking, used) = (looking.clone(), used.clone());
            // A thread that cannot start drops the reply: the frame is let go after its wait.
            let _ = std::thread::Builder::new().name("meeting-eyes".into()).spawn(move || {
                let (answer, spent) = looking.run_metered(settings::Role::Slides, None, |writer| screens::look::ask(writer, &glance));
                let _ = used.add_usage(&meeting, spent);
                reply(answer);
            });
        }));
        // A meeting deleted (or kept as its summary only) loses at once what is kept outside the vault for it: the audio of its
        // end pass, and the lines that its summary worker holds.
        let (heard, summarized) = (Arc::downgrade(&transcription), Arc::downgrade(&summaries));
        vault.set_forget(Arc::new(move |meeting| {
            if let Some(transcription) = heard.upgrade() {
                transcription.forget_audio(meeting);
            }
            if let Some(summaries) = summarized.upgrade() {
                summaries.let_go(meeting);
            }
        }));
        let ranking = search.clone();
        summaries.organizer().set_meaning(Arc::new(move |text, names| ranking.similarity(text, names).ok()));
        Self { support, vault, recorder, models, transcription, engines, summaries, search, naming, screens, screen, voice, audio, detecting: None }
    }

    /// The engines of the summaries. A caller clones it and works with no lock of the app held: a call waits for a service.
    pub fn engines(&self) -> Arc<engine::Engines> {
        self.engines.clone()
    }

    /// Search of the library. A caller clones it and works with no lock of the app held.
    pub fn search(&self) -> Arc<search::Search> {
        self.search.clone()
    }

    /// The reading of the person's voice. A caller clones it and works with no lock of the app held.
    pub fn voice(&self) -> Arc<voice::Enrollment> {
        self.voice.clone()
    }

    /// The names of voices. A caller clones it and works with no lock of the app held.
    pub fn naming(&self) -> Arc<naming::Naming> {
        self.naming.clone()
    }

    /// The watcher of the meeting window. The app gives it its settings, its events and its warnings.
    pub fn screens(&self) -> Arc<screens::Screens> {
        self.screens.clone()
    }

    /// The summaries of recordings. The app gives them their settings, their events and their warnings.
    pub fn summaries(&self) -> Arc<summary::Summaries> {
        self.summaries.clone()
    }

    /// The transcription of recordings. The app gives it its events and its warnings.
    pub fn transcription(&self) -> Arc<transcribe::Transcription> {
        self.transcription.clone()
    }

    /// The models on this device. A download runs in the background, so a caller holds no lock of the app for it.
    /// Keeps the audio of each recording, sealed, in `folder` until the end-of-meeting pass is over, and deletes what a
    /// process that ended left there. A meeting deleted (or kept as its summary only) loses its audio at once (`Vault::set_forget`).
    pub fn keep_audio_in(&self, folder: std::path::PathBuf) {
        self.transcription.set_audio(transcribe::audio::AudioStore::open(folder));
    }

    /// Starts by itself the downloads that Meetings always needs: the speech model of the saved setting (Whisper
    /// unless the person chose another in the advanced mode), the voice models and the search model. Called once at
    /// launch; a download that the person stopped goes on at the next one, and a paused one stays paused.
    pub fn prepare_required(&self, settings: &settings::Settings) {
        if !self.support.support().is_supported() {
            return;
        }
        let speech = models::needed(settings.transcription_engine, settings.language());
        for &kind in speech.iter().chain(&[model::ModelKind::Voices, model::ModelKind::Embedding]) {
            if self.models.status(kind) == model::ModelStatus::Missing {
                let _ = self.models.download(kind);
            }
        }
    }

    pub fn models(&self) -> Arc<ModelStore> {
        self.models.clone()
    }

    /// The recorder. A caller clones it and works with no lock of the app held: starting waits for the vault.
    pub fn recorder(&self) -> Arc<Recorder> {
        self.recorder.clone()
    }

    /// Since when detection is on. When the audio fails it stays on and tries again (`Recorder::reopen`).
    fn detecting_since(&self) -> Option<Instant> {
        self.detecting.filter(|_| self.recorder.detecting())
    }

    /// The vault. A caller clones it and works with no lock of the app held: a prompt for Touch ID can take a while.
    pub fn vault(&self) -> Arc<Vault> {
        self.vault.clone()
    }

    pub fn status(&self) -> Status {
        Status {
            mode: if self.detecting_since().is_some() { "manual" } else { "off" },
            supported: self.support.support().is_supported(),
            seconds_left: None,
            elapsed_seconds: self.detecting_since().map(|since| since.elapsed().as_secs()),
            error: self.recorder.error(),
            recording: self.recorder.recording().is_some(),
        }
    }

    /// Turns meeting detection on or off. A device that does not support meetings stays off.
    pub fn set_active(&mut self, active: bool) {
        self.detecting = match (active, self.detecting_since()) {
            (true, None) if self.support.support().is_supported() => Some(Instant::now()),
            (true, current) => current,
            (false, _) => None,
        };
        self.recorder.set_detecting(self.detecting.is_some());
    }

    /// Changes the speech model of the recording that runs, when its files are on this device. The setting is not saved:
    /// the next recording starts with the model of the settings.
    pub fn switch_speech_model(&self, engine: settings::TranscriptionEngine) -> Result<(), &'static str> {
        let recording = self.recorder.recording().ok_or("meetingNoRecording")?;
        // Its own files: Cohere also reads one language without Whisper.
        if self.models.status(models::needed(engine, platform::Language::Es)[0]) != model::ModelStatus::Ready {
            return Err("meetingsModelsMissing");
        }
        self.transcription.switch(&recording.id, engine)
    }

    /// Whether a restart would cut a meeting short: one records, or its end-of-meeting pass still holds its audio.
    pub fn in_progress(&self) -> bool {
        self.recorder.recording().is_some() || self.transcription.holds_audio()
    }

    /// The recording that runs, with its title.
    pub fn recording(&self) -> Option<Recording> {
        self.recorder.recording().map(|recording| self.complete(recording))
    }

    /// The recordings that wait while another call is recorded.
    pub fn held(&self) -> Vec<Recording> {
        self.recorder.held().into_iter().map(|recording| self.complete(recording)).collect()
    }

    /// What the recorder does not know of its own recording.
    fn complete(&self, recording: Recording) -> Recording {
        let (title, title_suggested) = self.vault.own_title(&recording.id).unzip();
        Recording {
            transcription_interrupted: self.transcription.interrupted(&recording.id),
            suggested_title: self.vault.suggested_title(&recording.id),
            title,
            title_suggested: title_suggested.unwrap_or(false),
            speech_model: self.transcription.engine_of(&recording.id).map(settings::TranscriptionEngine::id),
            ..recording
        }
    }

    pub fn state(&self) -> State {
        let support = self.support.support();
        State { supported: support.is_supported(), reason: support.reason(), detecting: self.detecting_since().is_some(), recording: self.recording(), held: self.held(), prompt: self.recorder.prompt(), models: self.models.state(), speech_models: platform::SPEECH_MODELS, plans: self.engines.plans().state(), vault: self.vault.state(), summary_instructions: summary::DEFAULT_INSTRUCTIONS, suggested: self.engines.suggested(), microphone: microphone(self.audio.microphone_access()), screen_recording: self.screen.screen_allowed() }
    }
}

/// The profile of one run that the person chose (Regenerate, Process again): the saved Resumen profile where a field is left
/// out. It is used for that run only and never saved. A model that differs from the saved one must be in the list that its
/// engine gives now, with an effort that the model takes: the webview names it, so it is checked here.
fn run_profile(
    controller: &Controller, engine: Option<settings::Engine>, model: Option<String>, effort: Option<settings::Effort>,
) -> Result<(Arc<summary::Summaries>, settings::Profile), &'static str> {
    let (summaries, engines, saved) = {
        let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
        (tools.meetings.summaries(), tools.meetings.engines(), tools.activity.preferences().meetings.summary)
    };
    let profile = saved.clone().chosen(engine, model, effort);
    profile.engine.validate()?;
    if profile != saved {
        if let Some(model) = run_model(&profile.engine) {
            let listed = engines.list_models(&profile.engine)?;
            check_listed(&listed, model, profile.effort)?;
        }
    }
    Ok((summaries, profile))
}

/// The model that a profile names, where its engine lists models (a plan or a provider server).
fn run_model(engine: &settings::Engine) -> Option<&str> {
    match engine {
        settings::Engine::Unset => None,
        #[cfg(test)]
        settings::Engine::Test => None,
        settings::Engine::Plan { model, .. } => model.as_deref(),
        settings::Engine::Provider { model, .. } => Some(model),
    }
}

/// A chosen model is one that its engine lists, and its effort one that the model takes.
fn check_listed(listed: &[engine::effort::ModelChoice], model: &str, effort: Option<settings::Effort>) -> Result<(), &'static str> {
    let found = listed.iter().find(|entry| entry.id == model).ok_or("badRequest")?;
    match effort {
        Some(effort) if !found.efforts.contains(&effort) => Err("badRequest"),
        _ => Ok(()),
    }
}

fn json<T: Serialize>(value: T) -> Result<Value, &'static str> {
    serde_json::to_value(value).map_err(crate::journal::because("workerUnavailable"))
}

/// A name or a query from the webview: one bounded line of text.
/// The input of "Tu voz" is never assumed: the person chooses it, so a request without one is refused.
fn voice_device(device: Option<String>) -> Result<String, &'static str> {
    let device = device.ok_or(voice::NO_INPUT)?;
    if device.is_empty() || device.len() > 255 || device.chars().any(char::is_control) {
        return Err("badRequest");
    }
    Ok(device)
}

fn text(text: &str) -> Result<(), &'static str> {
    if text.len() > 500 || text.chars().any(char::is_control) { Err("badRequest") } else { Ok(()) }
}

fn id(id: &str) -> Result<(), &'static str> {
    if model::valid_id(id) { Ok(()) } else { Err("badRequest") }
}

/// Answers a `Meetings*` request. Dispatch has already checked the access: starting, stopping and configuring are
/// Local-only, and the library is read by a device with `Capability::Meetings`. Every request runs on the device of
/// the window that sent it. A stage that is not built answers `NOT_YET`.
pub fn run(request: Request, controller: &Controller, remote: bool) -> Result<Value, &'static str> {
    use Request::*;
    {
        let vault = readable(controller)?;
        let recorder = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.recorder();
        if vault.shut() && !passes_shut(&request, recorder.recording().map(|recording| recording.id).as_deref()) {
            return Err(vault::LOCKED);
        }
    }
    match request {
        GetMeetingsState => json(controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.state()),
        SaveMeetingsSettings { mut settings } => {
            settings.validate()?;
            let (vault, current) = vault_of(controller)?;
            keeps_lock(&vault, &current, &settings)?;
            // Only base criteria that differ from ours are kept.
            settings.organize_criteria = settings.organize_criteria.take().and_then(organize::reorganize::clean_criteria);
            let resume = (settings.summaries_enabled && settings.summary.engine != settings::Engine::Unset)
                || (settings.format_enabled && settings.format.engine != settings::Engine::Unset);
            save(controller, |current| *current = settings)?;
            if resume {
                let summaries = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.summaries();
                std::thread::spawn(move || summaries.resume());
            }
            Ok(Value::Null)
        }
        SetMeetingEngine { role, profile } => {
            profile.engine.validate()?;
            save(controller, |current| *current.profile_mut(role) = profile)?;
            // The meetings that waited for an engine get their summaries now, with no lock of the app held.
            if role == settings::Role::Summary {
                let summaries = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.summaries();
                std::thread::spawn(move || summaries.resume());
            }
            Ok(Value::Null)
        }
        SetMeetingLiveFormat { on } => save(controller, |current| current.live_format = on),
        SetMeetingAutoOrganize { on } => save(controller, |current| current.auto_organize = on),
        SetMeetingSpeechModel { engine } => {
            controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.switch_speech_model(engine)?;
            Ok(Value::Null)
        }
        // Capture and detection. The recorder works with no lock of the app held: starting waits for the vault.
        GetMeetingSources => json(recorder_of(controller)?.sources()),
        CreateMeetingNotes => json(recorder_of(controller)?.create_notes()?),
        RetryMeetingTranscription { id } => {
            let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
            if tools.meetings.recorder().recording().is_none_or(|active| active.id != id) {
                return Err("meetingNoRecording");
            }
            tools.meetings.transcription().retry(&id)?;
            Ok(Value::Null)
        }
        StartMeetingRecording { source } => json(recorder_of(controller)?.start_manual(&source)?),
        StopMeetingRecording => {
            recorder_of(controller)?.stop();
            Ok(Value::Null)
        }
        OpenMeetingAudioSettings => {
            recorder_of(controller)?.open_audio_settings()?;
            Ok(Value::Null)
        }
        PauseMeetingRecording { paused } => {
            recorder_of(controller)?.pause(paused)?;
            Ok(Value::Null)
        }
        ResumeMeetingRecording { id: meeting } => {
            id(&meeting)?;
            recorder_of(controller)?.take(&meeting)?;
            Ok(Value::Null)
        }
        AnswerMeetingPrompt { record } => {
            recorder_of(controller)?.answer(record);
            Ok(Value::Null)
        }
        // Engines. A call to a service waits for it, so it runs with no lock of the app held.
        TestMeetingEngine { role } => {
            let engines = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.engines();
            json(engines.test(role)?)
        }
        ListMeetingModels { plan, server } => {
            let engines = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.engines();
            let engine = match (plan, server) {
                (Some(plan), None) => settings::Engine::Plan { plan, model: None },
                (None, Some(server)) => {
                    let engine = settings::Engine::Provider { server, model: "list".into(), suggested: false };
                    engine.validate()?;
                    engine
                }
                _ => return Err("badRequest"),
            };
            json(engines.list_models(&engine)?)
        }
        GetMeetingBalance { server } => {
            let engines = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.engines();
            settings::Engine::Provider { server: server.clone(), model: "list".into(), suggested: false }.validate()?;
            json(engines.balance(&server)?)
        }
        StartMeetingPlanSignIn { plan } => {
            let engines = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.engines();
            json(engines.plans().start(plan)?)
        }
        CancelMeetingPlanSignIn => {
            controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.engines().plans().cancel();
            Ok(Value::Null)
        }
        PollMeetingPlanSignIn => {
            controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.engines().plans().poll_now();
            Ok(Value::Null)
        }
        RefreshMeetingPlanUsage => {
            let engines = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.engines();
            for plan in [settings::Plan::Chatgpt, settings::Plan::Copilot] {
                engines.read_usage(plan, std::time::Duration::from_secs(60));
            }
            json(engines.plans().state())
        }
        SignOutMeetingPlan { plan } => {
            controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.engines().plans().sign_out(plan);
            Ok(Value::Null)
        }
        UpdateMeetingSummary { id: meeting } => {
            id(&meeting)?;
            let summaries = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.summaries();
            summaries.update(&meeting)?;
            Ok(Value::Null)
        }
        RegenerateMeetingSummary { id: meeting, engine, model, effort } => {
            id(&meeting)?;
            let (summaries, profile) = run_profile(controller, engine, model, effort)?;
            summaries.regenerate(&meeting, profile)?;
            Ok(Value::Null)
        }
        TryMeetingSummary { id: meeting, engine, model, effort } => {
            id(&meeting)?;
            let (summaries, profile) = run_profile(controller, engine, model, effort)?;
            summaries.try_summary(&meeting, profile)?;
            Ok(Value::Null)
        }
        GetMeetingTrial { id: meeting } => {
            id(&meeting)?;
            let summaries = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.summaries();
            json(summaries.trial(&meeting))
        }
        KeepMeetingTrial { id: meeting } => {
            id(&meeting)?;
            let summaries = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.summaries();
            summaries.keep_trial(&meeting)?;
            Ok(Value::Null)
        }
        DropMeetingTrial { id: meeting } => {
            id(&meeting)?;
            let summaries = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.summaries();
            summaries.drop_trial(&meeting);
            Ok(Value::Null)
        }
        ProcessMeetingAgain { id: meeting, engine, model, effort, summary, classify, title } => {
            id(&meeting)?;
            let (summaries, profile) = run_profile(controller, engine, model, effort)?;
            let redo = summary::Redo { summary: summary.unwrap_or(true), classify: classify.unwrap_or(true), title: title.unwrap_or(true) };
            summaries.process_again_with(&meeting, profile, redo)?;
            Ok(Value::Null)
        }
        GetMeetingOrganization => json(made(controller)?.organization_view()?),
        OrganizeMeetings { op } => {
            op.validate()?;
            let organizer = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.summaries().organizer();
            let reply = made(controller)?.organize(&op)?;
            // A type that the person named gets its other language from the engine, once, in the background.
            if let Some((key, typed, language)) = reply.translate.clone() {
                organizer.translate_kind(key, typed, language);
            }
            json(reply)
        }
        ReorganizeMeetings { step } => {
            step.validate()?;
            let organizer = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.summaries().organizer();
            organizer.reorganize(&step)
        }
        DownloadMeetingModel { model } => {
            let models = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.models();
            models.download(model)?;
            Ok(Value::Null)
        }
        PauseMeetingModel { model } => {
            controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.models().pause(model);
            Ok(Value::Null)
        }
        CancelMeetingModel { model } => {
            controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.models().cancel(model);
            Ok(Value::Null)
        }
        DeleteMeetingModel { model } => {
            let models = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.models();
            models.delete(model)?;
            Ok(Value::Null)
        }
        // The vault. Every call that opens it runs with no lock of the app held: Touch ID can take a while.
        UnlockMeetings => {
            let (vault, settings) = vault_of(controller)?;
            vault.unlock(settings.require_touch_id)?;
            json(settle_lock(controller))
        }
        LockMeetings => {
            vault_of(controller)?.0.lock_if_idle()?;
            Ok(Value::Null)
        }
        CreateMeetingRecoveryPhrase => {
            let (vault, settings) = vault_of(controller)?;
            vault.unlock(settings.require_touch_id)?;
            json(vault.create_recovery_phrase()?.as_str())
        }
        RecoverMeetings { phrase } => {
            if phrase.len() > 500 {
                return Err("badRequest");
            }
            vault_of(controller)?.0.recover(&phrase)?;
            json(settle_lock(controller))
        }
        // The library.
        ListMeetings { filter } => {
            let vault = vault_of(controller)?.0;
            // No vault yet: there is nothing to unlock, also for a device that reads this one.
            let mut library = if vault.state().exists { vault.list(&filter)? } else { model::Library::default() };
            let live = hidden_from(remote, controller)?;
            library.meetings.retain(|item| !live.contains(&item.id));
            json(library)
        }
        // Words and meaning together (`search`). The model of meaning is optional: without it the answer is words only.
        SearchMeetings { query, filter } => {
            text(&query)?;
            let search = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.search();
            let mut answer = if vault_of(controller)?.0.state().exists { search.search(&query, &filter)? } else { search::Answer::default() };
            let live = hidden_from(remote, controller)?;
            answer.hits.retain(|hit| !live.contains(&hit.item.id));
            json(answer)
        }
        GetMeeting { id: meeting } => {
            id(&meeting)?;
            refuse_live(&hidden_from(remote, controller)?, &meeting)?;
            json(vault_of(controller)?.0.read(&meeting)?)
        }
        UpdateMeeting { id: meeting, change } => {
            id(&meeting)?;
            change.validate()?;
            vault_of(controller)?.0.update(&meeting, &change)?;
            Ok(Value::Null)
        }
        DeleteMeeting { id: meeting } => {
            id(&meeting)?;
            vault_of(controller)?.0.delete(&meeting)?;
            Ok(Value::Null)
        }
        KeepOnlyMeetingSummary { id: meeting } => {
            id(&meeting)?;
            keep_only_summary(&vault_of(controller)?.0, &meeting)?;
            Ok(Value::Null)
        }
        SplitMeeting { id: meeting, segment } => {
            id(&meeting)?;
            let vault = vault_of(controller)?.0;
            let second = vault.split(&meeting, segment)?;
            settle_parts(controller, &[&meeting, &second])?;
            json(second)
        }
        JoinMeetings { id: meeting, other } => {
            id(&meeting)?;
            id(&other)?;
            let vault = vault_of(controller)?.0;
            // With no engine nothing writes the summary of the whole again: what the other one said goes to the notes.
            let (language, unset) = {
                let preferences = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.activity.preferences();
                let spanish = crate::preferences::speaks_spanish(preferences.language);
                (if spanish { export::Language::Es } else { export::Language::En }, preferences.meetings.summary.engine == settings::Engine::Unset)
            };
            let theirs = vault.read(&other)?;
            let kept = (unset && theirs.summary.is_some()).then(|| export::summary_markdown(&theirs, language, owner_name(controller).as_deref()));
            vault.join(&meeting, &other, kept.as_deref())?;
            settle_parts(controller, &[&meeting])?;
            Ok(Value::Null)
        }
        SaveMeetingFolders { folders } => {
            model::Folder::validate_tree(&folders)?;
            vault_of(controller)?.0.put_folders(folders)?;
            Ok(Value::Null)
        }
        CopyMeeting { id: meeting, language, part } => {
            id(&meeting)?;
            let vault = vault_of(controller)?.0;
            let meeting = vault.read(&meeting)?;
            let me = owner_name(controller);
            crate::clipboard::write_concealed(&match part {
                export::Part::Summary => export::summary_markdown(&meeting, language, me.as_deref()),
                export::Part::Transcript => export::transcript_markdown(&meeting, language, me.as_deref()),
            })?;
            Ok(Value::Null)
        }
        // Voices: the known ones that later meetings recognize, and the names of one meeting.
        ListMeetingVoices => {
            let naming = naming_of(controller)?;
            json(naming.known()?)
        }
        RenameMeetingVoice { id: voice, name } => {
            id(&voice)?;
            text(&name)?;
            let naming = naming_of(controller)?;
            naming.rename_known(&voice, &name)?;
            Ok(Value::Null)
        }
        DeleteMeetingVoice { id: voice } => {
            id(&voice)?;
            let naming = naming_of(controller)?;
            naming.delete_known(&voice)?;
            Ok(Value::Null)
        }
        AssignMeetingSpeaker { meeting, voice, target } => {
            id(&meeting)?;
            id(&voice)?;
            let naming = naming_of(controller)?;
            json(naming.assign(&meeting, &voice, target)?)
        }
        NameMeetingSpeaker { meeting, voice, name } => {
            id(&meeting)?;
            id(&voice)?;
            text(&name)?;
            let naming = naming_of(controller)?;
            json(naming.name(&meeting, &voice, &name)?)
        }
        RejectMeetingName { meeting, voice } => {
            id(&meeting)?;
            id(&voice)?;
            let naming = naming_of(controller)?;
            json(naming.reject(&meeting, &voice)?)
        }
        // "Tu voz": whether a voiceprint is kept, the reading, and its removal. The voiceprint itself is never answered.
        GetMyMeetingVoice => {
            let vault = vault_of(controller)?.0;
            json(serde_json::json!({ "enrolled": vault.state().exists && vault.owner_voice()?.is_some() }))
        }
        ListMyMeetingVoiceInputs => {
            let (voice, recorder) = {
                let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
                if !tools.meetings.state().supported {
                    return Err(UNSUPPORTED);
                }
                (tools.meetings.voice(), tools.meetings.recorder())
            };
            // One capture helper at a time: a recording keeps the microphone.
            if recorder.recording().is_some() {
                return Err(voice::BUSY);
            }
            json(voice.inputs()?)
        }
        AskMeetingMicrophone => {
            let audio = {
                let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
                if !tools.meetings.state().supported {
                    return Err(UNSUPPORTED);
                }
                tools.meetings.audio.clone()
            };
            // The system's question waits for the person, so no lock of the app is held while it shows.
            audio.request_microphone();
            json(microphone(audio.microphone_access()))
        }
        AskMeetingSystemAudio => {
            let recorder = recorder_of(controller)?;
            // A recording that listens already made the system ask, and a second capture beside it would only compete.
            if recorder.recording().is_some() {
                return Ok(Value::Null);
            }
            let audio = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.audio.clone();
            // The system's question waits for the person, so no lock of the app is held while it shows.
            ask_system_audio(audio.as_ref())?;
            Ok(Value::Null)
        }
        OpenMyMeetingVoice { device, language, test } => {
            let device = voice_device(device)?;
            // The language of the text the person reads, so the quick readings write its words.
            let language = match language.as_deref() {
                Some("es") => crate::platform::Language::Es,
                Some("en") => crate::platform::Language::En,
                Some(_) => return Err("badRequest"),
                None => crate::platform::Language::Auto,
            };
            let (voice, recorder, engine) = {
                let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
                if !tools.meetings.state().supported {
                    return Err(UNSUPPORTED);
                }
                (tools.meetings.voice(), tools.meetings.recorder(), tools.activity.preferences().meetings.transcription_engine)
            };
            // One capture helper at a time: a recording keeps the microphone.
            if recorder.recording().is_some() {
                return Err(voice::BUSY);
            }
            // The voiceprint needs an open vault, which the window then keeps open. A vault that needs Touch ID is opened by
            // the view first (`UnlockMeetings`, explained before it asks), never from here in the middle of a reading.
            // "Try the microphone" keeps nothing, so it neither needs the vault nor touches it.
            if test {
                voice.open_test(device, language, engine)?;
            } else {
                if vault_of(controller)?.0.state().locked {
                    return Err(vault::LOCKED);
                }
                voice.open(device, language, engine)?;
            }
            Ok(Value::Null)
        }
        FinishMyMeetingVoice => {
            controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.voice().finish();
            Ok(Value::Null)
        }
        CloseMyMeetingVoice => {
            controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.voice().close();
            Ok(Value::Null)
        }
        WatchMyMeetingVoice => json(controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.voice().progress()),
        CancelMyMeetingVoice => {
            controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.voice().cancel();
            Ok(Value::Null)
        }
        DeleteMyMeetingVoice => {
            vault_of(controller)?.0.delete_owner_voice()?;
            Ok(Value::Null)
        }
        // "Palabras de tus reuniones": the words that help the model write what it hears.
        GetMeetingGlossary => {
            let vault = vault_of(controller)?.0;
            json(if vault.state().exists { vault.glossary()? } else { Vec::new() })
        }
        SaveMeetingGlossary { words } => {
            let words = glossary::clean(&words)?;
            made(controller)?.put_glossary(&words)?;
            json(words)
        }
        _ => Err("badRequest"),
    }
}

/// "Exportar": asks where in the system's save dialog, then writes the meeting there as Markdown. The file leaves the
/// vault, and the webview has warned the person before it asks. A dialog that is cancelled answers `null`.
pub fn export_to_file(app: &tauri::AppHandle, controller: &Controller, id: &str, language: export::Language) -> Result<Value, &'static str> {
    use tauri_plugin_dialog::DialogExt;
    if !controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.state().supported {
        return Err(UNSUPPORTED);
    }
    let vault = readable(controller)?;
    if vault.shut() {
        return Err(vault::LOCKED);
    }
    let meeting = vault.read(id)?;
    let folder = meeting.item.folder.as_ref().and_then(|folder| vault.list(&model::Filter::default()).ok()?.folders.into_iter().find(|known| &known.id == folder)).map(|folder| folder.name);
    let name: String = meeting.item.title.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).take(80).collect();
    let name = if name.trim().is_empty() { "meeting".to_owned() } else { name.trim().to_owned() };
    let dialog = app.dialog().file().set_file_name(format!("{name}.md")).add_filter("Markdown", &["md"]);
    let Some(path) = crate::platform::over_its_window(app, dialog).blocking_save_file() else {
        return Ok(Value::Null);
    };
    let path = path.into_path().map_err(|_| "badRequest")?;
    std::fs::write(path, export::markdown(&meeting, folder.as_deref(), language, !meeting.summary_only, owner_name(controller).as_deref())).map_err(crate::journal::because_io("saveFailed"))?;
    Ok(Value::Bool(true))
}

/// The name that the person gave for their own voice, for the exports ("Tú" / "You" when there is none).
fn owner_name(controller: &Controller) -> Option<String> {
    controller.lock().ok()?.activity.preferences().meetings.owner_name
}

/// The names of voices. Like the recorder, it works with no lock of the app held.
fn naming_of(controller: &Controller) -> Result<Arc<naming::Naming>, &'static str> {
    let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
    if !tools.meetings.state().supported {
        return Err(UNSUPPORTED);
    }
    Ok(tools.meetings.naming())
}

/// The recorder of a device that supports meetings.
/// How long a person has to answer the system's question about recording the audio of other programs.
const SYSTEM_AUDIO_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// Makes the system ask for recording the audio of other programs, from a session of its own that hears nothing (the
/// helper makes a tap and takes it down at once). macOS asks when a tap is first made, and no API reads or asks for this
/// permission, so this is the documented moment, brought forward to a button. Audio that passes meanwhile is dropped here.
fn ask_system_audio(audio: &dyn platform::MeetingAudio) -> Result<(), &'static str> {
    let session = audio.open()?;
    session.send(platform::Command::Ask)?;
    let until = Instant::now() + SYSTEM_AUDIO_WAIT;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match session.receive(left) {
            Some(platform::Message::Event(platform::Event::Started) | platform::Message::Ended) | None => break,
            Some(_) => {}
        }
    }
    Ok(())
}

fn recorder_of(controller: &Controller) -> Result<Arc<Recorder>, &'static str> {
    let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
    if !tools.meetings.state().supported {
        return Err(UNSUPPORTED);
    }
    Ok(tools.meetings.recorder())
}

/// The vault and the settings, read under the lock of the app, which is released before the caller works.
/// The meetings that a remote reader must not see: the one that records now and the ones that wait. The person at this
/// device sees them.
fn hidden_from(remote: bool, controller: &Controller) -> Result<Vec<String>, &'static str> {
    if !remote {
        return Ok(Vec::new());
    }
    let recorder = controller.lock().map_err(crate::journal::because("workerUnavailable"))?.meetings.recorder();
    Ok(hidden(remote, recorder.recording().into_iter().chain(recorder.held()).map(|recording| recording.id).collect()))
}

/// The meetings to keep from a reader: the live ones, for a remote origin only.
fn hidden(remote: bool, live: Vec<String>) -> Vec<String> {
    if remote { live } else { Vec::new() }
}

/// A remote reader is refused the live meeting.
fn refuse_live(hidden: &[String], meeting: &str) -> Result<(), &'static str> {
    if hidden.iter().any(|live| live == meeting) { Err(RECORDING) } else { Ok(()) }
}

/// After a document was cut or joined: its people are counted again, and its summary is written again when an engine can.
fn settle_parts(controller: &Controller, meetings: &[&str]) -> Result<(), &'static str> {
    let naming = naming_of(controller)?;
    let (summaries, set) = {
        let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
        let settings = tools.activity.preferences().meetings;
        (tools.meetings.summaries(), settings.summaries_enabled && settings.summary.engine != settings::Engine::Unset)
    };
    for meeting in meetings {
        naming.recount(meeting)?;
        if set {
            // The parts are saved already: a summary that cannot start says so in its own document.
            let _ = summaries.update(meeting);
        }
    }
    Ok(())
}

/// The title that a recording has until the person or its call gives it one: the program and the time.
pub fn title_at(app: Option<&str>, started_at: u64) -> String {
    let at = i64::try_from(started_at).ok().and_then(|at| chrono::DateTime::from_timestamp(at, 0)).unwrap_or_default().with_timezone(&chrono::Local);
    let program = app.and_then(|key| detect::KNOWN.iter().find(|app| app.key == key)).map(|app| format!("{} ", app.name)).unwrap_or_default();
    format!("{program}{}", at.format("%Y-%m-%d %H:%M"))
}

fn vault_of(controller: &Controller) -> Result<(Arc<Vault>, Settings), &'static str> {
    let tools = controller.lock().map_err(crate::journal::because("workerUnavailable"))?;
    Ok((tools.meetings.vault(), tools.activity.preferences().meetings))
}

/// The vault as a request finds it. With "Ask for Touch ID" off it opens by itself, once the Keychain may be read
/// (`keychain_gate`). With it on, the person unlocks first (`UnlockMeetings`), and a locked vault answers `meetingsLocked`,
/// also to a device that reads it.
fn readable(controller: &Controller) -> Result<Arc<Vault>, &'static str> {
    let (vault, settings) = vault_of(controller)?;
    if !settings.require_touch_id && crate::keychain_gate::is_open() {
        vault.open_by_itself();
    }
    Ok(vault)
}

/// The vault for what the person sets up before their first meeting (their words, the types and tags). The first of them
/// makes the vault, as the first meeting does, and an empty vault asks nothing.
fn made(controller: &Controller) -> Result<Arc<Vault>, &'static str> {
    let vault = vault_of(controller)?.0;
    make(&vault)?;
    Ok(vault)
}

fn make(vault: &Vault) -> Result<(), &'static str> {
    if vault.state().exists { Ok(()) } else { vault.unlock(false) }
}

/// Turning "Ask for Touch ID" off opens the library for whoever is there, so only an open vault takes it: otherwise the
/// switch would be a way around the question it asks. The view unlocks first (`UnlockMeetings`).
fn keeps_lock(vault: &Vault, current: &Settings, next: &Settings) -> Result<(), &'static str> {
    let state = vault.state();
    if current.require_touch_id && !next.require_touch_id && state.exists && state.locked { Err(vault::LOCKED) } else { Ok(()) }
}

/// After the person answered the lock: whether "Ask for Touch ID" went off now because an older version had turned it on by
/// itself (`Preferences::settle_meetings_lock`). A failed save leaves it as it was, for the next unlock.
fn settle_lock(controller: &Controller) -> bool {
    let Ok(mut tools) = controller.lock() else { return false };
    let mut preferences = tools.activity.preferences();
    preferences.settle_meetings_lock() && tools.activity.save_preferences(preferences).is_ok()
}

/// What a view may still ask while the vault is open for a recording only (`Vault::shut`): the recorder, the settings, the
/// models and the unlock, which read nothing of a meeting, and the recording that runs, which the floating window shows.
/// Everything else finds a locked vault, also a request that does not exist yet.
fn passes_shut(request: &Request, running: Option<&str>) -> bool {
    use Request::*;
    match request {
        GetMeetingsState | OpenMeetingAudioSettings | GetMeetingSources | StartMeetingRecording { .. } | StopMeetingRecording | PauseMeetingRecording { .. }
        | ResumeMeetingRecording { .. } | AnswerMeetingPrompt { .. } | SaveMeetingsSettings { .. } | SetMeetingEngine { .. } | SetMeetingLiveFormat { .. }
        | SetMeetingAutoOrganize { .. } | SetMeetingSpeechModel { .. } | TestMeetingEngine { .. } | StartMeetingPlanSignIn { .. } | CancelMeetingPlanSignIn
        | PollMeetingPlanSignIn | RefreshMeetingPlanUsage | SignOutMeetingPlan { .. } | ListMeetingModels { .. } | GetMeetingBalance { .. }
        | DownloadMeetingModel { .. } | PauseMeetingModel { .. } | CancelMeetingModel { .. } | DeleteMeetingModel { .. } | UnlockMeetings | LockMeetings
        // These two prove the person themselves, or hold the recovery phrase.
        | CreateMeetingRecoveryPhrase | RecoverMeetings { .. } => true,
        UpdateMeeting { id, .. } | UpdateMeetingSummary { id } | RegenerateMeetingSummary { id, .. } | RetryMeetingTranscription { id } => running == Some(id),
        NameMeetingSpeaker { meeting, .. } | RejectMeetingName { meeting, .. } => running == Some(meeting),
        _ => false,
    }
}

/// Saves one change to the settings, with the rest of the preferences as they are.
fn save(controller: &Controller, change: impl FnOnce(&mut Settings)) -> Result<Value, &'static str> {
    let mut tools = controller.lock().map_err(crate::journal::because("saveFailed"))?;
    let mut preferences = tools.activity.preferences();
    preferences.change_meetings(change);
    tools.activity.save_preferences(preferences)?;
    Ok(Value::Null)
}

/// "Delete the transcript", refused while the recording or its end pass still writes the transcript (the menu says so too).
fn keep_only_summary(vault: &Vault, meeting: &str) -> Result<(), &'static str> {
    let read = vault.read(meeting)?;
    if read.transcribing || read.improving {
        return Err(TRANSCRIPT_IN_USE);
    }
    vault.keep_only_summary(meeting)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_is_not_turned_off_while_the_vault_is_locked() {
        let system = fake::system();
        let root = crate::test_support::fresh_path("lw-meetings-keep-lock");
        let vault = Vault::new(root.join("meetings"), system.secrets, system.verification, system.session_activity);
        let (on, off) = (Settings { require_touch_id: true, ..Settings::default() }, Settings::default());
        assert!(keeps_lock(&vault, &on, &off).is_ok(), "no vault yet: nothing to protect");
        vault.unlock(false).unwrap();
        assert!(keeps_lock(&vault, &on, &off).is_ok(), "the person already opened it");
        vault.lock();
        assert_eq!(keeps_lock(&vault, &on, &off), Err(vault::LOCKED));
        assert!(keeps_lock(&vault, &on, &on).is_ok(), "the other settings save while it is locked");
        assert!(keeps_lock(&vault, &off, &on).is_ok());
        let guard = vault.recording();
        vault.unlock_to_record(true).unwrap();
        assert_eq!(keeps_lock(&vault, &on, &off), Err(vault::LOCKED), "open for a recording only is locked for the person");
        drop(guard);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_types_and_tags_open_before_the_first_meeting_and_a_locked_vault_stays_locked() {
        let system = fake::system();
        let root = crate::test_support::fresh_path("lw-meetings-made");
        let vault = Vault::new(root.join("meetings"), system.secrets, system.verification, system.session_activity);
        assert_eq!(vault.organization_view().err(), Some(vault::LOCKED));
        make(&vault).unwrap();
        assert!(!vault.organization_view().unwrap().kinds.is_empty());
        vault.lock();
        make(&vault).unwrap();
        assert_eq!(vault.organization_view().err(), Some(vault::LOCKED), "a vault that exists waits for the person");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_transcript_of_a_meeting_that_records_or_improves_is_not_deleted() {
        let system = fake::system();
        let root = crate::test_support::fresh_path("lw-meetings-keep-busy");
        let vault = Vault::new(root.join("meetings"), system.secrets, system.verification, system.session_activity);
        vault.unlock(false).unwrap();
        let id = vault.create_meeting(vault::Meta { transcribing: true, ..vault::Meta::default() }).unwrap();
        assert_eq!(keep_only_summary(&vault, &id), Err(TRANSCRIPT_IN_USE));
        vault.edit_meta(&id, |meta| {
            meta.transcribing = false;
            meta.improving = true;
        }).unwrap();
        assert_eq!(keep_only_summary(&vault, &id), Err(TRANSCRIPT_IN_USE));
        assert!(!vault.read(&id).unwrap().summary_only);
        vault.edit_meta(&id, |meta| meta.improving = false).unwrap();
        assert_eq!(keep_only_summary(&vault, &id), Ok(()));
        assert!(vault.read(&id).unwrap().summary_only);
        let _ = std::fs::remove_dir_all(root);
    }
    use crate::platform::{fake, Reason, Support};

    fn meetings(support: Support) -> Meetings {
        let system = fake::system();
        let vault = Vault::new(crate::test_support::temp_root().join("lw-meetings-unused"), system.secrets.clone(), system.verification, system.session_activity);
        Meetings::new(Arc::new(fake::MeetingSupport(support)), Arc::new(vault), system.meeting_audio, system.meeting_screen, system.transcriber, system.speakers, system.language_model, system.model_servers, system.secrets, crate::test_support::temp_root().join("lw-meetings-models-unused"))
    }

    #[test]
    fn a_vault_that_is_open_for_a_recording_only_answers_nothing_about_other_meetings() {
        let (running, other) = ("00000000000000aa", "00000000000000bb");
        let request = |command: &str, args: Value| serde_json::from_value::<Request>(serde_json::json!({ "command": command, "args": args })).unwrap();
        let passes = |command: &str, args: Value| passes_shut(&request(command, args), Some(running));
        for command in ["getMeetingsState", "stopMeetingRecording", "unlockMeetings"] {
            assert!(passes_shut(&serde_json::from_value(serde_json::json!({ "command": command })).unwrap(), Some(running)), "{command}");
        }
        assert!(passes("updateMeeting", serde_json::json!({ "id": running, "change": { "title": "x" } })));
        assert!(!passes("updateMeeting", serde_json::json!({ "id": other, "change": { "title": "x" } })));
        assert!(!passes("getMeeting", serde_json::json!({ "id": other })));
        assert!(!passes("listMeetings", serde_json::json!({ "filter": {} })));
        assert!(!passes("searchMeetings", serde_json::json!({ "query": "x", "filter": {} })));
        assert!(!passes("deleteMeeting", serde_json::json!({ "id": running })));
        assert!(!passes("splitMeeting", serde_json::json!({ "id": other, "segment": 1 })));
        for command in ["listMeetingVoices", "getMeetingOrganization", "getMeetingGlossary"] {
            assert!(!passes_shut(&serde_json::from_value(serde_json::json!({ "command": command })).unwrap(), Some(running)), "{command}");
        }
    }

    #[test]
    fn detection_is_the_power_of_the_tool_and_a_device_without_support_stays_off() {
        let mut tool = meetings(Support::Supported);
        assert_eq!(tool.status().mode, "off");
        assert!(tool.status().supported);
        tool.set_active(true);
        assert_eq!(tool.status().mode, "manual");
        assert!(tool.state().detecting && tool.state().recording.is_none());
        tool.set_active(false);
        assert_eq!(tool.status().mode, "off");

        let mut old = meetings(Support::Unsupported(Reason::SystemVersion));
        old.set_active(true);
        assert_eq!(old.status().mode, "off");
        assert!(!old.status().supported);
        assert_eq!(old.state().reason, Some(Reason::SystemVersion));
    }

    #[test]
    fn only_a_remote_origin_is_kept_from_the_meeting_that_records() {
        // The one that records, and one that waits on hold.
        let live = || vec!["m1".to_owned(), "m3".to_owned()];
        assert_eq!(hidden(true, live()), live());
        assert!(hidden(false, live()).is_empty());
        assert!(hidden(true, Vec::new()).is_empty());
        assert_eq!(refuse_live(&hidden(true, live()), "m1"), Err(RECORDING));
        assert_eq!(refuse_live(&hidden(true, live()), "m3"), Err(RECORDING));
        assert_eq!(refuse_live(&hidden(true, live()), "m2"), Ok(()));
        assert_eq!(refuse_live(&hidden(false, live()), "m1"), Ok(()));
    }

    #[test]
    fn the_voice_window_never_opens_without_an_input_the_person_chose() {
        assert_eq!(voice_device(None), Err(voice::NO_INPUT));
        assert_eq!(voice_device(Some(String::new())), Err("badRequest"));
        assert_eq!(voice_device(Some("usb".into())), Ok("usb".to_owned()));
    }

    #[test]
    fn a_model_for_one_run_must_be_listed_with_an_effort_it_takes() {
        use settings::{Effort, Engine, Plan};
        let listed = vec![
            engine::effort::ModelChoice { id: "fast".into(), name: "Fast".into(), efforts: Vec::new(), cost: None, own: None, router: None, sees: None },
            engine::effort::ModelChoice { id: "deep".into(), name: "Deep".into(), efforts: vec![Effort::Low, Effort::Medium], cost: None, own: None, router: None, sees: None },
        ];
        assert_eq!(check_listed(&listed, "deep", Some(Effort::Medium)), Ok(()));
        assert_eq!(check_listed(&listed, "deep", None), Ok(()));
        assert_eq!(check_listed(&listed, "deep", Some(Effort::High)), Err("badRequest"));
        assert_eq!(check_listed(&listed, "fast", Some(Effort::Low)), Err("badRequest"));
        assert_eq!(check_listed(&listed, "made-up", None), Err("badRequest"));
        assert_eq!(run_model(&Engine::Unset), None);
        assert_eq!(run_model(&Engine::Plan { plan: Plan::Copilot, model: None }), None);
        assert_eq!(run_model(&Engine::Plan { plan: Plan::Copilot, model: Some("deep".into()) }), Some("deep"));
        assert_eq!(run_model(&Engine::Provider { server: "s".into(), model: "m".into(), suggested: false }), Some("m"));
    }

    #[test]
    fn the_state_names_the_reason_in_the_words_of_the_webview() {
        let state = serde_json::to_value(meetings(Support::Unsupported(Reason::Processor)).state()).unwrap();
        assert_eq!(state["supported"], false);
        assert_eq!(state["reason"], "processor");
    }
}
