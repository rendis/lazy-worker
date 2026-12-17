//! What a device that controls this one reads about the update here, in `GetSession.update`: the version found, and
//! the seconds left of the one-minute notice before this device restarts by itself to install it. The updater
//! (`updates.rs`) writes it where it runs; dispatch reads it on every platform, so a device without an updater answers
//! with nothing.

use std::{sync::Mutex, time::Instant};

#[derive(Default)]
pub struct UpdateNote(Mutex<(Option<String>, Option<Instant>)>);

impl UpdateNote {
    pub fn set_version(&self, version: Option<String>) {
        if let Ok(mut note) = self.0.lock() {
            note.0 = version;
        }
    }

    pub fn set_restart(&self, at: Option<Instant>) {
        if let Ok(mut note) = self.0.lock() {
            note.1 = at;
        }
    }

    pub fn value(&self) -> serde_json::Value {
        let (version, at) = self.0.lock().map(|note| note.clone()).unwrap_or_default();
        let restart_in = at.map(|at| at.saturating_duration_since(Instant::now()).as_secs());
        serde_json::json!({ "version": version, "restartIn": restart_in })
    }
}
