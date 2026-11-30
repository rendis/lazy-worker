//! The settings of Meetings: one row of the Ajustes tab each (storytelling, section 9). They are saved in the
//! preferences file, so nothing of a meeting is in them. Only the person at this device changes them.

use serde::{Deserialize, Serialize};

/// What happens when a meeting app opens the microphone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OnStart {
    /// Ask first ("Grabar" or "Ahora no"). A prompt that nobody answers records nothing.
    #[default]
    Ask,
    /// Record at once.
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

/// The longest interval of the running summary, in minutes.
pub const LIVE_SUMMARY_MAX: u32 = 240;

/// The running summary used to be a choice of words. A file that still has one reads as the nearest interval: "every5"
/// and "every10" as 5 and 10 minutes, "atEnd" and "onDemand" as off (the final summary and "Actualizar resumen" work
/// either way, so both meant the same).
fn live_minutes<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Minutes(u32),
        Old(String),
    }
    match Saved::deserialize(deserializer)? {
        Saved::Minutes(minutes) => Ok(minutes),
        Saved::Old(old) => match old.as_str() {
            "every5" => Ok(5),
            "every10" => Ok(10),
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

/// The languages that the user may pair, as Whisper codes.
pub const PAIRABLE: [&str; 10] = ["es", "en", "pt", "fr", "de", "it", "ca", "nl", "pl", "ja"];

fn default_pair() -> [String; 2] {
    ["es".into(), "en".into()]
}

/// The plans that sign in inside the app (S5). A plan's token is not an official API.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Plan {
    Chatgpt,
    Copilot,
}

/// The one AI engine that writes the summary. It only ever gets transcript text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Engine {
    /// Gemma 4 E4B on this device. It is the default, so a meeting never leaves without choosing.
    #[default]
    Local,
    /// A plan that the person signed in to.
    Plan { plan: Plan },
    /// A provider server of the shared providers list (the one Proxy uses), and the model chosen there.
    Provider { server: String, model: String },
}

/// Where the call to the engine leaves from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Output {
    #[default]
    Direct,
    /// Through a paired device: its key and its way out stay there.
    Device { device: String },
}

/// When the vault asks for Touch ID again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Relock {
    ScreenLock,
    #[default]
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
    /// Minutes between the updates of the running summary; 0 is off (only "Actualizar resumen" and the end update it).
    #[serde(alias = "liveSummary", deserialize_with = "live_minutes")]
    pub live_summary_minutes: u32,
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
    #[serde(deserialize_with = "pair_or_default")]
    pub spoken_pair: [String; 2],
    // Inteligencia
    pub engine: Engine,
    /// When the engine does not answer, write the summary on this device.
    pub fallback_local: bool,
    // Conexión
    pub output: Output,
    // Privacidad
    /// Cover the meetings while another app captures the screen.
    pub hide_on_capture: bool,
    pub require_touch_id: bool,
    pub relock: Relock,
    pub keep_transcripts: Retention,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on_start: OnStart::default(),
            floating_mode: FloatingMode::default(),
            live_summary_minutes: 10,
            shared_screens: true,
            propose_names: true,
            summary_language: SummaryLanguage::default(),
            summary_instructions: None,
            spoken_language: SpokenLanguage::default(),
            spoken_pair: default_pair(),
            engine: Engine::default(),
            fallback_local: false,
            output: Output::default(),
            hide_on_capture: true,
            require_touch_id: true,
            relock: Relock::default(),
            keep_transcripts: Retention::default(),
        }
    }
}

/// The longest id of a server, a model or a device that a setting names.
const NAME_MAX: usize = 200;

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

    pub fn validate(&self) -> Result<(), &'static str> {
        self.engine.validate()?;
        if self.spoken_pair.iter().any(|code| !PAIRABLE.contains(&code.as_str())) {
            return Err("saveFailed");
        }
        if self.live_summary_minutes > LIVE_SUMMARY_MAX {
            return Err("saveFailed");
        }
        if let Some(text) = &self.summary_instructions {
            if text.chars().count() > super::summary::prompt::MAX_INSTRUCTIONS || text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t')) {
                return Err("saveFailed");
            }
        }
        if let Output::Device { device } = &self.output {
            word(device)?;
        }
        Ok(())
    }
}

impl Engine {
    pub fn validate(&self) -> Result<(), &'static str> {
        if let Self::Provider { server, model } = self {
            word(server)?;
            if model.is_empty() || model.len() > NAME_MAX || model.chars().any(char::is_control) {
                return Err("saveFailed");
            }
        }
        Ok(())
    }
}

/// A saved pair that is not two known languages reads as the default.
fn pair_or_default<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<[String; 2], D::Error> {
    let pair = <[String; 2]>::deserialize(deserializer).unwrap_or_else(|_| default_pair());
    Ok(if pair.iter().all(|code| PAIRABLE.contains(&code.as_str())) { pair } else { default_pair() })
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
        assert_eq!(settings.on_start, OnStart::Ask);
        assert_eq!(settings.floating_mode, FloatingMode::Both);
        assert_eq!(settings.live_summary_minutes, 10);
        assert!(settings.shared_screens && settings.propose_names);
        assert_eq!(settings.summary_language, SummaryLanguage::AsSpoken);
        assert_eq!(settings.spoken_language, SpokenLanguage::Auto);
        assert_eq!(settings.engine, Engine::Local);
        assert!(!settings.fallback_local);
        assert_eq!(settings.output, Output::Direct);
        assert!(settings.hide_on_capture && settings.require_touch_id);
        assert_eq!(settings.relock, Relock::Idle10);
        assert_eq!(settings.keep_transcripts, Retention::Always);
        assert_eq!(settings.validate(), Ok(()));
    }

    #[test]
    fn settings_round_trip_and_old_files_get_the_defaults() {
        let empty: Settings = serde_json::from_value(json!({})).unwrap();
        assert_eq!(empty, Settings::default());
        let chosen = Settings {
            engine: Engine::Provider { server: "p-kimi".into(), model: "kimi-k2".into() },
            output: Output::Device { device: "0123456789abcdef0123456789abcdef".into() },
            keep_transcripts: Retention::Days7,
            spoken_language: SpokenLanguage::Pair,
            spoken_pair: ["pt".into(), "fr".into()],
            ..Settings::default()
        };
        let value = serde_json::to_value(&chosen).unwrap();
        assert_eq!(value["engine"], json!({"kind": "provider", "server": "p-kimi", "model": "kimi-k2"}));
        assert_eq!(value["keepTranscripts"], "days7");
        assert_eq!(value["spokenLanguage"], "pair");
        assert_eq!(value["spokenPair"], json!(["pt", "fr"]));
        assert_eq!(value["liveSummaryMinutes"], 10);
        assert_eq!(serde_json::from_value::<Settings>(value).unwrap(), chosen);
    }

    #[test]
    fn an_old_running_summary_choice_reads_as_the_nearest_interval() {
        let read = |old: &str| serde_json::from_value::<Settings>(json!({"liveSummary": old})).unwrap().live_summary_minutes;
        assert_eq!((read("every5"), read("every10"), read("atEnd"), read("onDemand")), (5, 10, 0, 0));
        assert_eq!(serde_json::from_value::<Settings>(json!({"liveSummaryMinutes": 0})).unwrap().live_summary_minutes, 0);
        assert!(Settings { live_summary_minutes: LIVE_SUMMARY_MAX + 1, ..Settings::default() }.validate().is_err());
    }

    #[test]
    fn a_setting_is_read_strictly_and_a_name_is_one_bounded_word() {
        assert!(serde_json::from_value::<Settings>(json!({"onStart": "never"})).is_err());
        assert!(serde_json::from_value::<Settings>(json!({"extra": 1})).is_err());
        let engine = |server: &str, model: &str| Settings {
            engine: Engine::Provider { server: server.into(), model: model.into() },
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
    }
}
