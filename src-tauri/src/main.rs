#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod activity;
mod apps;
mod caffeinate;
mod capabilities;
mod clipboard;
mod devices;
mod dispatch;
mod inbox;
mod journal;
mod launcher;
mod shortcut;
mod lid;
mod links;
mod meetings;
mod platform;
mod preferences;
mod proxy;
mod providers;
mod remote;
mod resume;
mod reveal;
mod run_for;
mod sealed;
mod keychain_gate;
mod spawn;
mod update_note;
mod whiteboard;
#[cfg(test)]
mod test_support;

mod notifications;
mod panel;
mod presentation;
mod single_instance;
mod tray;
mod updates;

use activity::Activity;
use caffeinate::Caffeinate;
use proxy::Proxy;
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use tauri::{Emitter, Manager, RunEvent};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum ToolId {
    Activity,
    Caffeinate,
    Proxy,
    Meetings,
}

#[derive(Serialize)]
struct Statuses {
    activity: activity::Status,
    caffeinate: caffeinate::Status,
    proxy: proxy::Status,
    meetings: meetings::Status,
}

struct Tools {
    activity: Activity,
    caffeinate: Caffeinate,
    proxy: Proxy,
    meetings: meetings::Meetings,
    lid: lid::Lid,
    /// The provider servers and their gateways. It holds its own locks, so a clone works without this one.
    providers: providers::Providers,
}

impl Tools {
    fn statuses(&mut self) -> Statuses {
        Statuses {
            activity: self.activity.status(),
            caffeinate: self.caffeinate.status(),
            proxy: self.proxy.status(),
            meetings: self.meetings.status(),
        }
    }

    /// The mode of each tool, for the journal.
    fn modes(&mut self) -> [(&'static str, &'static str); 4] {
        let now = self.statuses();
        [("activity", now.activity.mode), ("caffeinate", now.caffeinate.mode), ("proxy", now.proxy.mode), ("meetings", now.meetings.mode)]
    }

    /// The tools an update must start again after its restart.
    /// A scheduled Activity session is left out, because its schedule starts it.
    fn running(&mut self) -> Vec<ToolId> {
        let current = self.statuses();
        [
            (ToolId::Activity, current.activity.mode == "manual"),
            (ToolId::Caffeinate, current.caffeinate.mode != "off"),
            (ToolId::Proxy, current.proxy.mode != "off"),
            (ToolId::Meetings, current.meetings.mode != "off"),
        ]
        .into_iter()
        .filter_map(|(tool, on)| on.then_some(tool))
        .collect()
    }

    /// Applies the closed-lid choice to the system for the current Caffeinate state.
    fn reconcile_lid(&mut self) -> bool {
        let mode = self.activity.preferences().lid_awake;
        let active = self.caffeinate.status().mode != "off";
        self.lid.reconcile(mode, active)
    }

    /// Records when each tool that was off is now on, for the Last used order of Tools.
    fn record_used(&mut self, before: &Statuses) {
        let after = self.statuses();
        let turned_on = |was: &str, is: &str| was == "off" && is != "off";
        let changes = [
            (turned_on(before.activity.mode, after.activity.mode), ToolId::Activity),
            (turned_on(before.caffeinate.mode, after.caffeinate.mode), ToolId::Caffeinate),
            (turned_on(before.proxy.mode, after.proxy.mode), ToolId::Proxy),
            (turned_on(before.meetings.mode, after.meetings.mode), ToolId::Meetings),
        ];
        if !changes.iter().any(|(on, _)| *on) {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64);
        let mut preferences = self.activity.preferences();
        for (on, tool) in changes {
            if !on {
                continue;
            }
            let slot = match tool {
                ToolId::Activity => &mut preferences.last_used.activity,
                ToolId::Caffeinate => &mut preferences.last_used.caffeinate,
                ToolId::Proxy => &mut preferences.last_used.proxy,
                ToolId::Meetings => &mut preferences.last_used.meetings,
            };
            *slot = Some(now);
        }
        // The order of Tools is a convenience, so a failed save changes nothing else.
        let _ = self.activity.save_preferences(preferences);
    }

    fn set_active(&mut self, tool: ToolId, active: bool) {
        let before = self.statuses();
        self.switch(tool, active);
        self.record_used(&before);
    }

    /// A power that the person pressed (the panel or the menu). Detect meetings keeps what they chose for the next
    /// launch; a stop at quit goes through `set_active` and keeps it.
    fn choose(&mut self, tool: ToolId, active: bool) {
        self.set_active(tool, active);
        if tool == ToolId::Meetings {
            let on = self.statuses().meetings.mode != "off";
            let mut preferences = self.activity.preferences();
            if preferences.quick_start.meetings != on {
                preferences.quick_start.meetings = on;
                if let Err(error) = self.activity.save_preferences(preferences) {
                    eprintln!("Lazy Worker could not keep Detect meetings: {error}");
                }
            }
        }
    }

    fn switch(&mut self, tool: ToolId, active: bool) {
        match tool {
            ToolId::Activity => {
                self.activity.set_active(active);
            }
            ToolId::Caffeinate => {
                self.caffeinate
                    .set_active(active, &self.activity.preferences().caffeinate);
            }
            ToolId::Proxy => {
                self.proxy
                    .set_active(active, &self.activity.preferences().proxy);
            }
            ToolId::Meetings => self.meetings.set_active(active),
        }
    }

    fn save_caffeinate_settings(
        &mut self,
        settings: caffeinate::CaffeinateSettings,
    ) -> Result<Statuses, &'static str> {
        settings.validate()?;
        let mut preferences = self.activity.preferences();
        preferences.caffeinate = settings.clone();
        self.activity.save_preferences(preferences)?;
        self.caffeinate.apply_settings(settings);
        Ok(self.statuses())
    }

    /// Turns Keep awake on for `seconds`, once: the saved settings keep their own duration. A session that
    /// already runs takes the new duration and counts it from now.
    fn start_caffeinate_for(&mut self, seconds: u32) -> Result<Statuses, &'static str> {
        if !(1..=86_400).contains(&seconds) {
            return Err("saveFailed");
        }
        let before = self.statuses();
        let mut settings = self.activity.preferences().caffeinate;
        settings.run = run_for::RunFor { mode: run_for::RunMode::Timer, seconds, pid: None };
        if before.caffeinate.mode == "off" {
            self.caffeinate.set_active(true, &settings);
        } else {
            self.caffeinate.apply_settings(settings);
        }
        self.record_used(&before);
        Ok(self.statuses())
    }

    fn start_selected(&mut self) -> Statuses {
        let preferences = self.activity.preferences();
        let current = self.statuses();
        self.start_quick(&preferences, &current);
        self.record_used(&current);
        self.statuses()
    }

    fn stop_selected(&mut self) -> Statuses {
        let preferences = self.activity.preferences();
        let current = self.statuses();
        if preferences.quick_start.activity && current.activity.mode != "off" {
            self.activity.set_active(false);
        }
        if preferences.quick_start.caffeinate && current.caffeinate.mode != "off" {
            self.caffeinate.set_active(false, &preferences.caffeinate);
        }
        if preferences.quick_start.proxy && current.proxy.mode != "off" {
            self.proxy.set_active(false, &preferences.proxy);
        }
        self.statuses()
    }

    /// Before a restart: a device with its lid closed sleeps, and locks, in the moment that nothing keeps it awake.
    /// True when it stays awake: what this run holds then ends with its process, after the new hold began.
    fn stay_awake_for_next_run(&mut self) -> bool {
        let lid = self.lid.hand_over();
        let stays = self.caffeinate.hold_past_exit(NEXT_RUN, lid.as_deref());
        if !stays {
            self.lid.take_back();
        }
        stays
    }

    fn start_quick(&mut self, preferences: &preferences::Preferences, current: &Statuses) {
        if preferences.quick_start.activity
            && current.activity.supported
            && current.activity.mode == "off"
        {
            self.activity.set_active(true);
        }
        if preferences.quick_start.caffeinate
            && current.caffeinate.supported
            && current.caffeinate.mode == "off"
        {
            self.caffeinate.set_active(true, &preferences.caffeinate);
        }
        if preferences.quick_start.proxy && current.proxy.mode == "off" {
            self.proxy.set_active(true, &preferences.proxy);
        }
        self.providers.start_quick(&preferences.providers);
    }
}

type Controller = Arc<Mutex<Tools>>;

/// The app ends to start again, and does not leave.
static RESTARTS: AtomicBool = AtomicBool::new(false);
/// How long the next run has to start before the device may sleep again.
const NEXT_RUN: u32 = 120;

/// How long a listener that comes back after a restart waits for its port.
const RESTORE_WAIT: Duration = Duration::from_secs(10);

/// True when this launch found no saved preferences, so it is a new installation.
struct FirstRun(bool);

/// The file that says the setup of the first run has not closed yet. `SetSeenVersion`, sent when it closes, removes it.
pub(crate) const SETUP_PENDING: &str = "setup-pending";

/// Records the running tools and whether the panel is open, so the launch after an update brings both back.
fn remember_running(app: &tauri::AppHandle) {
    let Ok(directory) = app.path().app_config_dir() else {
        return;
    };
    let panel_open = app.get_webview_window("main").is_some_and(|panel| panel.is_visible().unwrap_or(false));
    if let Ok(mut tools) = app.state::<Controller>().lock() {
        resume::remember(&directory, &tools.running(), panel_open);
    };
}

/// How long the app must have run for a restart to be worth it, so an engine that cannot start does not restart it forever.
const RESTART_AFTER: Duration = Duration::from_secs(20);

/// No window can draw any more, so the app starts again as it was. The Board saved its last change as the person made it.
fn web_engine_ended(app: &tauri::AppHandle) {
    journal::event_paced("engine", &[], &[]);
    static ONCE: std::sync::Once = std::sync::Once::new();
    if app.state::<Launched>().0.elapsed() > RESTART_AFTER {
        ONCE.call_once(|| {
            remember_running(app);
            app.request_restart();
        });
    }
}

/// When this run of the app started.
struct Launched(std::time::Instant);

/// Gives every page of the app what this system can do, before any script of the page runs.
fn system_facts(system: &platform::System) -> tauri::plugin::TauriPlugin<tauri::Wry> {
    let facts = serde_json::to_string(&system.facts()).expect("the facts are plain values");
    tauri::plugin::Builder::new("system-facts")
        .js_init_script(format!("Object.defineProperty(window, \"__LAZY_WORKER_SYSTEM__\", {{ value: {facts} }});"))
        .build()
}

/// The words of the bell for a job that went on to the new suggested model.
fn moved_key(role: meetings::settings::Role) -> &'static str {
    match role {
        meetings::settings::Role::Format => "meetingsModelMovedFormat",
        meetings::settings::Role::Summary => "meetingsModelMovedSummary",
        meetings::settings::Role::Slides => "meetingsModelMovedSlides",
    }
}

/// Reads which model each job of Meetings uses while it follows the suggestion, and tells the bell about a job that went on to
/// another one. What it read is saved first, so a change is said once. No lock is held while a service answers.
fn follow_models(app: &tauri::AppHandle, engines: &meetings::engine::Engines, tools: &Mutex<Tools>) {
    let Ok(seen) = tools.lock().map(|tools| tools.activity.preferences().meeting_models) else { return };
    let (now, moved) = engines.follow(&seen);
    // The news of a job that uses another model by now, such as one the person chose, is over.
    for role in meetings::settings::Role::ALL {
        let used = now.iter().find(|entry| entry.role == role).map(|entry| &entry.model);
        inbox::end(app, moved_key(role), |params| params.get("model") != used);
    }
    if now == seen {
        return;
    }
    let saved = tools.lock().map_err(crate::journal::because("saveFailed")).and_then(|mut tools| {
        let mut preferences = tools.activity.preferences();
        preferences.meeting_models = now;
        tools.activity.save_preferences(preferences)
    });
    if saved.is_err() {
        return;
    }
    for change in moved {
        let route = match change.role {
            meetings::settings::Role::Format => "meetings:models-format",
            meetings::settings::Role::Summary => "meetings:models-summary",
            meetings::settings::Role::Slides => "meetings:models-slides",
        };
        inbox::record(
            app,
            inbox::NewEntry {
                kind: inbox::Kind::Info,
                key: moved_key(change.role).into(),
                params: [("model".to_owned(), change.to)].into(),
                route: Some(route.into()),
                live: false,
            },
            inbox::Alert::No,
            inbox::Repeat::Replace,
        );
    }
}

/// The words of the bell for the first time that Meetings can record.
const READY_TO_RECORD: &str = "meetingsDownloadsDone";

fn main() {
    // No core file of this process can hold a key or a transcript, and no helper below needs one either.
    meetings::vault::harden();
    let _ = platform::own_program();
    // Started by the app as a part of it: one fixed task of an administrator, or one end of a mirror.
    if let Some(code) = platform::run_part_if_requested() {
        std::process::exit(code);
    }
    // Started by an `ssh` of this app as its askpass: ask the app for the passphrase of the device key and exit.
    if let Some(code) = remote::askpass::run_if_requested() {
        std::process::exit(code);
    }
    // Started by a terminal as `shell <device id> <token>`: attach to the shell that the app opens.
    if let Some(code) = remote::attach::run_if_requested() {
        std::process::exit(code);
    }
    // Windows only connects to other devices, so no sshd there starts this app.
    // Started by sshd as `remote --peer <id>` or `remote --pair`: relay lines and exit, before any window code.
    #[cfg(unix)]
    if let Some(code) = remote::helper::shell::run_if_requested() {
        std::process::exit(code);
    }
    // Started by the `.command` script of a launch with a provider: take the plan and `exec` the client.
    if let Some(code) = providers::launch::run_if_requested() {
        std::process::exit(code);
    }
    journal::watch_panics();
    // The adapters of this system, built once. Domain types take the fields they need.
    let system = platform::system();
    platform::prepare_windows();
    // The pictures of shared screens come from the vault through a scheme of their own, with no copy kept by the web view.
    let builder = tauri::Builder::default()
        .plugin(system_facts(&system))
        .manage(system)
        .register_asynchronous_uri_scheme_protocol(meetings::screens::protocol::SCHEME, |context, request, responder| {
            let (app, window, path) = (context.app_handle().clone(), context.webview_label().to_owned(), request.uri().path().to_owned());
            // The vault may ask for Touch ID or wait on a write, so the answer is made off the thread of the web view.
            meetings::screens::protocol::spawn(move || {
                let vault = app.try_state::<Controller>().and_then(|controller| controller.lock().ok().map(|tools| tools.meetings.vault()));
                responder.respond(match vault {
                    Some(vault) => meetings::screens::protocol::respond(&vault, &window, &path),
                    None => tauri::http::Response::builder().status(404).header("Cache-Control", "no-store").body(Vec::new()).expect("a fixed response"),
                });
            });
        })
        .register_asynchronous_uri_scheme_protocol(whiteboard::storage::protocol::SCHEME, |context, request, responder| {
            let (app, window, uri) = (context.app_handle().clone(), context.webview_label().to_owned(), request.uri().clone());
            whiteboard::storage::protocol::spawn(move || {
                if uri.host() == Some("screen") {
                    responder.respond(app.state::<whiteboard::screen_assets::ScreenAssets>().respond(&window, &uri));
                    return;
                }
                let store = whiteboard::host::store(&app);
                responder.respond(whiteboard::storage::protocol::respond(store.as_deref(), &window, &uri));
            });
        });
    let builder = builder
        .plugin(single_instance::plugin())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init());
    let app = platform::watch_web_processes(builder, whiteboard::host::page_crashed, web_engine_ended)
        .manage(Launched(std::time::Instant::now()))
        .manage(reveal::Reveal::default())
        .manage(Arc::new(meetings::floating::Floating::default()))
        .setup(|app| {
            let system = app.state::<platform::System>().inner().clone();
            let directory = app.path().app_config_dir()?;
            preferences::prepare(&directory)?;
            let last_run = journal::start(&directory);
            // A copy that is not a release keeps the numbers of Meetings to tune it (never content).
            meetings::diagnostics::start(&directory);
            // And keeps the audio of a recording for the speech benchmark only when asked (`LW_KEEP_SPEECH_AUDIO`).
            meetings::transcribe::keep::start(&directory);
            let path = directory.join("preferences.json");
            // The first run lasts until its setup closes, not until something is saved: a permission that makes macOS
            // reopen the app (Screen Recording) comes back to the setup. A marker file holds it across that restart.
            let pending = directory.join(SETUP_PENDING);
            let first_run = !path.exists() || pending.exists();
            if first_run {
                let _ = std::fs::write(&pending, b"");
            }
            // A new installation reads nothing of the Keychain until the setup guide says why (`keychain_gate`).
            if first_run && system.secrets.asks_person() {
                keychain_gate::close_until_allowed();
            }
            journal::follow(app.handle(), last_run);
            app.manage(FirstRun(first_run));
            let mut preferences = preferences::load(&path)?;
            let vault = Arc::new(meetings::Vault::new(directory.join("meetings"), system.secrets.clone(), system.verification.clone(), system.session_activity.clone()));
            // Before anything saves them.
            preferences.keep_unread_lock(vault.state().exists);
            // A client that went through the typed Pass-through address, which is gone, now leaves from
            // this Mac. The preferences say so once: saved now, and told in the bell below.
            let moved = std::mem::take(&mut preferences.proxy.moved);
            if moved {
                let _ = preferences::save(&path, &preferences);
            }
            let start_tools_on_launch = preferences.start_tools_on_launch;
            let detect_meetings = preferences.quick_start.meetings;
            // A person who used Meetings before the first-use steps existed never sees them.
            if !preferences.meetings.first_use_done && vault.state().exists {
                preferences.meetings.first_use_done = true;
                let _ = preferences::save(&path, &preferences);
            }
            // The launches whose clients ran when the last Lazy Worker ended. They come back below.
            let remembered = providers::launches::load(&directory);
            let mut tools = Tools {
                activity: Activity::new(preferences, path, system.processes.clone(), system.presence.clone()),
                caffeinate: Caffeinate::new(system.processes.clone(), system.power.clone()),
                proxy: Proxy::new(),
                meetings: meetings::Meetings::new(
                    system.meeting_support.clone(),
                    vault,
                    system.meeting_audio.clone(),
                    system.meeting_screen.clone(),
                    system.transcriber.clone(),
                    system.speakers.clone(),
                    system.language_model.clone(),
                    system.model_servers.clone(),
                    system.secrets.clone(),
                    directory.join("models"),
                ),
                lid: lid::Lid::new(directory.clone(), system.power.clone()),
                providers: providers::Providers::system(
                    system.secrets.clone(),
                    providers::launches::Store::at(&directory, remembered.clone()),
                    system.processes.clone(),
                ),
            };
            let ready_to_record = tools.meetings.models().can_record();
            tools.meetings.prepare_required();
            // The audio of a recording waits there, sealed with a key in memory, until its meeting is processed.
            tools.meetings.keep_audio_in(directory.join("meeting-audio"));
            // After an update, the tools that were on return. Their clients are still open.
            let mut through_devices = Vec::new();
            // Startup Quick start also opens the marked applications of devices, as it does the clients of the proxy:
            // after an update that resumed the running tools, it leaves them alone.
            let mut open_applications = false;
            let mut start_desktop_quick = false;
            let resumed = resume::take(&directory);
            // The panel opens when the person opens the app. After an update it is as it was, and at login only the
            // menu bar item shows.
            let opens_panel = resumed.as_ref().map_or_else(|| !system.login_item.opened_app(), |resumed| resumed.panel_open);
            if let Some(resumed) = resumed {
                for tool in resumed.tools {
                    tools.set_active(tool, true);
                }
            } else if start_tools_on_launch {
                open_applications = true;
                start_desktop_quick = true;
                tools.start_selected();
                // Opening an app can wait for a shell, so it stays off the startup path.
                // Desktop built-ins (Claude App, Codex App) run through `AppGuard` after `restore()`,
                // so a panel restart preserves already-managed running apps and offline Pass-through apps wait.
                let settings = tools.activity.preferences().proxy;
                let (mut here, mut devices) = settings.quick_start_clients();
                here.retain(|id| !proxy::BuiltIn::of(id).is_some_and(proxy::BuiltIn::is_app));
                devices.retain(|(id, _)| !proxy::BuiltIn::of(id).is_some_and(proxy::BuiltIn::is_app));
                through_devices = devices;
                thread::spawn(move || {
                    for id in here {
                        let _ = proxy::launch(&settings, &id);
                    }
                });
            }
            // Detect meetings comes back as the person left it.
            if detect_meetings {
                tools.set_active(ToolId::Meetings, true);
            }
            // A desktop app that still runs keeps its listener, so Quick start leaves it as it is.
            through_devices.retain(|(id, _)| !remembered.iter().any(|entry| entry.client == *id && providers::launches::alive(&*system.processes, entry)));
            let restoring = tools.providers.clone();
            let controller = Arc::new(Mutex::new(tools));
            let clock = Arc::downgrade(&controller);
            // The recorder reads the settings from the app when it needs them, and never under its own locks.
            if let Ok(tools) = controller.lock() {
                let settings = Arc::downgrade(&controller);
                let read: Arc<dyn Fn() -> meetings::Settings + Send + Sync> = Arc::new(move || {
                    settings.upgrade().and_then(|tools| tools.lock().ok().map(|tools| tools.activity.preferences().meetings)).unwrap_or_default()
                });
                tools.meetings.recorder().set_settings(read.clone());
                tools.meetings.transcription().set_settings(read.clone());
                tools.meetings.screens().set_settings(read.clone());
                tools.meetings.summaries().set_settings(read);
                // The names of folders and the dates in titles that the app writes by itself use the language of the app.
                let speaking = Arc::downgrade(&controller);
                let speaking: meetings::organize::organizer::Speaking = Arc::new(move || {
                    let language = speaking.upgrade().and_then(|tools| tools.lock().ok().map(|tools| tools.activity.preferences().language));
                    match language {
                        Some(preferences::Language::Es) => meetings::export::Language::Es,
                        Some(preferences::Language::En) => meetings::export::Language::En,
                        _ if matches!(preferences::system_language(), preferences::Language::Es) => meetings::export::Language::Es,
                        _ => meetings::export::Language::En,
                    }
                });
                tools.meetings.summaries().organizer().set_language(speaking.clone());
                tools.meetings.screens().set_language(speaking);
                tools.meetings.engines().set_source(meetings::engine::Source::reading(&controller));
                // The system prompt of the vault says what the app wants in the language the app speaks now. The vault
                // opens with no lock of the app held, so this reads the preferences safely.
                let speaking = Arc::downgrade(&controller);
                tools.meetings.vault().set_unlock_reason(Arc::new(move || {
                    let language = speaking.upgrade().and_then(|tools| tools.lock().ok().map(|tools| tools.activity.preferences().language));
                    let spanish = match language {
                        Some(preferences::Language::Es) => true,
                        Some(preferences::Language::En) => false,
                        _ => matches!(preferences::system_language(), preferences::Language::Es),
                    };
                    if spanish { "abrir tus reuniones" } else { "open your meetings" }.to_owned()
                }));
            }
            // The live view hears each new segment as it is written, and the person hears why a recording cannot be written.
            if let Ok(tools) = controller.lock() {
                let handle = app.handle().clone();
                let transcription = tools.meetings.transcription();
                let summaries = tools.meetings.summaries();
                let followed = summaries.clone();
                let naming = tools.meetings.naming();
                let named = naming.clone();
                let sender = handle.clone();
                transcription.set_events(Arc::new(move |event| {
                    // The summaries follow the transcription: a worker for each meeting.
                    followed.observe(&event);
                    // So do the names: the voice of each phrase is what the names read on the meeting window count against.
                    named.heard(&event);
                    // The panel and the floating window of the recording hear the same text.
                    let _ = sender.emit_to("main", "meeting-transcript", &event);
                    let _ = sender.emit_to(meetings::floating::LABEL, "meeting-transcript", event);
                }));
                // Formatted lines go the way of the transcript as `{"kind": "formatted", "meeting", "lines": [{"id", "text"}]}`:
                // a view shows the text in place of the line with that id and keeps the real text for the sources.
                summaries.set_events(Arc::new(move |event| match event {
                    event @ meetings::summary::Event::Formatted { .. } => {
                        let _ = handle.emit_to("main", "meeting-transcript", &event);
                        let _ = handle.emit_to(meetings::floating::LABEL, "meeting-transcript", event);
                    }
                    other => {
                        let _ = handle.emit_to("main", "meeting-summary", &other);
                        let _ = handle.emit_to(meetings::floating::LABEL, "meeting-summary", other);
                    }
                }));
                let recorder = tools.meetings.recorder();
                // The names that the person confirmed, and what became of the shared screens, reach the panel and the floating
                // window. Both are content, and never go to a log.
                let panel = app.handle().clone();
                naming.set_events(Arc::new(move |event| {
                    let _ = panel.emit_to("main", "meeting-voices", &event);
                    let _ = panel.emit_to(meetings::floating::LABEL, "meeting-voices", event);
                }));
                let panel = app.handle().clone();
                let screens = tools.meetings.screens();
                screens.set_events(Arc::new(move |event| {
                    let _ = panel.emit_to("main", "meeting-picture", &event);
                    let _ = panel.emit_to(meetings::floating::LABEL, "meeting-picture", event);
                }));
                screens.set_warning(Arc::new({
                    let recorder = recorder.clone();
                    move |code| recorder.host().warn(code)
                }));
                transcription.set_warning(Arc::new({
                    let recorder = recorder.clone();
                    move |code| recorder.host().warn(code)
                }));
                summaries.set_warning(Arc::new(move |code| recorder.host().warn(code)));
                // While downloads of Meetings run, the bell holds one live entry with how far they are, and it goes when
                // they end. The store is read with no lock of the app held.
                let store = tools.meetings.models();
                let watcher = app.handle().clone();
                thread::spawn(move || loop {
                    let models = store.state();
                    let running: Vec<_> = [&models.transcription, &models.voices, &models.embedding, &models.screens]
                        .into_iter()
                        .filter(|model| matches!(model.status, meetings::model::ModelStatus::Downloading | meetings::model::ModelStatus::Paused))
                        .collect();
                    let bytes: u64 = running.iter().map(|model| model.bytes).sum();
                    let done: u64 = running.iter().map(|model| model.done).sum();
                    let percent = (done.saturating_mul(100) / bytes.max(1)).min(100);
                    inbox::set_live(
                        &watcher,
                        inbox::NewEntry {
                            kind: inbox::Kind::Info,
                            key: "meetingsDownloadsLive".into(),
                            params: [("percent".to_owned(), format!("{percent}%"))].into(),
                            route: Some("meetings:downloads".into()),
                            live: true,
                        },
                        !running.is_empty(),
                    );
                    thread::sleep(Duration::from_secs(1));
                });
                // A job of Meetings that follows the suggested model goes on to the next one by itself, and the bell says so.
                // While a plan that writes for Meetings has less left than the limit of the person, the bell holds one live
                // entry that says how much and what happens then. Both read the Keychain, so they wait for the gate.
                let engines = tools.meetings.engines();
                let low = app.handle().clone();
                let follower = Arc::downgrade(&controller);
                thread::spawn(move || loop {
                    if let Some(tools) = follower.upgrade().filter(|_| keychain_gate::is_open()) {
                        follow_models(&low, &engines, &tools);
                    }
                    // It never reads the Keychain: the program of the person holds its own session.
                    engines.watch_claude();
                    let found = if keychain_gate::is_open() { engines.low_plan() } else { None };
                    let (plan, left, detail) = match found {
                        Some((plan, usage, action)) => (
                            match plan {
                                meetings::settings::Plan::Chatgpt => "ChatGPT",
                                meetings::settings::Plan::Copilot => "GitHub Copilot",
                                meetings::settings::Plan::Claude => "Claude Code",
                            },
                            usage.left,
                            if action == meetings::settings::LimitAction::Stop { "meetingsPlanLowStopDetail" } else { "meetingsPlanLowWarnDetail" },
                        ),
                        None => ("", 0, ""),
                    };
                    inbox::set_live(
                        &low,
                        inbox::NewEntry {
                            kind: inbox::Kind::Info,
                            key: "meetingsPlanLowLive".into(),
                            params: [("plan".to_owned(), plan.to_owned()), ("left".to_owned(), format!("{left}%")), ("detail".to_owned(), detail.to_owned())].into(),
                            route: Some("meetings:summaries".into()),
                            live: true,
                        },
                        found.is_some(),
                    );
                    thread::sleep(Duration::from_secs(60));
                });
                // A download of Meetings that fails reaches the bell until one ends well. The first time ever that a recording
                // can start, the bell says so; a model that a later version replaces downloads in silence.
                let bell = app.handle().clone();
                let store = tools.meetings.models();
                tools.meetings.models().set_finished(Arc::new(move |_kind, ended, _remaining| {
                    let (kind, key, params, repeat) = match ended {
                        Ok(()) => {
                            inbox::end(&bell, "meetingsDownloadFailedNotice", |_| true);
                            if !store.can_record() {
                                return;
                            }
                            (inbox::Kind::Info, READY_TO_RECORD, Default::default(), inbox::Repeat::First)
                        }
                        Err(code) => (inbox::Kind::Error, "meetingsDownloadFailedNotice", [("detail".to_owned(), code.to_owned())].into(), inbox::Repeat::Replace),
                    };
                    inbox::record(&bell, inbox::NewEntry { kind, key: key.into(), params, route: Some("meetings".into()), live: false }, inbox::Alert::No, repeat);
                }));
            }
            app.manage(controller);
            app.manage(launcher::Launcher::new());
            app.manage(whiteboard::Host::new());
            app.manage(whiteboard::screen_assets::ScreenAssets::default());
            // The panel is made hidden and shows once its page has painted, when this launch opens it.
            if let Some(panel) = app.get_webview_window("main") {
                // Transparent, so the glass of `panel::adopt` shows behind the page from the first frame. Without a glass
                // there is nothing behind it but black.
                if app.state::<platform::System>().capabilities.glass {
                    let _ = panel.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
                }
                if opens_panel {
                    reveal::created(app.handle(), "main");
                } else {
                    reveal::created_closed(app.handle(), "main");
                }
            }
            let notifications = inbox::Inbox::open(directory.join("notifications.json"));
            // What a past run stated is stated again while it is still true.
            let _ = notifications.settle(&app.package_info().version.to_string());
            // Meetings could record before this launch, so that is no news.
            if ready_to_record {
                let _ = notifications.mark_said(READY_TO_RECORD);
            }
            app.manage(notifications);
            if moved {
                inbox::record(
                    app.handle(),
                    inbox::NewEntry {
                        kind: inbox::Kind::Info,
                        key: "passThroughMoved".into(),
                        params: [("detail".to_owned(), "passThroughMovedDetail".to_owned())].into(),
                        route: Some("proxy".into()),
                        live: false,
                    },
                    inbox::Alert::No,
                    inbox::Repeat::Once,
                );
            }
            app.manage(remote::service::Service::start(app.handle(), &directory));
            launcher::set_host(app.handle(), Arc::new(remote::launcher_host::AppHost(app.handle().clone())));
            // The desktop apps of AI clients that another device opens here open by their saved routes.
            app.manage(apps::Routes(Box::new(remote::app_route::Routes(app.handle().clone()))));
            // The applications of devices that were in use when the app ended open again, and the marked ones with Quick
            // start, each once its device answers.
            app.state::<remote::service::Service>().arm_applications(open_applications);
            // The engine of Meetings may leave through the Pass-through of a paired device or a hub (Conexión):
            // its way out is a listener of that call, which ends with it.
            {
                let (handle, providers) = (app.handle().clone(), restoring.clone());
                let route: meetings::engine::Route = Arc::new(move |output| {
                    let service = handle.state::<remote::service::Service>();
                    match output {
                        meetings::settings::Output::Direct => Err("badRequest"),
                        meetings::settings::Output::Device { device } => providers.open_route(device, service.device_streams()?),
                        meetings::settings::Output::Hub { hub, via } => {
                            let streams = service.hub_pass_through_streams(hub, via.as_deref())?;
                            providers.open_route(hub, streams)
                        }
                    }
                });
                if let Ok(tools) = app.state::<Controller>().lock() {
                    tools.meetings.engines().set_route(route);
                }
            }
            app.manage(dispatch::AppGuard::start(app.handle()));
            // The listeners of desktop apps that still run come back on their ports. The ending Lazy
            // Worker may hold a port for a moment, so this waits off the startup path, and desktop Quick start
            // and enforcement run right after restore finishes so a panel restart never disturbs managed apps.
            let handle = app.handle().clone();
            thread::spawn(move || {
                let apps = handle.state::<Controller>().lock().map(|tools| tools.activity.preferences().proxy.apps).unwrap_or_default();
                let service = handle.state::<remote::service::Service>();
                restoring.restore(remembered, &apps, |route| dispatch::restore_place(&service, route), &proxy::SystemDesktop, RESTORE_WAIT);
                handle.state::<dispatch::AppGuard>().run_startup(start_desktop_quick);
            });
            // A client through the Pass-through of a device needs the service, so it opens after it.
            if !through_devices.is_empty() {
                tauri::async_runtime::spawn(dispatch::quick_start_through_devices(app.handle().clone(), through_devices));
            }
            app.manage(remote::transfers::Transfers::new(remote::transfers::AppLink(app.handle().clone())));
            // The mailbox needs the transfers and the service. A folder that cannot be opened leaves it off.
            match remote::mailbox::Mailbox::open(
                directory.join("mailbox"),
                app.path().home_dir().ok(),
                // A Linux user without the folders of a desktop has no name for it.
                app.path().download_dir().or_else(|_| app.path().home_dir().map(|home| home.join("Downloads"))).ok(),
                remote::mailbox::AppHost(app.handle().clone()),
            ) {
                Ok(mailbox) => {
                    app.manage::<remote::mailbox::Shared>(mailbox);
                    remote::mailbox::start(app.handle());
                }
                Err(code) => eprintln!("Lazy Worker: the mailbox is off ({code})"),
            }
            // The actions come after the service, because their runs are written in its log.
            let handle = app.handle().clone();
            let sink: actions::Sink = std::sync::Arc::new(move |entry| {
                if let Some(service) = handle.try_state::<remote::service::Service>() {
                    service.record(entry);
                }
            });
            // A file that cannot be read leaves the actions off, and the panel says so. It is never replaced.
            let allowed: actions::PeerCheck = {
                let handle = app.handle().clone();
                std::sync::Arc::new(move |id| {
                    handle
                        .try_state::<remote::service::Service>()
                        .is_some_and(|service| service.peer_may_run_actions(id))
                })
            };
            match actions::Actions::open(directory.join("actions.json"), sink, allowed) {
                Ok(actions) => {
                    actions.start_scheduler();
                    app.manage(actions);
                }
                Err(code) => eprintln!("Lazy Worker: the actions are off ({code})"),
            }
            let tray_app = {
                app.state::<platform::System>().login_item.renew();
                panel::install(app)?;
                tray::install(app)?;
                app.manage(Mutex::new(presentation::Presentation::default()));
                presentation::refresh(app.handle());
                updates::start(app.handle());
                notifications::install(app.handle());
                let preferences = app
                    .state::<Controller>()
                    .lock()
                    .map(|tools| tools.activity.preferences())
                    .unwrap_or_default();
                launcher::install(app.handle(), &preferences.launcher_shortcut);
                whiteboard::host::install(app.handle(), &preferences.whiteboard_shortcut, &preferences.launcher_shortcut);
                app.handle().clone()
            };
            let mut seconds = 0u64;
            let mut modes_before = [("activity", "off"), ("caffeinate", "off"), ("proxy", "off"), ("meetings", "off")];
            thread::spawn(move || loop {
                thread::sleep(Duration::from_secs(1));
                seconds += 1;
                let Some(controller) = clock.upgrade() else {
                    break;
                };
                let Ok(mut tools) = controller.lock() else {
                    break;
                };
                tools.activity.tick();
                tools.caffeinate.status();
                tools.caffeinate.follow_charger();
                tools.proxy.status();
                tools.reconcile_lid();
                let modes = tools.modes();
                let vault = tools.meetings.vault();
                let summaries = tools.meetings.summaries();
                let settings = tools.activity.preferences().meetings;
                drop(tools);
                for (tool, was, is) in modes_before.iter().zip(modes).filter(|(was, is)| **was != *is).map(|(was, is)| (is.0, was.1, is.1)) {
                    journal::event("state", &[("tool", tool.into()), ("was", was.into()), ("is", is.into())]);
                }
                modes_before = modes;
                // The vault locks when the screen locks, or after the idle time that the person chose.
                vault.tick(settings.require_touch_id, settings.relock);
                // "Guardar transcripciones": once a minute, an open vault drops the transcript of one meeting that is past its time.
                if seconds.is_multiple_of(60) {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
                    // On a thread of its own: a rewrite copies the whole file and must not stall the tray.
                    let vault = vault.clone();
                    thread::spawn(move || {
                        vault.maintain(settings.keep_transcripts, now);
                        // What a process that stopped left undone after a recording: its final summary and formatting.
                        summaries.resume();
                    });
                }
                tray::refresh(&tray_app);
                meetings::floating::sync(&tray_app);
                whiteboard::host::tick(&tray_app);
                presentation::refresh(&tray_app);
                single_instance::reopen_if_requested(&tray_app);
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![dispatch::dispatch])
        .build(tauri::generate_context!())
        .expect("Could not build Lazy Worker");
    #[cfg(target_os = "macos")]
    let app = {
        let mut app = app;
        app.set_activation_policy(tauri::ActivationPolicy::Accessory);
        app
    };
    app.run(|app, event| match event {
        RunEvent::ExitRequested { api, code, .. } if code != Some(tauri::RESTART_EXIT_CODE)
            && whiteboard::exit::defer(app, code.unwrap_or_default()) => {
            api.prevent_exit();
        }
        // Only the person quits with this code. A restart, or the system that shuts down, brings the windows back.
        RunEvent::ExitRequested { code: Some(0), .. } => {
            if let Some(service) = app.try_state::<remote::service::Service>() {
                service.forget_open_applications();
            }
        }
        RunEvent::ExitRequested { code: Some(tauri::RESTART_EXIT_CODE), .. } => RESTARTS.store(true, Ordering::SeqCst),
        RunEvent::Exit => {
            launcher::stop(app);
            whiteboard::host::stop(app);
            presentation::stop(app);
            if let Some(actions) = app.try_state::<actions::Actions>() {
                actions.stop();
            }
            if let Some(service) = app.try_state::<remote::service::Service>() {
                service.stop();
            }
            // A model server that the app started for a summary ends with the app.
            meetings::engine::own::sweep(true);
            let controller = app.state::<Controller>();
            // So does a Claude Code that writes one: the next launch writes it.
            let engines = controller.lock().ok().map(|tools| tools.meetings.engines());
            if let Some(engines) = engines {
                engines.claude().close();
            }
            // A meeting that runs keeps the length it had, and the capture helper ends with its pipes.
            let recorder = controller.lock().ok().map(|tools| tools.meetings.recorder());
            if let Some(recorder) = recorder {
                recorder.stop_and_wait(Duration::from_secs(2));
            }
            if let Ok(mut tools) = controller.lock() {
                let stays_awake = RESTARTS.load(Ordering::SeqCst) && tools.stay_awake_for_next_run();
                tools.set_active(ToolId::Activity, false);
                if !stays_awake {
                    tools.set_active(ToolId::Caffeinate, false);
                }
                tools.set_active(ToolId::Proxy, false);
                tools.set_active(ToolId::Meetings, false);
                // Every token of a launch ends with the app, and so does every gateway.
                tools.providers.stop_all();
                if !stays_awake {
                    tools.reconcile_lid();
                }
            };
            journal::end();
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => {
            let _ = panel::show(app);
        }
        _ => {}
    });
}
