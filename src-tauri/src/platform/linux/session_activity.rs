//! The Linux adapter of `SessionActivity`: the desktop counts the time without input, and the login manager knows
//! whether the screen is locked.

use super::bus;
use crate::platform::SessionActivity;
use std::{sync::Arc, time::Duration};

/// GNOME.
const MUTTER: bus::Object = bus::Object {
    service: "org.gnome.Mutter.IdleMonitor",
    path: "/org/gnome/Mutter/IdleMonitor/Core",
    interface: "org.gnome.Mutter.IdleMonitor",
};
/// KDE and the other desktops that answer it.
const SCREEN_SAVER: bus::Object = bus::Object {
    service: "org.freedesktop.ScreenSaver",
    path: "/org/freedesktop/ScreenSaver",
    interface: "org.freedesktop.ScreenSaver",
};
/// The desktop session of the person who asks.
const SESSION: bus::Object =
    bus::Object { path: "/org/freedesktop/login1/session/auto", interface: "org.freedesktop.login1.Session", ..bus::LOGIN };

pub fn adapter() -> Arc<dyn SessionActivity> {
    Arc::new(Session)
}

struct Session;

/// How long ago the last input of this session came.
pub fn idle() -> Option<Duration> {
    let bus = bus::session().ok()?;
    if let Ok(answer) = MUTTER.call(&bus, "GetIdletime", None, "(t)") {
        return answer.child_value(0).get().map(Duration::from_millis);
    }
    let answer = SCREEN_SAVER.call(&bus, "GetSessionIdleTime", None, "(u)").ok()?;
    answer.child_value(0).get::<u32>().map(|seconds| Duration::from_secs(seconds.into()))
}

impl SessionActivity for Session {
    fn screen_locked(&self) -> bool {
        bus::system().ok().and_then(|bus| SESSION.property(&bus, "LockedHint").ok()?.get()).unwrap_or(false)
    }

    fn idle_seconds(&self) -> u64 {
        idle().map_or(0, |idle| idle.as_secs())
    }
}
