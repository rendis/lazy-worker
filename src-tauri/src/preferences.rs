use crate::{
    caffeinate::CaffeinateSettings,
    platform,
    proxy::ProxySettings,
    run_for::{RunFor, RunMode},
};
use chrono::NaiveTime;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    #[default]
    System,
    En,
    Es,
}

/// The first language of the person that the app speaks.
pub fn system_language() -> Language {
    preferred_language(platform::device().languages())
}

fn preferred_language(tags: impl IntoIterator<Item = impl AsRef<str>>) -> Language {
    tags.into_iter()
        .find_map(|tag| match tag.as_ref().split(['-', '_']).next()? {
            code if code.eq_ignore_ascii_case("es") => Some(Language::Es),
            code if code.eq_ignore_ascii_case("en") => Some(Language::En),
            _ => None,
        })
        .unwrap_or(Language::En)
}

/// True when the app speaks Spanish: chosen, or the system's first known language.
pub fn speaks_spanish(language: Language) -> bool {
    let language = if matches!(language, Language::System) { system_language() } else { language };
    matches!(language, Language::Es)
}

/// The language of the app as last loaded or saved, for native words drawn outside a request (such as the guide beside
/// System Settings): 0 follows the system, 1 English, 2 Spanish.
static LANGUAGE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The language the app was set to when its preferences were last read or saved.
pub fn language_now() -> Language {
    match LANGUAGE.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Language::En,
        2 => Language::Es,
        _ => Language::System,
    }
}

fn remember_language(language: Language) {
    let value = match language {
        Language::System => 0,
        Language::En => 1,
        Language::Es => 2,
    };
    LANGUAGE.store(value, std::sync::atomic::Ordering::Relaxed);
}

/// Where the app tells the person about something new.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NotificationMode {
    /// Only the bell lists it.
    Off,
    /// The bell, and a sound.
    App,
    /// The bell, a sound, and a macOS banner.
    #[default]
    System,
}

/// The sounds of macOS that the app offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SoundName {
    Tink,
    #[default]
    Pop,
    Glass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NotificationSettings {
    pub mode: NotificationMode,
    pub sound: bool,
    pub sound_name: SoundName,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            mode: NotificationMode::default(),
            sound: true,
            sound_name: SoundName::default(),
        }
    }
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// Which releases this device installs. Beta also gets the versions that are still tested.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateChannel {
    Stable,
    Beta,
}

impl Default for UpdateChannel {
    /// A new profile follows the build it starts on: a beta (`1.0.0-beta.52`) stays on Beta, so it keeps getting the
    /// betas, and a final version stays on Stable. A saved choice always wins.
    fn default() -> Self {
        if env!("CARGO_PKG_VERSION").contains('-') { Self::Beta } else { Self::Stable }
    }
}

/// How long Activity ran before it had a Run for choice. Read once, then saved as `activityRun`.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum LegacyDuration {
    Minutes15,
    Minutes30,
    Hour,
    UntilStopped,
}

impl LegacyDuration {
    fn run_for(self) -> RunFor {
        let timer = |seconds| RunFor { mode: RunMode::Timer, seconds, pid: None };
        match self {
            Self::Minutes15 => timer(900),
            Self::Minutes30 => timer(1800),
            Self::Hour => timer(3600),
            Self::UntilStopped => RunFor { mode: RunMode::UntilStopped, ..ACTIVITY_RUN },
        }
    }
}

/// A new installation runs Activity for 15 minutes.
pub const ACTIVITY_RUN: RunFor = RunFor { mode: RunMode::Timer, seconds: 900, pid: None };

/// When Activity keeps the Mac from sleeping, like Caffeinate's `-s` and `-i`.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ActivityAwake {
    /// Only on the charger: macOS ignores the assertion on battery.
    #[default]
    Charger,
    /// On battery too.
    Always,
}

/// One stretch of the day, from `start` until just before `end`. It passes midnight when `end` comes first.
#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub struct TimeRange {
    pub start: String,
    pub end: String,
}

/// The two times of a range, or nothing when one cannot be read or both are the same.
fn times(start: &str, end: &str) -> Option<(NaiveTime, NaiveTime)> {
    let start = NaiveTime::parse_from_str(start, "%H:%M").ok()?;
    let end = NaiveTime::parse_from_str(end, "%H:%M").ok()?;
    (start != end).then_some((start, end))
}

/// The times of the day when Activity runs. Between two ranges, such as a lunch break, it rests.
#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub struct Schedule {
    pub enabled: bool,
    /// The first range stays in these two fields, where older versions read their only one.
    pub start: String,
    pub end: String,
    /// The other ranges of the day.
    #[serde(default)]
    pub more: Vec<TimeRange>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            start: "09:00".into(),
            end: "17:00".into(),
            more: Vec::new(),
        }
    }
}

impl Schedule {
    /// How many ranges a day holds. The page offers no more (`MAX_RANGES` in `src/awake/schedule-ranges.ts`).
    const MAX_RANGES: usize = 6;

    fn ranges(&self) -> impl Iterator<Item = Option<(NaiveTime, NaiveTime)>> + '_ {
        std::iter::once(times(&self.start, &self.end)).chain(self.more.iter().map(|range| times(&range.start, &range.end)))
    }

    fn valid(&self) -> bool {
        self.more.len() < Self::MAX_RANGES && self.ranges().all(|range| range.is_some())
    }

    /// How long from `now` until the next end time of any range, today or tomorrow.
    pub fn until_end(&self, now: NaiveTime) -> Option<std::time::Duration> {
        self.ranges()
            .flatten()
            .map(|(_, end)| match (end - now).num_seconds().rem_euclid(86_400) {
                0 => 86_400,
                seconds => seconds,
            })
            .min()
            .map(|seconds| std::time::Duration::from_secs(seconds as u64))
    }

    pub fn contains(&self, now: NaiveTime) -> bool {
        self.enabled
            && self.ranges().flatten().any(|(start, end)| {
                if start < end {
                    now >= start && now < end
                } else {
                    now >= start || now < end
                }
            })
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct QuickStart {
    pub activity: bool,
    pub caffeinate: bool,
    pub proxy: bool,
    /// Detect meetings stays as the person left it: on at every launch while this is set, whatever the startup
    /// setting. It is not part of Quick start; `Tools::choose` keeps it in step with the power.
    pub meetings: bool,
}

/// When each tool was last turned on, in milliseconds since the Unix epoch. A tool never turned on has none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct LastUsed {
    pub activity: Option<u64>,
    pub caffeinate: Option<u64>,
    pub proxy: Option<u64>,
    pub meetings: Option<u64>,
}

/// When a mirrored application window closes by itself after going unused.
/// Default is `Never`: the window stays open until closed, the remote app quits, or the link drops.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MirrorAutoClose {
    #[default]
    Never,
    After10m,
    After30m,
    After1h,
}

impl MirrorAutoClose {
    /// Minutes before closing an unused mirror window, or `0` when auto-close is off (`Never`).
    pub const fn minutes(self) -> u32 {
        match self {
            Self::Never => 0,
            Self::After10m => 10,
            Self::After30m => 30,
            Self::After1h => 60,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub language: Language,
    pub theme: Theme,
    /// How long Activity runs. In Schedule mode the schedule below is on, and `schedule.enabled` follows it.
    pub activity_run: RunFor,
    /// The Activity duration of an older version, read once by `load`.
    #[serde(rename = "duration", skip_serializing)]
    legacy_duration: Option<LegacyDuration>,
    pub schedule: Schedule,
    /// When a running Activity keeps the Mac from sleeping.
    pub activity_awake: ActivityAwake,
    pub quick_start: QuickStart,
    pub start_tools_on_launch: bool,
    pub caffeinate: CaffeinateSettings,
    /// Hide Lazy Worker (menu bar item, panel, meeting windows) while another app captures the screen.
    pub hide_while_sharing: bool,
    /// The exceptions to `hide_while_sharing`: what still opens during a capture because the person asks for it.
    pub launcher_while_sharing: bool,
    pub boards_while_sharing: bool,
    /// Pause the side links of the system (AirDrop, Handoff) while an application is used from another device,
    /// so the picture stays smooth. Only the person at this device sets it.
    pub smooth_mirror: bool,
    /// When a mirrored application window opened on this device closes by itself after going unused.
    pub mirror_auto_close: MirrorAutoClose,
    pub proxy: ProxySettings,
    /// The settings of Meetings. Only the person at this device changes them.
    pub meetings: crate::meetings::Settings,
    /// Only for a return to a version that offered a choice of speech models.
    #[serde(skip)]
    legacy_speech_model: Option<String>,
    /// The model that each job of Meetings used last while it follows the suggestion of the app (`Engines::follow`). The app
    /// keeps it, and no setting of the person changes it.
    pub meeting_models: Vec<crate::meetings::settings::Followed>,
    /// Whether "Ask for Touch ID" of Meetings is as this version or the person left it. An older version turned it on by
    /// itself, so a device without this mark has it turned off once (`settle_meetings_lock`). The mark is a file of its own
    /// (`LOCK_SETTLED`): an older version writes the preferences again without the fields that it does not know.
    #[serde(skip)]
    pub meetings_lock_settled: bool,
    /// The file did not say whether Meetings asks for Touch ID (`keep_unread_lock`).
    #[serde(skip)]
    meetings_lock_unread: bool,
    /// What the Mac does with its lid closed while Caffeinate is on.
    pub lid_awake: crate::lid::LidMode,
    /// The tools pinned to the front of Tools, in the order they were pinned.
    pub pinned: Vec<String>,
    /// When each tool was last turned on, for the Last used order of Tools.
    pub last_used: LastUsed,
    /// The version whose changes the user has seen.
    pub seen_version: Option<String>,
    /// Which releases the updater installs. Only the person at this device chooses it.
    pub update_channel: UpdateChannel,
    /// Whether this device installs an update by itself when nobody needs it (`updates::decide`). On unless the person
    /// here turned it off. Only the person at this device chooses it.
    pub auto_update: bool,
    /// The provider servers of this Mac. Their keys are in the Keychain, never here.
    pub providers: Vec<crate::providers::ProviderServer>,
    /// Where the app tells the person about something new.
    pub notifications: NotificationSettings,
    /// Global keyboard shortcut that opens the floating quick launcher.
    pub launcher_shortcut: crate::platform::Shortcut,
    pub whiteboard_shortcut: crate::platform::Shortcut,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: Language::default(),
            theme: Theme::default(),
            activity_run: ACTIVITY_RUN,
            legacy_duration: None,
            schedule: Schedule::default(),
            activity_awake: ActivityAwake::default(),
            quick_start: QuickStart::default(),
            // On: nothing starts until the person marks a tool, and then it starts with the app as they expect.
            start_tools_on_launch: true,
            caffeinate: CaffeinateSettings::default(),
            hide_while_sharing: true,
            launcher_while_sharing: true,
            boards_while_sharing: true,
            smooth_mirror: false,
            mirror_auto_close: MirrorAutoClose::Never,
            proxy: ProxySettings::default(),
            meetings: crate::meetings::Settings::default(),
            legacy_speech_model: None,
            meeting_models: Vec::new(),
            meetings_lock_settled: false,
            meetings_lock_unread: false,
            lid_awake: crate::lid::LidMode::default(),
            pinned: Vec::new(),
            last_used: LastUsed::default(),
            seen_version: None,
            update_channel: UpdateChannel::default(),
            auto_update: true,
            providers: Vec::new(),
            notifications: NotificationSettings::default(),
            launcher_shortcut: crate::platform::Shortcut::default(),
            whiteboard_shortcut: crate::whiteboard::host::default_shortcut(),
        }
    }
}

impl Preferences {
    /// Moves the settings of an older version to where this one reads them. An enabled schedule chose when Activity
    /// ran, so it becomes the Schedule mode, and the old duration stays as the timer to go back to.
    fn migrate(&mut self) {
        if let Some(duration) = self.legacy_duration.take() {
            self.activity_run = duration.run_for();
            if self.activity_run.mode == RunMode::UntilStopped {
                self.activity_run.seconds = ACTIVITY_RUN.seconds;
            }
        }
        if self.schedule.enabled {
            self.activity_run.mode = RunMode::Schedule;
        }
        self.meetings.migrate();
        self.meetings_lock_settled |= !self.meetings.require_touch_id;
        self.sync_schedule();
    }

    /// Changes the settings of Meetings for the person. Whoever moves "Ask for Touch ID" chose it, so it stays as they left it.
    pub fn change_meetings(&mut self, change: impl FnOnce(&mut crate::meetings::Settings)) {
        let asked = self.meetings.require_touch_id;
        change(&mut self.meetings);
        self.meetings_lock_settled |= asked != self.meetings.require_touch_id;
    }

    /// Turns off, once, the "Ask for Touch ID" that an older version turned on by itself, and says whether it did. Only for
    /// a person who just answered it: before that it would open the meetings to whoever is at the device.
    pub fn settle_meetings_lock(&mut self) -> bool {
        let turns_off = !self.meetings_lock_settled && self.meetings.require_touch_id;
        self.meetings_lock_settled = true;
        if turns_off {
            self.meetings.require_touch_id = false;
        }
        turns_off
    }

    /// Meetings that exist stay locked when the file did not say whether they ask for Touch ID (it is gone, or that part is
    /// damaged): the default would open them to whoever is at the device.
    pub fn keep_unread_lock(&mut self, meetings_exist: bool) {
        if std::mem::take(&mut self.meetings_lock_unread) && meetings_exist {
            self.meetings.require_touch_id = true;
            self.meetings_lock_settled = true;
        }
    }

    /// Keeps the schedule on exactly while Activity runs on it, so an older version reads the same choice.
    pub fn sync_schedule(&mut self) {
        self.schedule.enabled = self.activity_run.mode == RunMode::Schedule;
    }
}

/// The mark of `Preferences::meetings_lock_settled`, an empty file beside the preferences.
const LOCK_SETTLED: &str = "meetings-lock-settled";

pub fn load(path: &Path) -> Result<Preferences, Box<dyn std::error::Error>> {
    match fs::read(path) {
        Ok(data) => {
            let mut preferences = read_tolerant(&data)?;
            // Read on its own: something else that this version does not know in Meetings never loses the lock.
            match saved_lock(&data) {
                Some(asks) => preferences.meetings.require_touch_id = asks,
                None => preferences.meetings_lock_unread = true,
            }
            preferences.meetings_lock_settled = path.with_file_name(LOCK_SETTLED).exists();
            preferences.migrate();
            remember_language(preferences.language);
            Ok(preferences)
        }
        // Keep the historical serde defaults for an older preferences file. A new
        // profile has never granted permission to look for slides or speaker names.
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Preferences {
            meetings: crate::meetings::Settings { shared_screens: false, propose_names: false, ..Default::default() },
            meetings_lock_settled: true,
            meetings_lock_unread: true,
            ..Preferences::default()
        }),
        Err(error) => Err(error.into()),
    }
}

/// Whether the file says that Meetings asks for Touch ID, and nothing when it does not say.
fn saved_lock(data: &[u8]) -> Option<bool> {
    serde_json::from_slice::<serde_json::Value>(data).ok()?.get("meetings")?.get("requireTouchId")?.as_bool()
}

/// Reads the preferences, also those that a newer version wrote, such as a beta before a return to the stable version.
/// A part that this version cannot read (a field or a value it does not know yet) takes its default, and the rest stays,
/// so the app always starts. Only a file that is not JSON at all is refused.
fn read_tolerant(data: &[u8]) -> Result<Preferences, serde_json::Error> {
    let serde_json::Value::Object(mut saved) = serde_json::from_slice(data)? else {
        return Ok(Preferences::default());
    };
    // Older builds reject extra fields inside Meetings. Only the preview stored the model there.
    let mut meetings = saved.get_mut("meetings").and_then(serde_json::Value::as_object_mut);
    let preview = meetings.as_mut().and_then(|fields| fields.remove("transcriptionEngine"));
    // Meetings had its own switch to hide its windows from a capture. `hide_while_sharing` covers them now, so who hid
    // only the meetings keeps them hidden. This build never writes the old field: a later Off of the one switch stays.
    let hid_meetings = meetings
        .and_then(|meetings| meetings.remove("hideOnCapture"))
        .is_some_and(|value| value == true);
    if hid_meetings {
        saved.insert("hideWhileSharing".into(), true.into());
    }
    let legacy_speech_model = saved.remove("meetingTranscriptionEngine").or(preview).and_then(|value| serde_json::from_value(value).ok());
    // The same for what to do when a plan has little left.
    let limit = saved.remove("meetingPlanLimit").and_then(|value| serde_json::from_value(value).ok());
    // And the name that the person gave for their own voice.
    let owner = saved.remove("meetingOwnerName").and_then(|value| serde_json::from_value::<Option<String>>(value).ok());
    // And whether the text is corrected while the meeting runs.
    let live_format = saved.remove("meetingLiveFormat").and_then(|value| serde_json::from_value::<bool>(value).ok());
    // And whether AI text formatting and automatic summaries are on.
    let format_enabled = saved.remove("meetingFormatEnabled").and_then(|value| serde_json::from_value::<bool>(value).ok());
    let summaries_enabled = saved.remove("meetingSummariesEnabled").and_then(|value| serde_json::from_value::<bool>(value).ok());
    // And whether the library organizes itself after a meeting.
    let auto_organize = saved.remove("meetingAutoOrganize").and_then(|value| serde_json::from_value::<bool>(value).ok());
    // And whether the app starts the person's own model server.
    let own_start = saved.remove("meetingOwnServerStart").and_then(|value| serde_json::from_value::<bool>(value).ok());
    // And whether OpenRouter is used only with zero data retention.
    let zdr = saved.remove("meetingOpenRouterZdr").and_then(|value| serde_json::from_value::<bool>(value).ok());
    // And the engine of the shared screens.
    let slides = saved.remove("meetingSlides").and_then(|value| serde_json::from_value(value).ok());
    // And the jobs that follow a suggested model of a provider.
    let following = saved.remove("meetingSuggested").and_then(|value| serde_json::from_value::<Vec<String>>(value).ok());
    // And the person's own base criteria of "Reorganize".
    let criteria = saved.remove("meetingOrganizeCriteria").and_then(|value| serde_json::from_value::<Option<String>>(value).ok());
    // And a Meetings output through a hub (older builds only know Direct and Device inside Meetings).
    let meeting_output = saved
        .remove("meetingOutput")
        .and_then(|value| serde_json::from_value::<crate::meetings::settings::Output>(value).ok())
        .filter(|output| output.validate().is_ok());
    // And which desktop AI apps enforce opening through Lazy Worker (kept at root so older stable builds ignore it).
    let enforce_apps = saved.remove("proxyEnforceApps").and_then(|value| serde_json::from_value::<Vec<String>>(value).ok());
    // And Claude Code as the engine of the summaries (older builds do not know that plan).
    let claude = saved.remove("meetingClaude").and_then(|value| serde_json::from_value::<crate::meetings::settings::Engine>(value).ok());
    let mut preferences = read_parts(saved)?;
    // An engine that the person chose since in an older build stands.
    if let Some(claude) = claude.filter(|_| preferences.meetings.summary.engine == crate::meetings::settings::Engine::Unset) {
        if claude.validate().is_ok() {
            preferences.meetings.summary.engine = claude;
        }
    }
    if let Some(ids) = enforce_apps {
        for app in &mut preferences.proxy.apps {
            if ids.iter().any(|id| id == &app.id) {
                app.enforce_app_launch = true;
            }
        }
    }
    if let Some(criteria) = criteria {
        preferences.meetings.organize_criteria = criteria;
    }
    if let Some(on) = live_format {
        preferences.meetings.live_format = on;
    }
    if let Some(on) = format_enabled {
        preferences.meetings.format_enabled = on;
    }
    if let Some(on) = summaries_enabled {
        preferences.meetings.summaries_enabled = on;
    }
    if let Some(slides) = slides {
        preferences.meetings.slides = slides;
    }
    match following {
        Some(jobs) => preferences.meetings.follow_suggested(&jobs),
        None => preferences.meeting_models = preferences.meetings.adopt_suggested(),
    }
    if let Some(on) = auto_organize {
        preferences.meetings.auto_organize = on;
    }
    if let Some(on) = own_start {
        preferences.meetings.own_server_start = on;
    }
    if let Some(on) = zdr {
        preferences.meetings.openrouter_zdr = on;
    }
    preferences.legacy_speech_model = legacy_speech_model;
    if let Some(limit) = limit {
        preferences.meetings.plan_limit = limit;
    }
    if let Some(owner) = owner {
        preferences.meetings.owner_name = owner;
    }
    if let Some(output) = meeting_output {
        preferences.meetings.output = output;
    }
    // A hand edit or a later build may have written a name that this one refuses to save: read it as this build keeps it,
    // so it never blocks every save of the Meetings settings.
    preferences.meetings.owner_name = preferences.meetings.owner_name.take().and_then(crate::meetings::settings::clean_owner_name);
    // The same for the base criteria: bounded, plain, and nothing when they are ours.
    preferences.meetings.organize_criteria = preferences.meetings.organize_criteria.take().and_then(crate::meetings::organize::reorganize::clean_criteria);
    Ok(preferences)
}

fn read_parts(saved: serde_json::Map<String, serde_json::Value>) -> Result<Preferences, serde_json::Error> {
    if let Ok(preferences) = serde_json::from_value(serde_json::Value::Object(saved.clone())) {
        return Ok(preferences);
    }
    let mut kept = serde_json::Map::new();
    for (key, value) in saved {
        kept.insert(key.clone(), value);
        if serde_json::from_value::<Preferences>(serde_json::Value::Object(kept.clone())).is_err() {
            kept.remove(&key);
        }
    }
    serde_json::from_value(serde_json::Value::Object(kept))
}

/// Makes the app's own folder when it is missing and closes it to other users, and closes the
/// preferences file in it. Later it may hold names of servers or devices.
pub fn prepare(directory: &Path) -> io::Result<()> {
    platform::create_private_dir(directory)?;
    let path = directory.join("preferences.json");
    if path.exists() {
        platform::make_private(&path)?;
    }
    Ok(())
}

pub fn save(path: &Path, preferences: &Preferences) -> Result<(), &'static str> {
    if !preferences.schedule.valid() || preferences.schedule.enabled != (preferences.activity_run.mode == RunMode::Schedule) {
        return Err("invalidSchedule");
    }

    remember_language(preferences.language);
    let mut saved = serde_json::to_value(preferences).map_err(crate::journal::because("saveFailed"))?;
    if let Some(model) = &preferences.legacy_speech_model {
        saved["meetingTranscriptionEngine"] = serde_json::Value::String(model.clone());
    }
    let limit = saved["meetings"].as_object_mut().and_then(|fields| fields.remove("planLimit")).ok_or_else(crate::journal::missing("saveFailed"))?;
    saved["meetingPlanLimit"] = limit;
    let owner = saved["meetings"].as_object_mut().and_then(|fields| fields.remove("ownerName")).ok_or_else(crate::journal::missing("saveFailed"))?;
    saved["meetingOwnerName"] = owner;
    let live_format = saved["meetings"].as_object_mut().and_then(|fields| fields.remove("liveFormat")).ok_or_else(crate::journal::missing("saveFailed"))?;
    saved["meetingLiveFormat"] = live_format;
    let format_enabled = saved["meetings"].as_object_mut().and_then(|fields| fields.remove("formatEnabled")).ok_or_else(crate::journal::missing("saveFailed"))?;
    saved["meetingFormatEnabled"] = format_enabled;
    let summaries_enabled = saved["meetings"].as_object_mut().and_then(|fields| fields.remove("summariesEnabled")).ok_or_else(crate::journal::missing("saveFailed"))?;
    saved["meetingSummariesEnabled"] = summaries_enabled;
    let auto_organize = saved["meetings"].as_object_mut().and_then(|fields| fields.remove("autoOrganize")).ok_or_else(crate::journal::missing("saveFailed"))?;
    saved["meetingAutoOrganize"] = auto_organize;
    let own_start = saved["meetings"].as_object_mut().and_then(|fields| fields.remove("ownServerStart")).ok_or_else(crate::journal::missing("saveFailed"))?;
    saved["meetingOwnServerStart"] = own_start;
    let zdr = saved["meetings"].as_object_mut().and_then(|fields| fields.remove("openrouterZdr")).ok_or_else(crate::journal::missing("saveFailed"))?;
    saved["meetingOpenRouterZdr"] = zdr;
    let criteria = saved["meetings"].as_object_mut().and_then(|fields| fields.remove("organizeCriteria")).ok_or_else(crate::journal::missing("saveFailed"))?;
    saved["meetingOrganizeCriteria"] = criteria;
    let mut following = Vec::new();
    for role in crate::meetings::settings::Role::ALL {
        let engine = saved["meetings"][role.job()]["engine"].as_object_mut().ok_or_else(crate::journal::missing("saveFailed"))?;
        if engine.remove("suggested").is_some() {
            following.push(role.job());
        }
    }
    saved["meetingSuggested"] = serde_json::json!(following);
    // To an older build the summaries have no engine yet: they wait, and nothing is sent.
    if saved["meetings"]["summary"]["engine"]["plan"] == "claude" {
        saved["meetingClaude"] = std::mem::replace(&mut saved["meetings"]["summary"]["engine"], serde_json::json!({"kind": "unset"}));
    }
    let slides = saved["meetings"].as_object_mut().and_then(|fields| fields.remove("slides")).ok_or_else(crate::journal::missing("saveFailed"))?;
    saved["meetingSlides"] = slides;
    // Older builds only read Direct and Device inside `meetings.output`: hoist Hub outputs to root and leave a fail-closed
    // Device placeholder in `meetings.output` so a downgrade preserves every other setting and never leaks direct traffic.
    if let crate::meetings::settings::Output::Hub { hub, .. } = &preferences.meetings.output {
        let output = saved["meetings"].as_object_mut().and_then(|fields| fields.insert("output".into(), serde_json::json!({ "kind": "device", "device": hub }))).ok_or_else(crate::journal::missing("saveFailed"))?;
        saved["meetingOutput"] = output;
    }
    let mut enforce_apps: Vec<String> = Vec::new();
    if let Some(apps) = saved["proxy"].as_object_mut().and_then(|proxy| proxy.get_mut("apps")).and_then(|apps| apps.as_array_mut()) {
        for entry in apps {
            if let Some(obj) = entry.as_object_mut() {
                if obj.remove("enforceAppLaunch").and_then(|v| v.as_bool()) == Some(true) {
                    if let Some(id) = obj.get("id").and_then(|v| v.as_str()) {
                        enforce_apps.push(id.to_owned());
                    }
                }
            }
        }
    }
    if !enforce_apps.is_empty() {
        saved["proxyEnforceApps"] = serde_json::json!(enforce_apps);
    }
    let data = serde_json::to_vec_pretty(&saved).map_err(crate::journal::because("saveFailed"))?;
    // Before the preferences: if they fail after it, the lock stays on instead of going off again.
    let settled = path.with_file_name(LOCK_SETTLED);
    if preferences.meetings_lock_settled && !settled.exists() {
        platform::open_private(&settled, false).map_err(crate::journal::because_io("saveFailed"))?;
    }
    let temporary = path.with_extension("tmp");
    {
        use std::io::Write;
        let _ = fs::remove_file(&temporary);
        let mut file = platform::open_private(&temporary, true).map_err(crate::journal::because_io("saveFailed"))?;
        file.write_all(&data).map_err(crate::journal::because_io("saveFailed"))?;
    }
    fs::rename(temporary, path).map_err(crate::journal::because_io("saveFailed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(hour: u32, minute: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(hour, minute, 0).unwrap()
    }

    #[test]
    fn activity_awake_defaults_to_the_charger_and_reads_old_preferences_as_charger() {
        assert_eq!(Preferences::default().activity_awake, ActivityAwake::Charger);
        let old: Preferences = serde_json::from_str(r#"{"duration":"hour"}"#).unwrap();
        assert_eq!(old.activity_awake, ActivityAwake::Charger);
        let saved = serde_json::to_value(Preferences::default()).unwrap();
        assert_eq!(saved["activityAwake"], "charger");
        let always: Preferences = serde_json::from_str(r#"{"activityAwake":"always"}"#).unwrap();
        assert_eq!(always.activity_awake, ActivityAwake::Always);
    }

    #[test]
    fn old_preferences_read_every_tool_as_never_used() {
        let old: Preferences = serde_json::from_str(r#"{"pinned":["proxy"]}"#).unwrap();
        assert_eq!(old.last_used, LastUsed::default());
        let saved = serde_json::to_value(Preferences { last_used: LastUsed { proxy: Some(5), ..LastUsed::default() }, ..Preferences::default() }).unwrap();
        assert_eq!(saved["lastUsed"], serde_json::json!({"activity": null, "caffeinate": null, "proxy": 5, "meetings": null}));
    }

    #[test]
    fn the_folder_and_the_file_are_private() {
        let directory = crate::remote::testing::scratch("preferences-private");
        crate::platform::open_to_everyone(&directory).unwrap();
        let path = directory.join("preferences.json");
        fs::write(&path, "{}").unwrap();
        crate::platform::open_to_everyone(&path).unwrap();
        prepare(&directory).unwrap();
        let mode = |path: &Path| crate::platform::file_mode(path).unwrap();
        assert_eq!(mode(&directory), 0o700);
        assert_eq!(mode(&path), 0o600);
        fs::remove_file(&path).unwrap();
        save(&path, &Preferences::default()).unwrap();
        assert_eq!(mode(&path), 0o600);
        // A folder that is not there yet is made private.
        let fresh = directory.join("fresh");
        prepare(&fresh).unwrap();
        assert_eq!(mode(&fresh), 0o700);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn appearance_and_language_default_to_system_independently() {
        let defaults: Preferences = serde_json::from_str("{}").unwrap();
        let beta_build = env!("CARGO_PKG_VERSION").contains('-');
        assert_eq!(defaults.update_channel, if beta_build { UpdateChannel::Beta } else { UpdateChannel::Stable });
        assert!(matches!(defaults.theme, Theme::System));
        assert!(matches!(defaults.language, Language::System));

        let explicit_language: Preferences = serde_json::from_str(r#"{"language":"es"}"#).unwrap();
        assert!(matches!(explicit_language.theme, Theme::System));
        assert!(matches!(explicit_language.language, Language::Es));
    }

    #[test]
    fn the_old_switch_of_meetings_turns_the_one_switch_on_once() {
        let old = read_tolerant(br#"{"hideWhileSharing":false,"meetings":{"hideOnCapture":true,"requireTouchId":false}}"#).unwrap();
        assert!(old.hide_while_sharing);
        assert!(!old.meetings.require_touch_id, "the other settings of Meetings stay");

        let both_off = read_tolerant(br#"{"hideWhileSharing":false,"meetings":{"hideOnCapture":false}}"#).unwrap();
        assert!(!both_off.hide_while_sharing);

        // Turned off after the change: what this build saves is read back as it was.
        let mut chosen = old;
        chosen.hide_while_sharing = false;
        chosen.launcher_while_sharing = false;
        let again = read_tolerant(&serde_json::to_vec(&chosen).unwrap()).unwrap();
        assert!(!again.hide_while_sharing && !again.launcher_while_sharing && again.boards_while_sharing);
    }

    #[test]
    fn sharing_privacy_defaults_on_and_preserves_an_opt_out() {
        assert!(Preferences::default().hide_while_sharing);
        let previous: Preferences = serde_json::from_str(r#"{"language":"es"}"#).unwrap();
        assert!(previous.hide_while_sharing);

        let disabled: Preferences = serde_json::from_str(r#"{"hideWhileSharing":false}"#).unwrap();
        let saved = serde_json::to_string(&disabled).unwrap();
        assert!(
            !serde_json::from_str::<Preferences>(&saved)
                .unwrap()
                .hide_while_sharing
        );
    }

    #[test]
    fn automatic_updates_are_on_by_default_and_kept_once_turned_off() {
        assert!(Preferences::default().auto_update);
        // A file of an older version has no such field, and the device updates itself.
        let previous: Preferences = serde_json::from_str(r#"{"language":"es"}"#).unwrap();
        assert!(previous.auto_update);
        let off: Preferences = serde_json::from_str(r#"{"autoUpdate":false}"#).unwrap();
        let saved = serde_json::to_string(&off).unwrap();
        assert!(saved.contains(r#""autoUpdate":false"#));
        assert!(!serde_json::from_str::<Preferences>(&saved).unwrap().auto_update);
    }

    #[test]
    fn mirror_auto_close_defaults_to_never_and_round_trips_each_preset() {
        assert_eq!(Preferences::default().mirror_auto_close, MirrorAutoClose::Never);
        assert_eq!(MirrorAutoClose::Never.minutes(), 0);
        let previous: Preferences = serde_json::from_str(r#"{"language":"es"}"#).unwrap();
        assert_eq!(previous.mirror_auto_close, MirrorAutoClose::Never);

        for (raw, expected, minutes) in [
            ("never", MirrorAutoClose::Never, 0),
            ("after10m", MirrorAutoClose::After10m, 10),
            ("after30m", MirrorAutoClose::After30m, 30),
            ("after1h", MirrorAutoClose::After1h, 60),
        ] {
            let parsed: Preferences = serde_json::from_str(&format!(r#"{{"mirrorAutoClose":"{raw}"}}"#)).unwrap();
            assert_eq!(parsed.mirror_auto_close, expected);
            assert_eq!(parsed.mirror_auto_close.minutes(), minutes);
            let saved = serde_json::to_string(&parsed).unwrap();
            assert_eq!(serde_json::from_str::<Preferences>(&saved).unwrap().mirror_auto_close, expected);
        }
    }

    #[test]
    fn smoothness_is_off_by_default_and_kept_once_chosen() {
        assert!(!Preferences::default().smooth_mirror);
        let previous: Preferences = serde_json::from_str(r#"{"language":"es"}"#).unwrap();
        assert!(!previous.smooth_mirror);
        let chosen: Preferences = serde_json::from_str(r#"{"smoothMirror":true}"#).unwrap();
        let saved = serde_json::to_string(&chosen).unwrap();
        assert!(serde_json::from_str::<Preferences>(&saved).unwrap().smooth_mirror);
    }

    #[test]
    fn system_language_respects_preference_order_and_falls_back_to_english() {
        assert!(matches!(
            preferred_language(["fr-CA", "es-CL", "en-US"]),
            Language::Es
        ));
        assert!(matches!(
            preferred_language(["en-GB", "es-ES"]),
            Language::En
        ));
        assert!(matches!(preferred_language(["ja-JP"]), Language::En));
    }

    #[test]
    fn existing_preferences_load_with_no_tool_marked() {
        let preferences: Preferences =
            serde_json::from_str(r#"{"theme":"dark","duration":"minutes30"}"#).unwrap();
        assert!(matches!(preferences.theme, Theme::Dark));
        assert!(matches!(preferences.language, Language::System));
        assert!(!preferences.quick_start.activity);
        assert!(!preferences.quick_start.caffeinate);
        assert!(!preferences.quick_start.proxy);
        assert!(!preferences.quick_start.meetings);
        assert_eq!(preferences.meetings, crate::meetings::Settings::default());
        // A saved file always holds the switch, so only a new installation takes this default.
        assert!(preferences.start_tools_on_launch);
        assert_eq!(preferences.caffeinate.run.seconds, 1800);
    }

    #[test]
    fn a_new_profile_keeps_windows_private_and_a_saved_choice_survives() {
        let directory = crate::remote::testing::scratch("preferences-screen-opt-in");
        let path = directory.join("preferences.json");
        let mut fresh = load(&path).unwrap();
        assert!(!fresh.meetings.shared_screens && !fresh.meetings.propose_names);
        fresh.meetings.propose_names = true;
        save(&path, &fresh).unwrap();
        let saved = load(&path).unwrap();
        assert!(saved.meetings.propose_names && !saved.meetings.shared_screens);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_plan_limit_is_kept_at_the_root_where_the_previous_reader_ignores_it() {
        use crate::meetings::settings::{LimitAction, PlanLimit};
        let directory = crate::remote::testing::scratch("preferences-plan-limit");
        let path = directory.join("preferences.json");
        let mut chosen = load(&path).unwrap();
        assert_eq!(chosen.meetings.plan_limit, PlanLimit { action: LimitAction::Warn, percent: 20 });
        chosen.meetings.plan_limit = PlanLimit { action: LimitAction::Stop, percent: 35 };
        save(&path, &chosen).unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(disk["meetings"].get("planLimit").is_none(), "the Meetings part holds only what the last stable release reads");
        assert_eq!(disk["meetingPlanLimit"], serde_json::json!({"action": "stop", "percent": 35}));
        assert_eq!(load(&path).unwrap().meetings.plan_limit, chosen.meetings.plan_limit);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_owner_name_is_kept_at_the_root_where_the_previous_reader_ignores_it() {
        let directory = crate::remote::testing::scratch("preferences-owner-name");
        let path = directory.join("preferences.json");
        let mut chosen = load(&path).unwrap();
        assert_eq!(chosen.meetings.owner_name, None);
        chosen.meetings.owner_name = Some("Reynaldo".into());
        assert_eq!(chosen.meetings.validate(), Ok(()));
        save(&path, &chosen).unwrap();
        let mut disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(disk["meetings"].get("ownerName").is_none(), "the Meetings part holds only what the last stable release reads");
        assert_eq!(disk["meetingOwnerName"], "Reynaldo");
        assert_eq!(load(&path).unwrap().meetings.owner_name.as_deref(), Some("Reynaldo"));
        chosen.meetings.owner_name = Some("x".repeat(61));
        assert!(chosen.meetings.validate().is_err());
        // A name that this build would refuse to save reads back as one it accepts.
        disk["meetingOwnerName"] = serde_json::json!(format!("  Rey\nnaldo{}  ", "x".repeat(80)));
        fs::write(&path, serde_json::to_vec(&disk).unwrap()).unwrap();
        let read = load(&path).unwrap();
        assert_eq!(read.meetings.validate(), Ok(()));
        let name = read.meetings.owner_name.unwrap();
        assert!(name.starts_with("Reynaldo") && name.chars().count() == 60, "{name}");
        disk["meetingOwnerName"] = serde_json::json!(" \t ");
        fs::write(&path, serde_json::to_vec(&disk).unwrap()).unwrap();
        assert_eq!(load(&path).unwrap().meetings.owner_name, None);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_base_criteria_are_kept_at_the_root_only_when_they_differ_from_ours() {
        use crate::meetings::organize::reorganize::{BASE_ES, MAX_CRITERIA};
        let directory = crate::remote::testing::scratch("preferences-organize-criteria");
        let path = directory.join("preferences.json");
        let mut chosen = load(&path).unwrap();
        assert_eq!(chosen.meetings.organize_criteria, None, "ours until the person edits them");
        chosen.meetings.organize_criteria = Some("Una carpeta por cliente.\n- Las dailies juntas.".into());
        assert_eq!(chosen.meetings.validate(), Ok(()));
        save(&path, &chosen).unwrap();
        let mut disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(disk["meetings"].get("organizeCriteria").is_none(), "the Meetings part holds only what the last stable release reads");
        assert_eq!(disk["meetingOrganizeCriteria"], "Una carpeta por cliente.\n- Las dailies juntas.");
        assert_eq!(load(&path).unwrap().meetings.organize_criteria, chosen.meetings.organize_criteria);
        // Too long or with control characters: refused on save, and read back as a text this build keeps.
        chosen.meetings.organize_criteria = Some("x".repeat(MAX_CRITERIA + 1));
        assert!(chosen.meetings.validate().is_err());
        disk["meetingOrganizeCriteria"] = serde_json::json!(format!("  Por cliente\u{7}{}  ", "y".repeat(3000)));
        fs::write(&path, serde_json::to_vec(&disk).unwrap()).unwrap();
        let read = load(&path).unwrap();
        assert_eq!(read.meetings.validate(), Ok(()));
        let text = read.meetings.organize_criteria.unwrap();
        assert!(text.starts_with("Por clientey") && text.chars().count() == MAX_CRITERIA, "{}", text.len());
        // Ours, or nothing, reads as ours (restored).
        for ours in [serde_json::json!(BASE_ES), serde_json::json!("  "), serde_json::Value::Null] {
            disk["meetingOrganizeCriteria"] = ours;
            fs::write(&path, serde_json::to_vec(&disk).unwrap()).unwrap();
            assert_eq!(load(&path).unwrap().meetings.organize_criteria, None);
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_suggested_model_of_a_provider_is_marked_at_the_root_and_an_older_file_follows_what_was_suggested() {
        use crate::meetings::settings::{Engine, Followed, Plan, Role};
        let directory = crate::remote::testing::scratch("preferences-suggested-model");
        let path = directory.join("preferences.json");
        let routed = |model: &str, suggested| Engine::Provider { server: "p-router".into(), model: model.into(), suggested };
        let mut chosen = load(&path).unwrap();
        chosen.meetings.summary.engine = routed("anthropic/claude-sonnet-5.5", true);
        chosen.meetings.slides.engine = routed("anthropic/claude-haiku-5.5", true);
        chosen.meetings.format.engine = routed("anthropic/claude-haiku-5.5", false);
        save(&path, &chosen).unwrap();
        let mut disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(disk["meetings"]["summary"]["engine"].get("suggested").is_none() && disk["meetingSlides"]["engine"].get("suggested").is_none(), "an older build reads the engines");
        assert_eq!(disk["meetingSuggested"], serde_json::json!(["summary", "slides"]));
        let read = load(&path).unwrap();
        assert_eq!(read.meetings, chosen.meetings, "a model chosen by hand stays so");
        assert!(read.meeting_models.is_empty());

        // The file of an older build has no mark: a job on a model that the app suggested then follows it, and the others stay.
        disk.as_object_mut().unwrap().remove("meetingSuggested");
        disk["meetings"]["format"]["engine"] = serde_json::json!({"kind": "plan", "plan": "copilot", "model": "claude-opus-5.5"});
        disk["meetingSlides"]["engine"] = serde_json::json!({"kind": "plan", "plan": "copilot", "model": "claude-haiku-5.5"});
        fs::write(&path, serde_json::to_vec(&disk).unwrap()).unwrap();
        let read = load(&path).unwrap();
        let copilot = |model: Option<&str>| Engine::Plan { plan: Plan::Copilot, model: model.map(str::to_owned) };
        assert_eq!(read.meetings.format.engine, copilot(Some("claude-opus-5.5")));
        assert_eq!(read.meetings.summary.engine, routed("anthropic/claude-sonnet-5.5", true));
        assert_eq!(read.meetings.slides.engine, copilot(None));
        assert_eq!(read.meeting_models, vec![
            Followed { role: Role::Summary, engine: routed("anthropic/claude-sonnet-5.5", true), model: "anthropic/claude-sonnet-5.5".into() },
            Followed { role: Role::Slides, engine: copilot(None), model: "claude-haiku-5.5".into() },
        ]);
        save(&path, &read).unwrap();
        assert_eq!(load(&path).unwrap().meeting_models, read.meeting_models, "and it is kept until the list says more");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn claude_code_is_kept_at_the_root_and_an_older_build_reads_no_engine() {
        use crate::meetings::settings::{Effort, Engine, Plan};
        let directory = crate::remote::testing::scratch("preferences-claude");
        let path = directory.join("preferences.json");
        let mut chosen = load(&path).unwrap();
        chosen.meetings.summary.engine = Engine::Plan { plan: Plan::Claude, model: Some("opus".into()) };
        chosen.meetings.summary.effort = Some(Effort::Medium);
        save(&path, &chosen).unwrap();
        let mut disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(disk["meetings"]["summary"]["engine"], serde_json::json!({"kind": "unset"}));
        assert_eq!(disk["meetingClaude"], serde_json::json!({"kind": "plan", "plan": "claude", "model": "opus"}));
        assert_eq!(load(&path).unwrap().meetings, chosen.meetings);
        // The person chose another engine in the older build, which left the key where it was.
        disk["meetings"]["summary"]["engine"] = serde_json::json!({"kind": "plan", "plan": "copilot"});
        fs::write(&path, serde_json::to_vec(&disk).unwrap()).unwrap();
        assert_eq!(load(&path).unwrap().meetings.summary.engine, Engine::Plan { plan: Plan::Copilot, model: None });
        // It writes the summaries only, with a model that it names.
        chosen.meetings.summary.engine = Engine::Plan { plan: Plan::Claude, model: Some("--help".into()) };
        assert!(chosen.meetings.validate().is_err());
        chosen.meetings.summary.engine = Engine::Unset;
        chosen.meetings.format.engine = Engine::Plan { plan: Plan::Claude, model: None };
        assert!(chosen.meetings.validate().is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn live_formatting_is_off_by_default_and_kept_at_the_root_where_the_previous_reader_ignores_it() {
        let directory = crate::remote::testing::scratch("preferences-live-format");
        let path = directory.join("preferences.json");
        let mut chosen = load(&path).unwrap();
        assert!(!chosen.meetings.live_format);
        chosen.meetings.live_format = true;
        save(&path, &chosen).unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(disk["meetings"].get("liveFormat").is_none(), "the Meetings part holds only what the last stable release reads");
        assert_eq!(disk["meetingLiveFormat"], true);
        assert!(load(&path).unwrap().meetings.live_format);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn format_and_summaries_toggles_are_on_by_default_and_kept_at_the_root() {
        let directory = crate::remote::testing::scratch("preferences-task-toggles");
        let path = directory.join("preferences.json");
        let mut chosen = load(&path).unwrap();
        assert!(chosen.meetings.format_enabled && chosen.meetings.summaries_enabled);
        chosen.meetings.format_enabled = false;
        chosen.meetings.summaries_enabled = false;
        save(&path, &chosen).unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(disk["meetings"].get("formatEnabled").is_none());
        assert!(disk["meetings"].get("summariesEnabled").is_none());
        assert_eq!(disk["meetingFormatEnabled"], false);
        assert_eq!(disk["meetingSummariesEnabled"], false);
        let loaded = load(&path).unwrap();
        assert!(!loaded.meetings.format_enabled && !loaded.meetings.summaries_enabled);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn starting_the_own_server_is_on_by_default_and_kept_at_the_root() {
        let directory = crate::remote::testing::scratch("preferences-own-start");
        let path = directory.join("preferences.json");
        let mut chosen = load(&path).unwrap();
        assert!(chosen.meetings.own_server_start);
        chosen.meetings.own_server_start = false;
        save(&path, &chosen).unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(disk["meetings"].get("ownServerStart").is_none());
        assert_eq!(disk["meetingOwnServerStart"], false);
        assert!(!load(&path).unwrap().meetings.own_server_start);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn zero_retention_on_openrouter_is_off_by_default_and_kept_at_the_root() {
        let directory = crate::remote::testing::scratch("preferences-openrouter-zdr");
        let path = directory.join("preferences.json");
        let mut chosen = load(&path).unwrap();
        assert!(!chosen.meetings.openrouter_zdr);
        chosen.meetings.openrouter_zdr = true;
        save(&path, &chosen).unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(disk["meetings"].get("openrouterZdr").is_none());
        assert_eq!(disk["meetingOpenRouterZdr"], true);
        assert!(load(&path).unwrap().meetings.openrouter_zdr);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn organizing_by_itself_is_on_by_default_and_kept_at_the_root_where_the_previous_reader_ignores_it() {
        let directory = crate::remote::testing::scratch("preferences-auto-organize");
        let path = directory.join("preferences.json");
        let mut chosen = load(&path).unwrap();
        assert!(chosen.meetings.auto_organize);
        chosen.meetings.auto_organize = false;
        save(&path, &chosen).unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(disk["meetings"].get("autoOrganize").is_none(), "the Meetings part holds only what the last stable release reads");
        assert_eq!(disk["meetingAutoOrganize"], false);
        assert!(!load(&path).unwrap().meetings.auto_organize);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_preview_engine_survives_without_breaking_the_previous_meetings_reader() {
        let directory = crate::remote::testing::scratch("preferences-meeting-engine");
        let path = directory.join("preferences.json");
        fs::write(&path, r#"{"meetings":{"transcriptionEngine":"whisper","sharedScreens":false,"proposeNames":false}}"#).unwrap();
        let preview = load(&path).unwrap();
        save(&path, &preview).unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(disk["meetingTranscriptionEngine"], "whisper");
        assert!(disk["meetings"].get("transcriptionEngine").is_none());
        let previous: Preferences = serde_json::from_value(disk).unwrap();
        assert!(!previous.meetings.shared_screens && !previous.meetings.propose_names);
        let restored = load(&path).unwrap();
        assert_eq!(restored.meetings, preview.meetings);
        assert_eq!(restored.legacy_speech_model.as_deref(), Some("whisper"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn existing_preferences_load_with_notifications_on() {
        let preferences: Preferences = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(preferences.notifications, NotificationSettings::default());
        assert_eq!(preferences.notifications.mode, NotificationMode::System);
        assert!(preferences.notifications.sound);
        assert_eq!(preferences.notifications.sound_name, SoundName::Pop);

        let partial: Preferences =
            serde_json::from_str(r#"{"notifications":{"mode":"app"}}"#).unwrap();
        assert_eq!(partial.notifications.mode, NotificationMode::App);
        assert!(partial.notifications.sound);
        let saved = serde_json::to_string(&partial).unwrap();
        assert!(saved.contains(r#""soundName":"pop""#));
    }

    fn migrated(json: &str) -> Preferences {
        let directory = crate::remote::testing::scratch("preferences-migrate");
        let path = directory.join("preferences.json");
        fs::write(&path, json).unwrap();
        let preferences = load(&path).unwrap();
        fs::remove_dir_all(directory).unwrap();
        preferences
    }

    #[test]
    fn the_lock_that_an_older_version_turned_on_goes_off_once_and_the_choice_of_the_person_stays() {
        let mut old = migrated(r#"{"meetings":{"requireTouchId":true,"relock":"idle10"}}"#);
        assert!(old.meetings.require_touch_id, "reading the file opens nothing: the person answers first");
        assert!(old.settle_meetings_lock());
        assert!(!old.meetings.require_touch_id);
        old.meetings.require_touch_id = true;
        let directory = crate::remote::testing::scratch("preferences-lock-again");
        let path = directory.join("preferences.json");
        save(&path, &old).unwrap();
        let mut again = load(&path).unwrap();
        assert!(!again.settle_meetings_lock(), "turned on again by the person, it stays on");
        assert!(again.meetings.require_touch_id);
        // An older version in between writes only what it knows.
        fs::write(&path, r#"{"meetings":{"requireTouchId":true}}"#).unwrap();
        let mut back = load(&path).unwrap();
        assert!(!back.settle_meetings_lock(), "also after a visit to an older version");
        assert!(back.meetings.require_touch_id);
        fs::remove_dir_all(directory).unwrap();

        let mut chosen = migrated(r#"{"meetings":{"requireTouchId":true}}"#);
        chosen.change_meetings(|meetings| meetings.shared_screens = !meetings.shared_screens);
        assert!(!chosen.meetings_lock_settled, "another setting says nothing about the lock");
        chosen.change_meetings(|meetings| meetings.require_touch_id = false);
        chosen.change_meetings(|meetings| meetings.require_touch_id = true);
        assert!(!chosen.settle_meetings_lock(), "off and on again before the first unlock is a choice too");

        let mut off = migrated(r#"{"meetings":{"requireTouchId":false}}"#);
        off.meetings.require_touch_id = true;
        assert!(!off.settle_meetings_lock(), "who had it off and turns it on chose it");

        let directory = crate::remote::testing::scratch("preferences-lock-new");
        let mut new = load(&directory.join("preferences.json")).unwrap();
        new.meetings.require_touch_id = true;
        assert!(!new.settle_meetings_lock(), "a new device that turns it on in the setup keeps it");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn meetings_that_exist_stay_locked_when_the_file_does_not_say_whether_they_ask() {
        // A newer version wrote something in Meetings that this one refuses: the part takes its defaults, the lock does not.
        let newer = migrated(r#"{"meetings":{"requireTouchId":true,"someNewSetting":1}}"#);
        assert!(newer.meetings.require_touch_id);
        let mut off = migrated(r#"{"meetings":{"requireTouchId":false,"someNewSetting":1}}"#);
        off.keep_unread_lock(true);
        assert!(!off.meetings.require_touch_id, "who had it off is not asked");

        let directory = crate::remote::testing::scratch("preferences-lock-unread");
        let gone = load(&directory.join("preferences.json")).unwrap();
        fs::remove_dir_all(directory).unwrap();
        for unread in [gone, migrated("[1]"), migrated(r#"{"meetings":{"requireTouchId":"maybe"}}"#)] {
            let mut new = unread.clone();
            new.keep_unread_lock(false);
            assert!(!new.meetings.require_touch_id, "a new device has nothing to lock");
            let mut kept = unread;
            kept.keep_unread_lock(true);
            assert!(kept.meetings.require_touch_id);
            assert!(!kept.settle_meetings_lock(), "and the first unlock does not turn it off");
        }
    }

    #[test]
    fn each_old_duration_migrates_to_its_run_for() {
        let run = |json: &str| migrated(json).activity_run;
        let timer = |seconds| RunFor { mode: RunMode::Timer, seconds, pid: None };
        assert_eq!(run(r#"{"duration":"minutes15"}"#), timer(900));
        assert_eq!(run(r#"{"duration":"minutes30"}"#), timer(1800));
        assert_eq!(run(r#"{"duration":"hour"}"#), timer(3600));
        assert_eq!(run(r#"{"duration":"untilStopped"}"#), RunFor { mode: RunMode::UntilStopped, seconds: 900, pid: None });
        // A new installation and a file without the old field both run for 15 minutes.
        assert_eq!(run("{}"), ACTIVITY_RUN);
        assert_eq!(Preferences::default().activity_run, ACTIVITY_RUN);
    }

    #[test]
    fn an_enabled_schedule_migrates_to_the_schedule_mode_and_keeps_its_times() {
        let preferences = migrated(r#"{"duration":"hour","schedule":{"enabled":true,"start":"08:30","end":"18:00"}}"#);
        assert_eq!(preferences.activity_run, RunFor { mode: RunMode::Schedule, seconds: 3600, pid: None });
        assert!(preferences.schedule.enabled);
        assert_eq!((preferences.schedule.start.as_str(), preferences.schedule.end.as_str()), ("08:30", "18:00"));
        let off = migrated(r#"{"duration":"hour","schedule":{"enabled":false,"start":"08:30","end":"18:00"}}"#);
        assert_eq!(off.activity_run.mode, RunMode::Timer);
    }

    #[test]
    fn a_migrated_file_saves_only_the_new_field() {
        let preferences = migrated(r#"{"duration":"minutes30"}"#);
        let saved = serde_json::to_value(&preferences).unwrap();
        assert!(saved.get("duration").is_none());
        assert_eq!(saved["activityRun"], serde_json::json!({"mode": "timer", "seconds": 1800, "pid": null}));
        let again: Preferences = serde_json::from_value(saved).unwrap();
        assert_eq!(again.activity_run, preferences.activity_run);
    }

    #[test]
    fn the_time_until_the_schedule_ends_counts_to_the_next_end() {
        let schedule = Schedule { enabled: true, ..Schedule::default() };
        assert_eq!(schedule.until_end(time(16, 0)), Some(std::time::Duration::from_secs(3600)));
        assert_eq!(schedule.until_end(time(18, 0)), Some(std::time::Duration::from_secs(23 * 3600)));
        assert_eq!(schedule.until_end(time(17, 0)), Some(std::time::Duration::from_secs(24 * 3600)));
    }

    #[test]
    fn daytime_schedule_includes_start_and_excludes_end() {
        let schedule = Schedule {
            enabled: true,
            ..Schedule::default()
        };
        assert!(!schedule.contains(time(8, 59)));
        assert!(schedule.contains(time(9, 0)));
        assert!(!schedule.contains(time(17, 0)));
    }

    #[test]
    fn overnight_schedule_stays_active_after_midnight() {
        let schedule = Schedule {
            enabled: true,
            start: "22:00".into(),
            end: "06:00".into(),
            more: Vec::new(),
        };
        assert!(schedule.contains(time(22, 0)));
        assert!(schedule.contains(time(5, 59)));
        assert!(!schedule.contains(time(6, 0)));
        assert!(!schedule.contains(time(12, 0)));
    }

    /// A working day with a lunch break: 9:00 to 13:00 and 14:00 to 18:00.
    fn day_with_a_break() -> Schedule {
        Schedule {
            enabled: true,
            end: "13:00".into(),
            more: vec![TimeRange { start: "14:00".into(), end: "18:00".into() }],
            ..Schedule::default()
        }
    }

    #[test]
    fn a_schedule_rests_between_its_ranges() {
        let mut schedule = day_with_a_break();
        for (hour, minute, on) in [(8, 59, false), (9, 0, true), (12, 59, true), (13, 0, false), (13, 59, false), (14, 0, true), (17, 59, true), (18, 0, false)] {
            assert_eq!(schedule.contains(time(hour, minute)), on, "{hour}:{minute}");
        }
        schedule.enabled = false;
        assert!(!schedule.contains(time(10, 0)));
    }

    #[test]
    fn the_next_end_is_the_one_of_the_nearest_range() {
        let schedule = day_with_a_break();
        assert_eq!(schedule.until_end(time(12, 0)), Some(std::time::Duration::from_secs(3600)));
        assert_eq!(schedule.until_end(time(13, 0)), Some(std::time::Duration::from_secs(5 * 3600)));
        assert_eq!(schedule.until_end(time(19, 0)), Some(std::time::Duration::from_secs(18 * 3600)));
    }

    #[test]
    fn every_range_of_a_schedule_is_checked_and_an_old_one_has_a_single_range() {
        let mut schedule = day_with_a_break();
        assert!(schedule.valid());
        schedule.more[0].end = "14:00".into();
        assert!(!schedule.valid());
        schedule.more = vec![TimeRange { start: "14:00".into(), end: "18:00".into() }; Schedule::MAX_RANGES];
        assert!(!schedule.valid());
        let old: Schedule = serde_json::from_str(r#"{"enabled":true,"start":"08:30","end":"18:00"}"#).unwrap();
        assert!(old.valid() && old.more.is_empty() && old.contains(time(13, 30)));
    }

    #[test]
    fn preferences_of_a_newer_version_keep_what_this_one_reads() {
        // A beta wrote a theme this version does not know and a field inside Meetings that it refuses: those parts take
        // their defaults, and everything else stays.
        let newer = br#"{"language":"es","theme":"sepia","updateChannel":"beta","meetings":{"someNewSetting":1},"futureField":true}"#;
        let read = read_tolerant(newer).unwrap();
        assert!(matches!(read.language, Language::Es));
        assert!(matches!(read.theme, Theme::System));
        assert_eq!(read.update_channel, UpdateChannel::Beta);
        assert!(read_tolerant(b"not json").is_err());
        assert!(read_tolerant(b"[1]").is_ok());
    }

    #[test]
    fn proxy_enforce_apps_round_trips_at_root_without_adding_fields_to_proxy_apps() {
        let dir = crate::test_support::temp_root().join(format!("lw-pref-enforce-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("preferences.json");

        let mut prefs = Preferences::default();
        for app in &mut prefs.proxy.apps {
            if app.id == "claude-app" {
                app.enforce_app_launch = true;
            }
        }
        save(&path, &prefs).unwrap();

        let raw: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["proxyEnforceApps"], serde_json::json!(["claude-app"]));
        for entry in raw["proxy"]["apps"].as_array().unwrap() {
            assert!(entry.get("enforceAppLaunch").is_none());
        }

        let loaded = load(&path).unwrap();
        assert!(loaded.proxy.apps.iter().find(|a| a.id == "claude-app").unwrap().enforce_app_launch);
        assert!(!loaded.proxy.apps.iter().find(|a| a.id == "codex-app").unwrap().enforce_app_launch);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn hub_meeting_output_persists_at_root_and_stays_downgrade_safe_without_direct_fallback() {
        use crate::meetings::settings::Output;
        let directory = crate::remote::testing::scratch("preferences-meeting-hub-output");
        let path = directory.join("preferences.json");

        // Direct Hub output round-trips across restart and stays downgrade-safe.
        let mut chosen = load(&path).unwrap();
        chosen.meetings.output = Output::Hub { hub: "0123456789abcdef0123456789abcdef".into(), via: None };
        save(&path, &chosen).unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(disk["meetingOutput"], serde_json::json!({"kind": "hub", "hub": "0123456789abcdef0123456789abcdef"}));
        assert_eq!(
            disk["meetings"]["output"],
            serde_json::json!({"kind": "device", "device": "0123456789abcdef0123456789abcdef"}),
            "older readers see a fail-closed device placeholder, never direct"
        );
        assert_eq!(load(&path).unwrap().meetings.output, chosen.meetings.output);

        // Bridged Hub output round-trips across restart too.
        chosen.meetings.output = Output::Hub {
            hub: "0123456789abcdef0123456789abcdef".into(),
            via: Some("fedcba9876543210fedcba9876543210".into()),
        };
        save(&path, &chosen).unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            disk["meetingOutput"],
            serde_json::json!({"kind": "hub", "hub": "0123456789abcdef0123456789abcdef", "via": "fedcba9876543210fedcba9876543210"})
        );
        assert_eq!(load(&path).unwrap().meetings.output, chosen.meetings.output);

        // Switching back to Direct or Device removes `meetingOutput` and restores standard storage.
        chosen.meetings.output = Output::Direct;
        save(&path, &chosen).unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(disk.get("meetingOutput").is_none());
        assert_eq!(disk["meetings"]["output"], serde_json::json!({"kind": "direct"}));
        assert_eq!(load(&path).unwrap().meetings.output, Output::Direct);

        // A hand-edited invalid `meetingOutput` (e.g. self-bridged or bad id) is ignored on load so future saves still work.
        let mut corrupt = disk;
        corrupt["meetingOutput"] = serde_json::json!({"kind": "hub", "hub": "hub-1", "via": "hub-1"});
        fs::write(&path, serde_json::to_vec(&corrupt).unwrap()).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.meetings.output, Output::Direct);
        assert_eq!(loaded.meetings.validate(), Ok(()));

        fs::remove_dir_all(directory).unwrap();
    }
}
