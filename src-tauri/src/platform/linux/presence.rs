//! The Linux adapter of `Presence`: a pointer move of no distance through the RemoteDesktop portal. The desktop asks the
//! person once and remembers it. A session lives only while an input goes, because the desktop marks the screen as
//! controlled for as long as one is open.

use super::{
    portal::{self, Refusal},
    power,
    remote_desktop::{Controls, Permission, Session, REMEMBERED},
    session_activity::idle,
};
use crate::platform::{AwakeHold, Code, InputPermission, KeepAwake, Presence, PresenceSession};
use std::{
    sync::{
        mpsc::{self, RecvTimeoutError, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// How long nobody must have used the device before the input, and between two of them, as on the other systems.
const INTERVAL: Duration = Duration::from_secs(45);

pub fn adapter() -> Arc<dyn Presence> {
    Arc::new(Pointer)
}

struct Pointer;

/// The permission of the desktop to move the pointer.
fn permission() -> Option<Permission> {
    Permission::named("pointer-permission")
}

/// Sends a pointer move of no distance.
fn nudge(permission: &Permission) -> Result<(), Refusal> {
    Session::open(permission, Controls::Pointer, REMEMBERED)?.move_by(0.0, 0.0)
}

/// Whether an input goes now: nobody used the device for a while, and the last one of ours is as old.
fn due(idle: Option<Duration>, last: Option<Instant>, now: Instant) -> bool {
    idle.is_some_and(|idle| idle >= INTERVAL) && last.is_none_or(|last| now.duration_since(last) >= INTERVAL)
}

struct Moving {
    /// Dropping it ends the thread.
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
    hold: Box<dyn AwakeHold>,
}

impl PresenceSession for Moving {
    fn running(&mut self) -> bool {
        self.hold.held() == Ok(true) && self.thread.as_ref().is_some_and(|thread| !thread.is_finished())
    }
}

impl Drop for Moving {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Moves the pointer now and then until it is told to stop, or until the desktop no longer lets it.
fn keep_moving(permission: &Permission, stopped: &mpsc::Receiver<()>) {
    let mut last = None;
    while stopped.recv_timeout(Duration::from_secs(1)) == Err(RecvTimeoutError::Timeout) {
        let now = Instant::now();
        if !due(idle(), last, now) {
            continue;
        }
        last = Some(now);
        if matches!(nudge(permission), Err(Refusal::Person | Refusal::LookOnly)) {
            // The person took the permission back in the settings of the desktop.
            permission.forget();
            return;
        }
    }
}

impl Presence for Pointer {
    fn supported(&self) -> bool {
        true
    }

    fn permission(&self) -> InputPermission {
        match permission() {
            Some(permission) if permission.given() => InputPermission::Granted,
            Some(_) => InputPermission::Required,
            None => InputPermission::Unavailable,
        }
    }

    /// Opens a session once, which is what makes the desktop ask.
    fn request_permission(&self) -> Result<(), Code> {
        const FAILED: Code = "accessibilityRequestFailed";
        match Session::open(&permission().ok_or(FAILED)?, Controls::Pointer, portal::PERSON) {
            Ok(_) | Err(Refusal::Person | Refusal::LookOnly) => Ok(()),
            Err(Refusal::Portal) => Err(FAILED),
        }
    }

    fn start(&self, awake: &KeepAwake) -> Result<Box<dyn PresenceSession>, Code> {
        if self.permission() != InputPermission::Granted {
            return Err("permissionRequired");
        }
        if idle().is_none() {
            return Err("idleMonitorUnavailable");
        }
        let permission = permission().ok_or("workerUnavailable")?;
        let hold = power::adapter().hold(awake, None).map_err(|_| "workerUnavailable")?;
        let (stop, stopped) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("presence".into())
            .spawn(move || keep_moving(&permission, &stopped))
            .map_err(|_| "workerUnavailable")?;
        Ok(Box::new(Moving { stop: Some(stop), thread: Some(thread), hold }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_input_goes_only_when_nobody_used_the_device_for_a_while() {
        let now = Instant::now();
        let (short, long) = (Some(INTERVAL - Duration::from_secs(1)), Some(INTERVAL));
        assert!(due(long, None, now));
        assert!(!due(short, None, now));
        assert!(!due(None, None, now));
        assert!(!due(long, Some(now), now));
        assert!(due(long, Some(now), now + INTERVAL));
    }

    /// Needs a desktop where the person allowed the app: `cargo test a_move_of_nothing -- --ignored`.
    #[test]
    #[ignore = "needs a desktop session, and the person to allow it once"]
    fn a_move_of_nothing_counts_as_the_person() {
        if Pointer.permission() != InputPermission::Granted {
            Pointer.request_permission().unwrap();
        }
        thread::sleep(Duration::from_secs(3));
        let before = idle().unwrap();
        nudge(&permission().unwrap()).unwrap();
        assert!(idle().unwrap() < before, "{before:?} {:?}", idle());
    }
}
