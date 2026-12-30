use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

use tauri::{async_runtime, AppHandle, Emitter, Manager, Url};
use tauri_plugin_updater::{Update, Updater, UpdaterExt};

use crate::preferences::UpdateChannel;

/// The manifest of the beta channel: the newest of the betas and the stable releases. The release command keeps it in
/// the release `channel-beta`, which holds nothing else. The stable channel reads the configured endpoint, the latest
/// release, which GitHub never sets to a prerelease.
const BETA_ENDPOINT: &str = "https://github.com/rendis/lazy-worker/releases/download/channel-beta/latest.json";

/// The notes of every version, which What's new links to.
pub const RELEASES_PAGE: &str = "https://github.com/rendis/lazy-worker/releases";

const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
// A failed check, such as one made while offline, is repeated sooner.
const RETRY_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// How long nobody must have used this device before it restarts by itself to update.
const IDLE_NEEDED: Duration = Duration::from_secs(5 * 60);
/// After waiting this long only because someone uses this device, it updates anyway, with a notice. Our rule: a day.
const USE_CAP: Duration = Duration::from_secs(24 * 60 * 60);
/// The notice before an automatic restart: the devices that control this one show it in their banner.
const NOTICE: Duration = Duration::from_secs(60);
/// How often the automatic update looks again at what it waits for.
const AUTO_TURN: Duration = Duration::from_secs(15);
/// A device that moved a chunk of a file here this recently has a transfer running.
const CHUNK_RECENT: u64 = 30;

#[derive(Default)]
struct Updates {
    available: Option<Update>,
    /// Whether `available` is older than the running version: the stable release that a beta goes back to.
    back: bool,
    installing: bool,
    /// The version already in place of the running one, waiting for a restart that an unsaved board held.
    installed: Option<String>,
    /// Seconds since the Unix epoch of the last check that got an answer.
    checked: Option<u64>,
    /// When the automatic update restarts the app: set at the start of its one-minute notice.
    restart_at: Option<Instant>,
}

impl Updates {
    /// Takes `version` for this restart. True when it must be downloaded, false when only the restart is left.
    fn claim(&mut self, version: &str) -> Result<bool, &'static str> {
        // The update is already on its way here (the automatic update, or an earlier request), so this one waits for it.
        if self.installing {
            return Err("updateAlreadyInstalling");
        }
        self.installing = self.installed.as_deref() != Some(version);
        Ok(self.installing)
    }
}

/// How far an update is, sent to the panel as `update-progress` while it installs: the bytes so far and in all while it
/// downloads (`total` is unknown when the server does not say), then `installing` once the package is here.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateProgress {
    downloaded: u64,
    total: Option<u64>,
    installing: bool,
}

#[derive(Serialize)]
pub struct UpdateStatus {
    version: Option<String>,
    back: bool,
    checked: Option<u64>,
}

pub fn start(app: &AppHandle) {
    app.manage(Mutex::new(Updates::default()));
    app.manage(crate::update_note::UpdateNote::default());
    let configured = app.config().plugins.0.get("updater").is_some_and(|config| {
        config["endpoints"]
            .as_array()
            .is_some_and(|urls| !urls.is_empty())
            && config["pubkey"]
                .as_str()
                .is_some_and(|key| !key.trim().is_empty())
    });
    if !configured || cfg!(feature = "local-preview") {
        return;
    }

    let checks = app.clone();
    thread::spawn(move || loop {
        let checked = async_runtime::block_on(check(&checks)).is_ok();
        if !checked {
            eprintln!("Could not check for an update");
        }
        thread::sleep(if checked { CHECK_INTERVAL } else { RETRY_INTERVAL });
    });
    let app = app.clone();
    thread::spawn(move || {
        let mut auto = Auto { last: Instant::now(), waited_for_use: Duration::ZERO, retry_at: None };
        loop {
            thread::sleep(AUTO_TURN);
            auto_turn(&app, &mut auto, Instant::now());
        }
    });
}

/// What can keep an automatic update waiting. Each one ends by itself, and the update goes on once all have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Blockers {
    /// A meeting records, or its end-of-meeting pass still holds its audio. Never interrupted, however long it takes.
    pub meeting: bool,
    /// A file moves between this device and another one, either way.
    pub transfer: bool,
    /// A shell is open on this device, or from this device on another one.
    pub shell: bool,
    /// Temporary Screen annotations are live in memory on this device.
    pub whiteboard_screen: bool,
}

/// What the automatic update does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A blocker holds it. Waiting for it never counts toward the cap.
    WaitBusy,
    /// Someone uses this device.
    WaitInUse,
    /// Give the one-minute notice, then restart. `forced` when it waited a day only for the person here.
    Restart { forced: bool },
}

/// The rule of the automatic update, apart from the clock and the system: a blocker always waits; then the device must
/// have been idle `IDLE_NEEDED`; after `USE_CAP` of waiting only for the person here, it updates anyway.
pub fn decide(blockers: Blockers, idle: Duration, waited_for_use: Duration) -> Step {
    if blockers.meeting || blockers.transfer || blockers.shell || blockers.whiteboard_screen {
        Step::WaitBusy
    } else if idle >= IDLE_NEEDED {
        Step::Restart { forced: false }
    } else if waited_for_use >= USE_CAP {
        Step::Restart { forced: true }
    } else {
        Step::WaitInUse
    }
}

/// The memory of the automatic update between its turns.
struct Auto {
    last: Instant,
    /// The time it waited only because someone used this device, for the cap. It starts again with each update.
    waited_for_use: Duration,
    /// After a failed install, the automatic update waits until then: the next hour, as the next check.
    retry_at: Option<Instant>,
}

/// What keeps an automatic update waiting now, from the tools that know it.
pub fn blockers(app: &AppHandle) -> Blockers {
    let meeting = app
        .try_state::<crate::Controller>()
        .and_then(|controller| controller.lock().ok().map(|tools| tools.meetings.in_progress()))
        .unwrap_or(false);
    let (shell, uploads) = app
        .try_state::<crate::remote::service::Service>()
        .map_or((false, false), |service| service.busy());
    let transfer = uploads
        || app.try_state::<crate::remote::transfers::Transfers>().is_some_and(|transfers| transfers.busy())
        || crate::remote::server::chunk_within(crate::remote::now(), CHUNK_RECENT);
    let whiteboard_screen = crate::whiteboard::host::snapshot(app).is_ok_and(|s| s.has_screen_marks);
    Blockers { meeting, transfer, shell, whiteboard_screen }
}

/// How long nobody used this device. A locked screen means nobody is at it.
fn idle(app: &AppHandle) -> Duration {
    let activity = app.state::<crate::platform::System>().session_activity.clone();
    if activity.screen_locked() {
        Duration::MAX
    } else {
        Duration::from_secs(activity.idle_seconds())
    }
}

fn auto_enabled(app: &AppHandle) -> bool {
    app.try_state::<crate::Controller>()
        .and_then(|controller| controller.lock().ok().map(|tools| tools.activity.preferences().auto_update))
        .unwrap_or(false)
}

/// Sets or drops the notice of a restart, and tells the panel when it changed.
fn set_notice(app: &AppHandle, at: Option<Instant>) {
    let changed = app.state::<Mutex<Updates>>().lock().is_ok_and(|mut state| {
        let changed = state.restart_at.is_some() != at.is_some();
        state.restart_at = at;
        changed
    });
    if let Some(note) = app.try_state::<crate::update_note::UpdateNote>() {
        note.set_restart(at);
    }
    if changed {
        let _ = app.emit_to("main", "available-update-changed", ());
        // The restart waits again, so the bell no longer says that it comes.
        if at.is_none() {
            crate::inbox::end(app, "notifyAutoUpdate", |_| true);
        }
    }
}

/// One turn of the automatic update: with the setting on and an update found, it waits for what `decide` says, gives
/// a one-minute notice, looks once more, and restarts the app (never the device) through `restart_to_update`. A failed
/// install keeps the bell entry and tries again an hour later.
fn auto_turn(app: &AppHandle, auto: &mut Auto, now: Instant) {
    let elapsed = now.saturating_duration_since(auto.last);
    auto.last = now;
    let (found, installing, notice) = app
        .state::<Mutex<Updates>>()
        .lock()
        .map_or((false, true, None), |state| (state.available.is_some(), state.installing, state.restart_at));
    if !found {
        auto.waited_for_use = Duration::ZERO;
        auto.retry_at = None;
    }
    if !found || installing || !auto_enabled(app) || auto.retry_at.is_some_and(|at| now < at) {
        set_notice(app, None);
        return;
    }
    match decide(blockers(app), idle(app), auto.waited_for_use) {
        Step::WaitBusy => set_notice(app, None),
        Step::WaitInUse => {
            auto.waited_for_use += elapsed;
            set_notice(app, None);
        }
        Step::Restart { forced } => match notice {
            None => {
                set_notice(app, Some(now + NOTICE));
                // The person here is using the device, so the app says first that it restarts in a minute.
                if forced {
                    crate::inbox::record(
                        app,
                        crate::inbox::NewEntry {
                            kind: crate::inbox::Kind::Info,
                            key: "notifyAutoUpdate".into(),
                            params: Default::default(),
                            route: Some("settings".into()),
                            live: false,
                        },
                        crate::inbox::Alert::Yes,
                        crate::inbox::Repeat::Replace,
                    );
                }
            }
            Some(at) if now >= at => {
                set_notice(app, None);
                if async_runtime::block_on(restart_to_update(app.clone())).is_err() {
                    eprintln!("Could not install the update by itself");
                }
                // Still here an hour from now means that it failed, or that a board held the restart.
                auto.retry_at = Some(now + CHECK_INTERVAL);
            }
            Some(_) => {}
        },
    }
}

/// `restart_to_update` for a request. Another device never cuts a meeting short here: the device updates itself once
/// the meeting is done.
pub async fn restart_for(app: AppHandle, remote: bool) -> Result<(), &'static str> {
    if remote && blockers(&app).meeting {
        return Err("updateWaitsForMeeting");
    }
    restart_to_update(app).await
}

/// The channel that the person at this device chose.
fn channel(app: &AppHandle) -> UpdateChannel {
    app.try_state::<crate::Controller>()
        .and_then(|controller| controller.lock().ok().map(|tools| tools.activity.preferences().update_channel))
        .unwrap_or_default()
}

/// The updater of a channel. Each installs only what the configured key signed. On Stable a beta takes the latest
/// stable release even when it is older, so choosing Stable is the way back; `back` says when it is. Data that the
/// beta wrote stays readable: a beta only writes what the last stable release reads (AGENTS.md), and the preferences
/// take a default for a part they cannot read.
fn updater(app: &AppHandle, channel: UpdateChannel, back: &Arc<AtomicBool>) -> tauri_plugin_updater::Result<Updater> {
    // On Windows the installer ends this app itself, so the tools that run are noted then.
    let ending = app.clone();
    let builder = app.updater_builder().timeout(Duration::from_secs(30)).on_before_exit(move || crate::remember_running(&ending));
    match channel {
        UpdateChannel::Stable if running_beta(app) => {
            let back = Arc::clone(back);
            builder
                // The stable endpoint never names a prerelease, so any other version is the latest stable.
                .version_comparator(move |current, remote| {
                    back.store(remote.version < current, Ordering::Relaxed);
                    remote.version != current
                })
                .build()
        }
        UpdateChannel::Stable => builder.build(),
        UpdateChannel::Beta => {
            let endpoint = Url::parse(BETA_ENDPOINT).map_err(|_| tauri_plugin_updater::Error::EmptyEndpoints)?;
            builder.endpoints(vec![endpoint])?.build()
        }
    }
}

/// Whether the running version is a beta (`1.1.0-beta.1`).
fn running_beta(app: &AppHandle) -> bool {
    !app.package_info().version.pre.is_empty()
}

async fn check(app: &AppHandle) -> tauri_plugin_updater::Result<()> {
    let back = Arc::new(AtomicBool::new(false));
    let available = match updater(app, channel(app), &back)?.check().await {
        Ok(available) => available,
        // The newest release has nothing for this kind of device.
        Err(tauri_plugin_updater::Error::TargetNotFound(_) | tauri_plugin_updater::Error::TargetsNotFound(_)) => None,
        Err(error) => return Err(error),
    };
    let back = available.is_some() && back.load(Ordering::Relaxed);

    let state = app.state::<Mutex<Updates>>();
    let changed = if let Ok(mut state) = state.lock() {
        if state.installing {
            return Ok(());
        }
        state.checked = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|time| time.as_secs());
        let changed = state.available.as_ref().map(|update| &update.version)
            != available.as_ref().map(|update| &update.version);
        let found = changed
            .then(|| available.as_ref().map(|update| update.version.clone()))
            .flatten();
        state.available = available;
        state.back = back;
        (changed, found)
    } else {
        (false, None)
    };
    let (changed, found) = changed;
    if changed {
        let _ = app.emit_to("main", "available-update-changed", ());
    }
    // The bell holds one entry for the newest version, and none once no update waits.
    if changed {
        crate::inbox::set_update(app, found.as_deref());
        if let Some(note) = app.try_state::<crate::update_note::UpdateNote>() {
            note.set_version(found);
        }
    }
    Ok(())
}

pub fn has_update(app: &AppHandle) -> bool {
    app.try_state::<Mutex<Updates>>()
        .is_some_and(|state| state.lock().is_ok_and(|state| state.available.is_some()))
}

pub fn get_update_status(app: AppHandle) -> UpdateStatus {
    let state = app.try_state::<Mutex<Updates>>();
    let state = state.as_ref().and_then(|state| state.lock().ok());
    UpdateStatus {
        version: state
            .as_ref()
            .and_then(|state| state.available.as_ref())
            .map(|update| update.version.clone()),
        back: state.as_ref().is_some_and(|state| state.back),
        checked: state.as_ref().and_then(|state| state.checked),
    }
}

pub async fn check_for_update(app: AppHandle) -> Result<UpdateStatus, &'static str> {
    if cfg!(feature = "local-preview") {
        return Err("previewUpdatesDisabled");
    }
    check(&app).await.map_err(|_| "updateCheckFailed")?;
    Ok(get_update_status(app))
}

pub async fn restart_to_update(app: AppHandle) -> Result<(), &'static str> {
    if cfg!(feature = "local-preview") {
        return Err("previewUpdatesDisabled");
    }
    // A newer release can appear after the app found this one. Look again first, so one restart reaches the latest.
    // Without an answer, for example with no network, the update the app already found is installed.
    let _ = check(&app).await;
    let state = app.state::<Mutex<Updates>>();
    let (mut update, back, download) = {
        let mut state = state.lock().map_err(crate::journal::because("updateFailed"))?;
        let update = state.available.as_ref().ok_or("updateChanged")?.clone();
        let download = state.claim(&update.version)?;
        (update, state.back, download)
    };

    update.timeout = Some(Duration::from_secs(5 * 60));
    // The panel shows the download as it goes: one event for each whole percent, and one when it installs.
    let (mut downloaded, mut shown) = (0u64, None);
    let progress = app.clone();
    let finished = app.clone();
    let on_chunk = move |chunk: usize, total: Option<u64>| {
        downloaded += chunk as u64;
        let percent = total.map(|total| downloaded * 100 / total.max(1));
        if shown != Some(percent) {
            shown = Some(percent);
            let _ = progress.emit_to("main", "update-progress", UpdateProgress { downloaded, total, installing: false });
        }
    };
    let on_finish = move || {
        let _ = finished.emit_to("main", "update-progress", UpdateProgress { downloaded: 0, total: None, installing: true });
    };
    if download {
        let installed = match update.download(on_chunk, on_finish).await {
            // The installer ends the app at once there, so the Board saves first. Not saved, it shows why, and the update waits.
            Ok(_) if crate::platform::UPDATE_ENDS_APP && !crate::whiteboard::exit::saved(&app).await => {
                state.lock().map_err(crate::journal::because("updateFailed"))?.installing = false;
                return Ok(());
            }
            // It can wait for a password or for another installation, so it never holds the other work of the app.
            Ok(package) => {
                let (app, update) = (app.clone(), update.clone());
                async_runtime::spawn_blocking(move || {
                    let new = crate::platform::NewVersion { package: &package, signature: &update.signature, back };
                    let own = app.state::<crate::platform::System>().install.install(new);
                    own.unwrap_or_else(|| update.install(&package).map_err(crate::journal::because("updateFailed")))
                })
                .await
                .unwrap_or(Err("updateFailed"))
            }
            Err(_) => Err("updateFailed"),
        };
        let mut state = state.lock().map_err(crate::journal::because("updateFailed"))?;
        // Done either way: a board that cannot be saved holds the restart below, and the next request tries it again.
        state.installing = false;
        installed?;
        state.installed = Some(update.version.clone());
    }

    crate::remember_running(&app);
    // Tauri cannot prevent a restart once requested. Drain Board writes first.
    if !crate::whiteboard::exit::defer(&app, tauri::RESTART_EXIT_CODE) {
        app.request_restart();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);
    const HOUR: Duration = Duration::from_secs(60 * 60);

    #[test]
    fn an_idle_device_with_nothing_running_restarts_after_its_notice() {
        assert_eq!(decide(Blockers::default(), 5 * MINUTE, Duration::ZERO), Step::Restart { forced: false });
        assert_eq!(decide(Blockers::default(), Duration::MAX, Duration::ZERO), Step::Restart { forced: false });
    }

    #[test]
    fn a_restart_that_a_board_held_can_be_asked_again_without_a_second_download() {
        let mut updates = Updates::default();
        assert_eq!(updates.claim("1.0.0"), Ok(true));
        assert_eq!(updates.claim("1.0.0"), Err("updateAlreadyInstalling"));
        updates.installing = false;
        updates.installed = Some("1.0.0".into());
        assert_eq!(updates.claim("1.0.0"), Ok(false));
        assert_eq!(updates.claim("1.0.0"), Ok(false), "a held restart leaves nothing in progress");
        assert_eq!(updates.claim("1.0.1"), Ok(true), "a newer release is downloaded");
    }

    #[test]
    fn someone_at_the_device_holds_it_until_the_cap() {
        let busy_hand = 5 * MINUTE - Duration::from_secs(1);
        assert_eq!(decide(Blockers::default(), busy_hand, Duration::ZERO), Step::WaitInUse);
        assert_eq!(decide(Blockers::default(), Duration::ZERO, 24 * HOUR - Duration::from_secs(1)), Step::WaitInUse);
        assert_eq!(decide(Blockers::default(), Duration::ZERO, 24 * HOUR), Step::Restart { forced: true });
    }

    #[test]
    fn a_meeting_a_transfer_or_a_shell_always_waits_even_past_the_cap() {
        for blockers in [
            Blockers { meeting: true, ..Blockers::default() },
            Blockers { transfer: true, ..Blockers::default() },
            Blockers { shell: true, ..Blockers::default() },
        ] {
            assert_eq!(decide(blockers, Duration::MAX, Duration::ZERO), Step::WaitBusy);
            assert_eq!(decide(blockers, Duration::ZERO, 30 * 24 * HOUR), Step::WaitBusy);
        }
    }
}
