//! The settings of Meetings: one row of the Ajustes tab each (storytelling, section 9). They are saved in the
//! preferences file, so nothing of a meeting is in them. Only the person at this device changes them.

use serde::{Deserialize, Serialize};

/// What happens when a meeting app opens the microphone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OnStart {
    /// Ask first ("Grabar" or "Ahora no"). A prompt that nobody answers records nothing.
    Ask,
    /// Record by itself, after a short count that the person can stop. The welcome screen says so and offers the switch.
    #[default]
    Record,
}

/// What the floating window shows when it opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FloatingMode {
    Text,
    Summary,
    /// The transcript on the left and the summary on the right.
    #[default]
    Both,
}

/// The shortest and the longest interval of the running summary, in seconds. Shorter would send a cloud engine a request
/// before the last one ends.
pub const LIVE_SUMMARY_MIN: u32 = 30;
pub const LIVE_SUMMARY_MAX: u32 = 240 * 60;

/// The running summary used to be a choice of words. A file that still has one reads as the nearest interval: "every5"
/// and "every10" as 5 and 10 minutes, "atEnd" and "onDemand" as off (the final summary and "Actualizar resumen" work
/// either way, so both meant the same). A number is seconds; the file of the version that counted minutes is read through
/// `legacy_minutes`.
fn live_seconds<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Seconds(u32),
        Old(String),
    }
    match Saved::deserialize(deserializer)? {
        Saved::Seconds(seconds) => Ok(seconds),
        Saved::Old(old) => match old.as_str() {
            "every5" => Ok(300),
            "every10" => Ok(600),
            "atEnd" | "onDemand" => Ok(0),
            _ => Err(serde::de::Error::custom("unknown live summary")),
        },
    }
}

/// The language of the summary. The transcript keeps the language of each phrase either way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SummaryLanguage {
    #[default]
    AsSpoken,
    Es,
    En,
}

/// The languages that people speak in the meeting. The transcript is always written in one of them, never in another
/// (`meetings_wire::language::Guard` keeps the language of the meeting and changes it only when another wins clearly).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SpokenLanguage {
    /// Spanish and English: the meeting keeps the one it started in. Also what an older "mixed" choice reads as.
    #[default]
    #[serde(alias = "mixed")]
    Auto,
    Es,
    En,
    /// The two languages of `Settings::spoken_pair`.
    Pair,
}

/// The languages that the speech model writes and the app offers.
pub const PAIRABLE: [&str; 9] = ["es", "en", "pt", "fr", "de", "it", "nl", "pl", "ja"];

fn default_pair() -> [String; 2] {
    ["es".into(), "en".into()]
}

/// The plans of the person. ChatGPT and Copilot sign in inside the app (S5), with a token that is not an official API. Claude
/// is the program of Anthropic with its own session (`engine::claude`), and writes only the summaries. An older build does not
/// know it, so on disk it sits at the root of the preferences (`preferences::save`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Plan {
    Chatgpt,
    Copilot,
    Claude,
}

/// The one AI engine that writes the summary. It only ever gets transcript text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Engine {
    /// Not chosen yet: meetings are recorded and transcribed, and their summaries wait until the person picks an engine.
    /// Nothing leaves the device. A file of a version with Gemma on this device says `local`: it waits for a choice too.
    #[default]
    #[serde(alias = "local")]
    Unset,
    /// A function of the prompt in place of a service (`Engines::set_test`).
    #[cfg(test)]
    Test,
    /// A plan that the person signed in to, and the model chosen there. No model is the suggested one of the job.
    Plan { plan: Plan, #[serde(default, skip_serializing_if = "Option::is_none")] model: Option<String> },
    /// A provider server of the shared providers list (the one Proxy uses), and the model chosen there. `suggested` says that
    /// the person took a suggested model (OpenRouter), so the job goes on to the newest of its family; a plan says the same
    /// with no model. On disk the mark sits at the root of the preferences (`preferences::save`), so a version that does not
    /// know it still reads the rest.
    Provider {
        server: String,
        model: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        suggested: bool,
    },
}

/// How much an engine thinks before it answers. Each service takes it its own way (`engine::effort`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Effort {
    Low,
    Medium,
    High,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// The jobs of the engine. Each has a profile of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    /// Live formatting of the transcript: punctuation, capitals, joining. It wants a fast model.
    Format,
    /// The running summary, the final summary and the title.
    Summary,
    /// Whether a frame of the meeting window shows shared content, and where: it needs a model that sees images.
    Slides,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::Format, Role::Summary, Role::Slides];

    /// How the use of a meeting names the job.
    pub fn job(self) -> &'static str {
        match self {
            Role::Format => "format",
            Role::Summary => "summary",
            Role::Slides => "slides",
        }
    }
}

/// An engine, and how much it thinks. The model is part of the engine.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Profile {
    pub engine: Engine,
    pub effort: Option<Effort>,
}

impl Profile {
    /// The documented pick for a job when the person chooses an engine: the fast model for formatting, the main one for
    /// the summary, with the effort that goes with it (`engine::effort`).
    #[cfg(test)]
    pub fn suggested(engine: Engine, role: Role) -> Self {
        let effort = match &engine {
            Engine::Plan { plan, .. } => super::engine::effort::suggested_effort(*plan, role),
            _ => Effort::Low,
        };
        Self { engine: super::engine::effort::with_suggested_model(engine, role), effort: Some(effort) }
    }

    /// This profile with what "Regenerar resumen" chose: another engine, another model of it, another effort.
    pub fn chosen(mut self, engine: Option<Engine>, model: Option<String>, effort: Option<Effort>) -> Self {
        if let Some(engine) = engine {
            self.engine = engine;
        }
        match (&mut self.engine, model) {
            // A model named for one run is that one, and not the newest of its family.
            (Engine::Provider { model: current, suggested, .. }, Some(model)) => {
                *suggested = false;
                *current = model;
            }
            (Engine::Plan { model: current, .. }, Some(model)) => *current = Some(model),
            _ => {}
        }
        if effort.is_some() {
            self.effort = effort;
        }
        self
    }
}

/// The model that a job used last while it follows the suggestion of the app, with the engine that it was read for: what
/// says that a suggestion changed. The app keeps it at the root of the preferences; it is no setting of the person.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Followed {
    pub role: Role,
    pub engine: Engine,
    pub model: String,
}

/// A file from before the profiles holds the engine alone.
fn profile_or_engine<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Profile, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Profile(Profile),
        Engine(Engine),
    }
    Ok(match Saved::deserialize(deserializer)? {
        Saved::Profile(profile) => profile,
        Saved::Engine(engine) => Profile { engine, effort: None },
    })
}

/// Where the call to the engine leaves from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Output {
    #[default]
    Direct,
    /// Through a paired device: its key and its way out stay there.
    Device { device: String },
    /// Through the Shared internet of a hub that controls this device, or another device that the hub bridges (`via`).
    Hub {
        hub: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via: Option<String>,
    },
}

/// When the vault asks for Touch ID again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Relock {
    #[default]
    ScreenLock,
    Idle10,
}

/// How long the full transcript stays. After that only the summary does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Retention {
    #[default]
    Always,
    Days30,
    Days7,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    // General
    pub on_start: OnStart,
    pub floating_mode: FloatingMode,
    /// Seconds between the updates of the running summary, from 30 s; 0 is off (only "Actualizar resumen" and the end update it).
    #[serde(alias = "liveSummary", deserialize_with = "live_seconds")]
    pub live_summary_seconds: u32,
    /// What a file of the version that counted minutes holds. `migrate` turns it into `live_summary_seconds` at load.
    #[serde(skip_serializing)]
    pub live_summary_minutes: Option<u32>,
    /// Keep pictures of shared screens. Never of people.
    pub shared_screens: bool,
    /// Read the highlighted name on the meeting window to propose voice names.
    pub propose_names: bool,
    pub summary_language: SummaryLanguage,
    /// The person's own instructions for the summary (the editable part of the prompt). `None` is the original.
    pub summary_instructions: Option<String>,
    /// What people speak in the meetings, for the transcription.
    pub spoken_language: SpokenLanguage,
    /// The two languages of `SpokenLanguage::Pair`.
    #[serde(deserialize_with = "read_pair")]
    pub spoken_pair: [String; 2],
    /// How the person's own name reads in an export ("Tu voz"). `None` writes "Tú" / "You". On disk it sits at the root of
    /// the preferences (`preferences::save`), so a version that does not know it still reads the rest.
    pub owner_name: Option<String>,
    // Inteligencia
    /// The engine of the live formatting.
    pub format: Profile,
    /// Whether AI formatting of the transcript runs (live or at the end). On by default.
    /// On disk it sits at the root of the preferences (`preferences::save`), so a version that does not know it still reads the rest.
    pub format_enabled: bool,
    /// The engine of the summaries. An older file called it `engine`.
    #[serde(alias = "engine", deserialize_with = "profile_or_engine")]
    pub summary: Profile,
    /// Whether running and final summaries are written automatically. On by default.
    /// On disk it sits at the root of the preferences (`preferences::save`), so a version that does not know it still reads the rest.
    pub summaries_enabled: bool,
    /// The engine that looks at the frames of shared screens. On disk it sits at the root of the preferences
    /// (`preferences::save`), so a version that does not know it still reads the rest.
    pub slides: Profile,
    /// What to do when a plan has little left. On disk it sits at the root of the preferences (`preferences::save`), so a
    /// version that does not know it still reads the rest.
    pub plan_limit: PlanLimit,
    /// What a file of a version with Gemma on this device holds (write the summary here when the engine fails). It is read and
    /// dropped, so the rest of the settings still loads.
    #[serde(skip_serializing)]
    pub fallback_local: Option<bool>,
    /// Correct the text while the meeting runs (more calls and credit). Off, the formatting runs once when the meeting ends.
    /// On disk it sits at the root of the preferences (`preferences::save`), so a version that does not know it still reads
    /// the rest.
    pub live_format: bool,
    /// After a meeting, put its type, tags and folder in place by itself (with Undo). Off, they wait as suggestions. On by
    /// default. On disk it sits at the root of the preferences (`preferences::save`), so a version that does not know it
    /// still reads the rest.
    pub auto_organize: bool,
    /// The person's own base criteria of "Reorganize" (`organize::reorganize`). `None` is ours, and only a text that differs
    /// from ours is kept. On disk it sits at the root of the preferences (`preferences::save`), so a version that does not
    /// know it still reads the rest.
    pub organize_criteria: Option<String>,
    /// Start the person's own model server (Ollama, LM Studio) when a job needs it and it does not run, and stop it again
    /// when the app started it and nothing else uses it. On by default. On disk it sits at the root of the preferences
    /// (`preferences::save`), so a version that does not know it still reads the rest.
    pub own_server_start: bool,
    /// Send OpenRouter's calls only to endpoints with zero data retention (`provider.zdr`), and list only the models that have
    /// one. Off by default. On disk it sits at the root of the preferences (`preferences::save`), so a version that does not
    /// know it still reads the rest.
    pub openrouter_zdr: bool,
    // Conexión
    pub output: Output,
    // Privacidad
    /// Asks for Touch ID or the password before Meetings shows. The encryption never depends on it. Off by default: it is
    /// for a device that other people use too.
    pub require_touch_id: bool,
    pub relock: Relock,
    pub keep_transcripts: Retention,
    /// The first-use steps (permissions, summaries, downloads, test) are done or were set aside with Listo.
    pub first_use_done: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on_start: OnStart::default(),
            floating_mode: FloatingMode::default(),
            live_summary_seconds: 600,
            live_summary_minutes: None,
            slides: Profile::default(),
            shared_screens: true,
            propose_names: true,
            summary_language: SummaryLanguage::default(),
            summary_instructions: None,
            spoken_language: SpokenLanguage::default(),
            spoken_pair: default_pair(),
            owner_name: None,
            format: Profile::default(),
            format_enabled: true,
            summary: Profile::default(),
            summaries_enabled: true,
            plan_limit: PlanLimit::default(),
            fallback_local: None,
            live_format: false,
            auto_organize: true,
            own_server_start: true,
            openrouter_zdr: false,
            organize_criteria: None,
            output: Output::default(),
            require_touch_id: false,
            relock: Relock::default(),
            keep_transcripts: Retention::default(),
            first_use_done: false,
        }
    }
}

/// What happens when a plan (ChatGPT, Copilot) has less than `percent` left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LimitAction {
    Off,
    /// The bell says it, and the plan is still used.
    #[default]
    Warn,
    /// The plan is not called: the summary waits.
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlanLimit {
    pub action: LimitAction,
    /// Percent left under which `action` applies.
    pub percent: u8,
}

impl Default for PlanLimit {
    fn default() -> Self {
        Self { action: LimitAction::Warn, percent: 20 }
    }
}

pub const PLAN_LIMIT_MIN: u8 = 5;
pub const PLAN_LIMIT_MAX: u8 = 90;

/// The longest id of a server, a model or a device that a setting names.
const NAME_MAX: usize = 200;
/// The longest name that the person gives for their own voice, in characters.
const OWNER_NAME_MAX: usize = 60;

/// The owner's name as this build keeps it: no control characters, trimmed, at most `OWNER_NAME_MAX` characters, and no
/// name at all when nothing is left.
pub fn clean_owner_name(name: String) -> Option<String> {
    let kept: String = name.chars().filter(|c| !c.is_control()).collect();
    let short: String = kept.trim().chars().take(OWNER_NAME_MAX).collect();
    let short = short.trim_end();
    (!short.is_empty()).then(|| short.to_owned())
}

impl Settings {
    /// Checks what the types cannot: a name is one bounded line. Whether a server, a model or a device exists is
    /// checked where it is used (S5), because it can go away later.
    /// What the transcription listens for.
    pub fn language(&self) -> crate::platform::Language {
        use crate::platform::Language;
        match self.spoken_language {
            SpokenLanguage::Auto => Language::Auto,
            SpokenLanguage::Es => Language::Es,
            SpokenLanguage::En => Language::En,
            SpokenLanguage::Pair => {
                let code = |text: &String| <[u8; 2]>::try_from(text.as_bytes()).unwrap_or(*b"en");
                Language::Pair(code(&self.spoken_pair[0]), code(&self.spoken_pair[1]))
            }
        }
    }

    pub fn profile_mut(&mut self, role: Role) -> &mut Profile {
        match role {
            Role::Format => &mut self.format,
            Role::Summary => &mut self.summary,
            Role::Slides => &mut self.slides,
        }
    }

    pub fn profile(&self, role: Role) -> &Profile {
        match role {
            Role::Format => &self.format,
            Role::Summary => &self.summary,
            Role::Slides => &self.slides,
        }
    }

    /// Whether a job is on.
    pub fn runs(&self, role: Role) -> bool {
        match role {
            Role::Format => self.format_enabled,
            Role::Summary => self.summaries_enabled,
            Role::Slides => self.shared_screens,
        }
    }

    /// Marks the jobs whose engine follows the suggestion by a name on disk (`preferences::save`).
    pub fn follow_suggested(&mut self, jobs: &[String]) {
        for role in Role::ALL {
            if let Engine::Provider { suggested, .. } = &mut self.profile_mut(role).engine {
                *suggested = jobs.iter().any(|job| job == role.job());
            }
        }
    }

    /// A file from before the choice of a suggested model was kept as such names the model alone. One that names a model that
    /// the app suggested then follows the suggestion from now on; what each job had is what the bell compares with.
    pub fn adopt_suggested(&mut self) -> Vec<Followed> {
        let mut adopted = Vec::new();
        for role in Role::ALL {
            let engine = &mut self.profile_mut(role).engine;
            let had = match engine {
                Engine::Plan { plan, model } if model.as_deref() == Some(super::engine::effort::suggested_model(*plan, role)) => model.take(),
                Engine::Provider { model, suggested, .. } if super::engine::effort::routed_models(role).contains(&model.as_str()) => {
                    *suggested = true;
                    Some(model.clone())
                }
                _ => None,
            };
            if let Some(model) = had {
                adopted.push(Followed { role, engine: engine.clone(), model });
            }
        }
        adopted
    }

    /// Moves a setting of an older version to where this one reads it.
    pub fn migrate(&mut self) {
        if let Some(minutes) = self.live_summary_minutes.take() {
            self.live_summary_seconds = minutes.saturating_mul(60).min(LIVE_SUMMARY_MAX);
        }
        // Earlier versions offered more languages. An unused pair never changes the active language.
        if !self.known_pair() {
            self.spoken_pair = default_pair();
            if self.spoken_language == SpokenLanguage::Pair {
                self.spoken_language = SpokenLanguage::Auto;
            }
        }
    }

    fn known_pair(&self) -> bool {
        self.spoken_pair.iter().all(|code| PAIRABLE.contains(&code.as_str()))
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        for role in Role::ALL {
            self.profile(role).engine.validate_for(role)?;
        }
        if !self.known_pair() {
            return Err("saveFailed");
        }
        if self.live_summary_seconds != 0 && !(LIVE_SUMMARY_MIN..=LIVE_SUMMARY_MAX).contains(&self.live_summary_seconds) {
            return Err("saveFailed");
        }
        if let Some(name) = &self.owner_name {
            if name.chars().count() > OWNER_NAME_MAX || name.chars().any(char::is_control) {
                return Err("saveFailed");
            }
        }
        if let Some(text) = &self.summary_instructions {
            if text.chars().count() > super::summary::prompt::MAX_INSTRUCTIONS || text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t')) {
                return Err("saveFailed");
            }
        }
        if self.organize_criteria.as_deref().is_some_and(|text| !super::organize::reorganize::valid_criteria(text)) {
            return Err("saveFailed");
        }
        self.output.validate()?;
        if !(PLAN_LIMIT_MIN..=PLAN_LIMIT_MAX).contains(&self.plan_limit.percent) {
            return Err("saveFailed");
        }
        Ok(())
    }
}

impl Output {
    pub fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::Direct => Ok(()),
            Self::Device { device } => word(device),
            Self::Hub { hub, via } => {
                word(hub)?;
                if let Some(via) = via {
                    word(via)?;
                    if via == hub {
                        return Err("saveFailed");
                    }
                }
                Ok(())
            }
        }
    }
}

impl Engine {
    pub fn validate(&self) -> Result<(), &'static str> {
        let name = |model: &str| if model.is_empty() || model.len() > NAME_MAX || model.chars().any(char::is_control) { Err("saveFailed") } else { Ok(()) };
        match self {
            Self::Provider { server, model, .. } => {
                word(server)?;
                name(model)?;
            }
            Self::Plan { plan: Plan::Claude, model: Some(model) } if !super::engine::claude::known_model(model) => return Err("saveFailed"),
            Self::Plan { model: Some(model), .. } => name(model)?,
            _ => {}
        }
        Ok(())
    }

    /// `validate`, and that the engine can do the job: Claude Code writes the summaries only.
    pub fn validate_for(&self, role: Role) -> Result<(), &'static str> {
        if role != Role::Summary && matches!(self, Self::Plan { plan: Plan::Claude, .. }) {
            return Err("saveFailed");
        }
        self.validate()
    }
}

/// Only loading old preferences repairs a malformed pair. A settings request must pass validation.
fn read_pair<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<[String; 2], D::Error> {
    Ok(<[String; 2]>::deserialize(deserializer).unwrap_or_default())
}

fn word(text: &str) -> Result<(), &'static str> {
    if text.is_empty() || text.len() > NAME_MAX || !text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Err("saveFailed");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_defaults_are_the_ones_of_the_story() {
        let settings = Settings::default();
        assert_eq!(settings.on_start, OnStart::Record);
        assert_eq!(settings.floating_mode, FloatingMode::Both);
        assert_eq!(settings.live_summary_seconds, 600);
        assert!(settings.shared_screens && settings.propose_names);
        assert_eq!(settings.summary_language, SummaryLanguage::AsSpoken);
        assert_eq!(settings.spoken_language, SpokenLanguage::Auto);
        assert_eq!((settings.format.clone(), settings.summary.clone()), (Profile::default(), Profile::default()));
        assert!(settings.format_enabled && settings.summaries_enabled);
        assert_eq!(settings.summary.engine, Engine::Unset, "nothing leaves the device until the person chooses");
        assert_eq!(settings.output, Output::Direct);
        assert!(!settings.require_touch_id, "the lock is for who shares the device, and the encryption does not need it");
        assert_eq!(settings.relock, Relock::ScreenLock);
        assert_eq!(settings.keep_transcripts, Retention::Always);
        assert_eq!(settings.validate(), Ok(()));
    }

    #[test]
    fn settings_round_trip_and_old_files_get_the_defaults() {
        let empty: Settings = serde_json::from_value(json!({})).unwrap();
        assert_eq!(empty, Settings::default());
        let chosen = Settings {
            summary: Profile { engine: Engine::Provider { server: "p-kimi".into(), model: "kimi-k2".into(), suggested: false }, effort: Some(Effort::Low) },
            output: Output::Device { device: "0123456789abcdef0123456789abcdef".into() },
            keep_transcripts: Retention::Days7,
            spoken_language: SpokenLanguage::Pair,
            spoken_pair: ["pt".into(), "it".into()],
            ..Settings::default()
        };
        let value = serde_json::to_value(&chosen).unwrap();
        assert_eq!(value["summary"], json!({"engine": {"kind": "provider", "server": "p-kimi", "model": "kimi-k2"}, "effort": "low"}));
        assert_eq!(value["keepTranscripts"], "days7");
        assert_eq!(value["spokenLanguage"], "pair");
        assert_eq!(value["spokenPair"], json!(["pt", "it"]));
        assert_eq!(value["liveSummarySeconds"], 600);
        assert!(value.get("liveSummaryMinutes").is_none());
        assert_eq!(serde_json::from_value::<Settings>(value).unwrap(), chosen);
        assert_eq!(chosen.validate(), Ok(()));
        for pair in [json!(["pt", "ca"]), json!(["it"])] {
            let mut old: Settings = serde_json::from_value(json!({"spokenLanguage": "pair", "spokenPair": pair})).unwrap();
            assert_eq!(old.validate(), Err("saveFailed"));
            old.migrate();
            assert_eq!(old.spoken_language, SpokenLanguage::Auto);
            assert_eq!(old.spoken_pair, default_pair());
            assert_eq!(old.validate(), Ok(()));
        }
    }

    #[test]
    fn an_older_file_with_one_engine_reads_as_the_summary_profile() {
        let old: Settings = serde_json::from_value(json!({"engine": {"kind": "plan", "plan": "chatgpt"}})).unwrap();
        assert_eq!(old.summary, Profile { engine: Engine::Plan { plan: Plan::Chatgpt, model: None }, effort: None });
        assert_eq!(old.format, Profile::default());
    }

    #[test]
    fn an_old_running_summary_choice_reads_as_the_nearest_interval() {
        let read = |old: &str| serde_json::from_value::<Settings>(json!({"liveSummary": old})).unwrap().live_summary_seconds;
        assert_eq!((read("every5"), read("every10"), read("atEnd"), read("onDemand")), (300, 600, 0, 0));
        assert_eq!(serde_json::from_value::<Settings>(json!({"liveSummarySeconds": 0})).unwrap().live_summary_seconds, 0);
        let valid = |seconds| Settings { live_summary_seconds: seconds, ..Settings::default() }.validate().is_ok();
        assert!(valid(0) && valid(LIVE_SUMMARY_MIN) && valid(LIVE_SUMMARY_MAX));
        assert!(!valid(LIVE_SUMMARY_MIN - 1) && !valid(LIVE_SUMMARY_MAX + 1));
    }

    #[test]
    fn a_file_of_the_version_with_gemma_keeps_every_other_setting_and_waits_for_an_engine() {
        let old: Settings = serde_json::from_value(json!({
            "ownerName": "Rey", "fallbackLocal": true,
            "format": {"engine": {"kind": "local"}}, "summary": {"engine": {"kind": "local"}, "effort": null},
        })).unwrap();
        assert_eq!(old.owner_name.as_deref(), Some("Rey"));
        assert_eq!((old.format.engine.clone(), old.summary.engine.clone()), (Engine::Unset, Engine::Unset));
        let saved = serde_json::to_value(&old).unwrap();
        assert!(saved.get("fallbackLocal").is_none(), "the old flag is not written again");
        assert_eq!(saved["summary"]["engine"]["kind"], "unset");
    }

    #[test]
    fn a_file_that_counted_minutes_reads_as_seconds() {
        let mut old: Settings = serde_json::from_value(json!({"liveSummaryMinutes": 5})).unwrap();
        old.migrate();
        assert_eq!(old.live_summary_seconds, 300);
        assert_eq!(serde_json::to_value(&old).unwrap()["liveSummarySeconds"], 300);
        let mut off: Settings = serde_json::from_value(json!({"liveSummaryMinutes": 0})).unwrap();
        off.migrate();
        assert_eq!(off.live_summary_seconds, 0);
    }

    #[test]
    fn a_setting_is_read_strictly_and_a_name_is_one_bounded_word() {
        assert!(serde_json::from_value::<Settings>(json!({"onStart": "never"})).is_err());
        assert!(serde_json::from_value::<Settings>(json!({"extra": 1})).is_err());
        let engine = |server: &str, model: &str| Settings {
            summary: Profile { engine: Engine::Provider { server: server.into(), model: model.into(), suggested: false }, effort: None },
            ..Settings::default()
        };
        assert_eq!(engine("p-1", "model").validate(), Ok(()));
        assert!(engine("", "model").validate().is_err());
        assert!(engine("a b", "model").validate().is_err());
        assert!(engine("p-1", "").validate().is_err());
        assert!(engine("p-1", "bad\nmodel").validate().is_err());
        assert!(engine(&"x".repeat(NAME_MAX + 1), "model").validate().is_err());
        let device = |id: &str| Settings { output: Output::Device { device: id.into() }, ..Settings::default() };
        assert!(device("../x").validate().is_err());
        let hub = |id: &str, via: Option<&str>| Settings {
            output: Output::Hub { hub: id.into(), via: via.map(str::to_owned) },
            ..Settings::default()
        };
        assert_eq!(hub("0123456789abcdef0123456789abcdef", None).validate(), Ok(()));
        assert_eq!(
            hub("0123456789abcdef0123456789abcdef", Some("fedcba9876543210fedcba9876543210")).validate(),
            Ok(())
        );
        assert!(hub("", None).validate().is_err());
        assert!(hub("../x", None).validate().is_err());
        assert!(hub("hub-1", Some("")).validate().is_err());
        assert!(hub("hub-1", Some("../x")).validate().is_err());
        assert!(hub("hub-1", Some("hub-1")).validate().is_err(), "a hub never bridges itself");
    }

    #[test]
    fn hub_output_round_trips_direct_and_bridged_and_omits_absent_via() {
        let direct = Settings {
            output: Output::Hub { hub: "0123456789abcdef0123456789abcdef".into(), via: None },
            ..Settings::default()
        };
        let value = serde_json::to_value(&direct).unwrap();
        assert_eq!(value["output"], json!({"kind": "hub", "hub": "0123456789abcdef0123456789abcdef"}));
        assert!(value["output"].get("via").is_none());
        assert_eq!(serde_json::from_value::<Settings>(value).unwrap(), direct);

        let bridged = Settings {
            output: Output::Hub {
                hub: "0123456789abcdef0123456789abcdef".into(),
                via: Some("fedcba9876543210fedcba9876543210".into()),
            },
            ..Settings::default()
        };
        let value = serde_json::to_value(&bridged).unwrap();
        assert_eq!(
            value["output"],
            json!({"kind": "hub", "hub": "0123456789abcdef0123456789abcdef", "via": "fedcba9876543210fedcba9876543210"})
        );
        assert_eq!(serde_json::from_value::<Settings>(value).unwrap(), bridged);
    }
}
