//! Meetings: follows a meeting on this device and leaves a private record of it.
//!
//! This is the skeleton that the later stages fill (see `docs/design/meetings/build-plan.md`):
//! - `settings`: the rows of the Ajustes tab, saved in the preferences file.
//! - `model`: the shapes of the library that the vault (S1) stores and the library view (S6) shows.
//! - this file: the tool (`Meetings`, its status for the header) and `run`, which answers every `Meetings*` request
//!   of `dispatch::Request`. A request whose stage is not built answers `NOT_YET`.
//!
//! Hard rules for every stage: nothing of a meeting reaches the disk in plain, audio lives in memory only while it is
//! transcribed, only the person at this device starts a recording (`Access::LocalOnly`), and no log, title or
//! notification holds the content of a meeting: ids only.

pub mod model;
pub mod settings;

use crate::{dispatch::Request, platform, Controller};
use serde::Serialize;
use serde_json::Value;
use std::{sync::Arc, time::Instant};

pub use settings::Settings;

/// The answer of a request that a later stage builds. The webview shows `meetingsNotYet`.
pub const NOT_YET: &str = "meetingsNotYet";
/// The answer of a request that needs a device that supports meetings.
pub const UNSUPPORTED: &str = "meetingsUnsupported";
/// The answer for an id that names no meeting.
pub const NOT_FOUND: &str = "meetingNotFound";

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
}

/// A recording that runs now.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub id: String,
    pub seconds: u64,
    pub paused: bool,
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
    pub models: model::Models,
}

pub struct Meetings {
    support: Arc<dyn platform::MeetingSupport>,
    /// When detection turned on. Detection itself is built in S2.
    detecting: Option<Instant>,
}

impl Meetings {
    pub fn new(support: Arc<dyn platform::MeetingSupport>) -> Self {
        Self { support, detecting: None }
    }

    pub fn status(&self) -> Status {
        Status {
            mode: if self.detecting.is_some() { "manual" } else { "off" },
            supported: self.support.support().is_supported(),
            seconds_left: None,
            elapsed_seconds: self.detecting.map(|since| since.elapsed().as_secs()),
            error: None,
        }
    }

    /// Turns meeting detection on or off. A device that does not support meetings stays off.
    pub fn set_active(&mut self, active: bool) {
        self.detecting = match (active, self.detecting) {
            (true, None) if self.support.support().is_supported() => Some(Instant::now()),
            (true, current) => current,
            (false, _) => None,
        };
    }

    pub fn state(&self) -> State {
        let support = self.support.support();
        State { supported: support.is_supported(), reason: support.reason(), detecting: self.detecting.is_some(), recording: None, models: model::Models::default() }
    }
}

fn json<T: Serialize>(value: T) -> Result<Value, &'static str> {
    serde_json::to_value(value).map_err(|_| "workerUnavailable")
}

/// A name or a query from the webview: one bounded line of text.
fn text(text: &str) -> Result<(), &'static str> {
    if text.len() > 500 || text.chars().any(char::is_control) { Err("badRequest") } else { Ok(()) }
}

fn id(id: &str) -> Result<(), &'static str> {
    if model::valid_id(id) { Ok(()) } else { Err("badRequest") }
}

/// Answers a `Meetings*` request. Dispatch has already checked the access: starting, stopping and configuring are
/// Local-only, and the library is read by a device with `Capability::Meetings`. Every request runs on the device of
/// the window that sent it. A stage that is not built answers `NOT_YET`.
pub fn run(request: Request, controller: &Controller) -> Result<Value, &'static str> {
    use Request::*;
    match request {
        GetMeetingsState => json(controller.lock().map_err(|_| "workerUnavailable")?.meetings.state()),
        SaveMeetingsSettings { settings } => {
            settings.validate()?;
            save(controller, |current| *current = settings)
        }
        SetMeetingEngine { engine } => {
            engine.validate()?;
            save(controller, |current| current.engine = engine)
        }
        // S2: capture and detection.
        StartMeetingRecording => {
            if controller.lock().map_err(|_| "workerUnavailable")?.meetings.state().supported { Err(NOT_YET) } else { Err(UNSUPPORTED) }
        }
        StopMeetingRecording | MarkMeetingMoment => Err(NOT_YET),
        PauseMeetingRecording { paused: _paused } | AnswerMeetingPrompt { record: _paused } => Err(NOT_YET),
        // S5: engines and local models.
        TestMeetingEngine => Err(NOT_YET),
        DownloadMeetingModel { model: _model } => Err(NOT_YET),
        // S1: the vault.
        UnlockMeetings | LockMeetings | CreateMeetingRecoveryPhrase => Err(NOT_YET),
        // S6: the library. Until the vault exists the library is empty.
        ListMeetings { filter: _filter } => json(model::Library::default()),
        SearchMeetings { query, filter: _filter } => {
            text(&query)?;
            json(Vec::<model::Item>::new())
        }
        GetMeeting { id: meeting } => {
            id(&meeting)?;
            Err(NOT_FOUND)
        }
        UpdateMeeting { id: meeting, change: _change } => {
            id(&meeting)?;
            Err(NOT_YET)
        }
        DeleteMeeting { id: meeting } | KeepOnlyMeetingSummary { id: meeting } => {
            id(&meeting)?;
            Err(NOT_YET)
        }
        // S7: voices.
        ListMeetingVoices => json(Vec::<Value>::new()),
        RenameMeetingVoice { id: voice, name } => {
            id(&voice)?;
            text(&name)?;
            Err(NOT_YET)
        }
        DeleteMeetingVoice { id: voice } => {
            id(&voice)?;
            Err(NOT_YET)
        }
        NameMeetingSpeaker { meeting, voice, name } => {
            id(&meeting)?;
            id(&voice)?;
            text(&name)?;
            Err(NOT_YET)
        }
        _ => Err("badRequest"),
    }
}

/// Saves one change to the settings, with the rest of the preferences as they are.
fn save(controller: &Controller, change: impl FnOnce(&mut Settings)) -> Result<Value, &'static str> {
    let mut tools = controller.lock().map_err(|_| "saveFailed")?;
    let mut preferences = tools.activity.preferences();
    change(&mut preferences.meetings);
    tools.activity.save_preferences(preferences)?;
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{fake, Reason, Support};

    fn meetings(support: Support) -> Meetings {
        Meetings::new(Arc::new(fake::MeetingSupport(support)))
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
    fn the_state_names_the_reason_in_the_words_of_the_webview() {
        let state = serde_json::to_value(meetings(Support::Unsupported(Reason::Processor)).state()).unwrap();
        assert_eq!(state["supported"], false);
        assert_eq!(state["reason"], "processor");
    }
}
