use std::{
    sync::Mutex,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

use tauri::{async_runtime, AppHandle, Emitter, Manager, Url};
use tauri_plugin_updater::{Update, Updater, UpdaterExt};

use crate::preferences::UpdateChannel;

/// The manifest of the beta channel: the newest of the betas and the stable releases. The release command keeps it in
/// the release `channel-beta`, which holds nothing else. The stable channel reads the configured endpoint, the latest
/// release, which GitHub never sets to a prerelease.
const BETA_ENDPOINT: &str = "https://github.com/rendis/lazy-worker/releases/download/channel-beta/latest.json";

const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
// A failed check, such as one made while offline, is repeated sooner.
const RETRY_INTERVAL: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
struct Updates {
    available: Option<Update>,
    installing: bool,
    /// Seconds since the Unix epoch of the last check that got an answer.
    checked: Option<u64>,
}

#[derive(Serialize)]
pub struct UpdateStatus {
    version: Option<String>,
    checked: Option<u64>,
}

pub fn start(app: &AppHandle) {
    app.manage(Mutex::new(Updates::default()));
    let configured = app.config().plugins.0.get("updater").is_some_and(|config| {
        config["endpoints"]
            .as_array()
            .is_some_and(|urls| !urls.is_empty())
            && config["pubkey"]
                .as_str()
                .is_some_and(|key| !key.trim().is_empty())
    });
    if !configured {
        return;
    }

    let app = app.clone();
    thread::spawn(move || loop {
        let checked = async_runtime::block_on(check(&app)).is_ok();
        if !checked {
            eprintln!("Could not check for an update");
        }
        thread::sleep(if checked { CHECK_INTERVAL } else { RETRY_INTERVAL });
    });
}

/// The channel that the person at this device chose.
fn channel(app: &AppHandle) -> UpdateChannel {
    app.try_state::<crate::Controller>()
        .and_then(|controller| controller.lock().ok().map(|tools| tools.activity.preferences().update_channel))
        .unwrap_or_default()
}

/// The updater of a channel. Each installs only what the configured key signed.
fn updater(app: &AppHandle, channel: UpdateChannel) -> tauri_plugin_updater::Result<Updater> {
    let builder = app.updater_builder().timeout(Duration::from_secs(30));
    match channel {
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
    let available = updater(app, channel(app))?.check().await?;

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
        checked: state.as_ref().and_then(|state| state.checked),
    }
}

pub async fn check_for_update(app: AppHandle) -> Result<UpdateStatus, &'static str> {
    check(&app).await.map_err(|_| "updateCheckFailed")?;
    Ok(get_update_status(app))
}

pub async fn restart_to_update(app: AppHandle) -> Result<(), &'static str> {
    // A newer release can appear after the app found this one. Look again first, so one restart reaches the latest.
    // Without an answer, for example with no network, the update the app already found is installed.
    let _ = check(&app).await;
    let state = app.state::<Mutex<Updates>>();
    let mut update = {
        let mut state = state.lock().map_err(|_| "updateFailed")?;
        if state.installing {
            return Err("updateFailed");
        }
        let update = state.available.as_ref().ok_or("updateChanged")?.clone();
        state.installing = true;
        update
    };

    update.timeout = Some(Duration::from_secs(5 * 60));
    if update.download_and_install(|_, _| {}, || {}).await.is_err() {
        state.lock().map_err(|_| "updateFailed")?.installing = false;
        return Err("updateFailed");
    }

    crate::remember_running(&app);
    app.request_restart();
    Ok(())
}

/// Installs the newest stable release over the beta that runs, then restarts. The caller has set the channel to
/// Stable first, so the beta never comes back by itself. Data that the beta wrote stays readable: a beta only writes what
/// the last stable release reads (AGENTS.md), and the preferences take a default for a part they cannot read.
pub async fn return_to_stable(app: AppHandle) -> Result<(), &'static str> {
    if !running_beta(&app) {
        return Err("updateNotBeta");
    }
    let state = app.state::<Mutex<Updates>>();
    {
        let mut state = state.lock().map_err(|_| "updateFailed")?;
        if state.installing {
            return Err("updateFailed");
        }
        state.installing = true;
    }
    let found = async {
        app.updater_builder()
            .timeout(Duration::from_secs(30))
            // The stable release is older than the beta it replaces, so any other version counts.
            .version_comparator(|current, remote| remote.version != current)
            .build()
            .map_err(|_| "updateCheckFailed")?
            .check()
            .await
            .map_err(|_| "updateCheckFailed")?
            .ok_or("updateNoStable")
    }
    .await;
    let installed = match found {
        Ok(mut update) => {
            update.timeout = Some(Duration::from_secs(5 * 60));
            update.download_and_install(|_, _| {}, || {}).await.map_err(|_| "updateFailed")
        }
        Err(code) => Err(code),
    };
    if let Err(code) = installed {
        if let Ok(mut state) = state.lock() {
            state.installing = false;
        }
        return Err(code);
    }
    crate::remember_running(&app);
    app.request_restart();
    Ok(())
}
