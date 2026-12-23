//! The Linux adapter of `Presence`: a pointer move of no distance through the RemoteDesktop portal. The desktop asks the
//! person once and remembers it. A session lives only while an input goes, because the desktop marks the screen as
//! controlled for as long as one is open.

use super::{
    portal::{self, Refusal},
    power,
    session_activity::idle,
    IDENTIFIER,
};
use crate::platform::{open_private, unix::files, AwakeHold, Code, InputPermission, KeepAwake, Presence, PresenceSession};
use gtk::glib::{variant::ObjectPath, ToVariant, Variant, VariantDict};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        mpsc::{self, RecvTimeoutError, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// How long nobody must have used the device before the input, and between two of them, as on the other systems.
const INTERVAL: Duration = Duration::from_secs(45);
/// How long the desktop has to open a session that the person already allowed. A longer wait is a question to them.
const REMEMBERED: Duration = Duration::from_secs(5);
const REMOTE_DESKTOP: &str = "org.freedesktop.portal.RemoteDesktop";
const POINTER: u32 = 2;
const UNTIL_REVOKED: u32 = 2;

pub fn adapter() -> Arc<dyn Presence> {
    Arc::new(Pointer)
}

struct Pointer;

/// The word that opens a session again without a question. The desktop gives a new one each time.
struct Remembered(PathBuf);

impl Remembered {
    fn here() -> Option<Self> {
        Some(Self(files::config_root()?.join(IDENTIFIER).join("pointer-permission")))
    }

    fn word(&self) -> Option<String> {
        fs::read_to_string(&self.0).ok().filter(|word| !word.is_empty())
    }

    fn keep(&self, word: Option<String>) {
        let _ = fs::remove_file(&self.0);
        if let Some(word) = word {
            let _ = open_private(&self.0, true).and_then(|mut file| file.write_all(word.as_bytes()));
        }
    }
}

fn open_session(remembered: &Remembered, wait: Duration) -> Result<String, Refusal> {
    let session = portal::session(REMOTE_DESKTOP)?;
    let path = ObjectPath::try_from(session.clone()).map_err(|_| Refusal::Portal)?.to_variant();
    let started = (|| {
        let options = VariantDict::new(None);
        options.insert("types", POINTER);
        options.insert("persist_mode", UNTIL_REVOKED);
        if let Some(word) = remembered.word() {
            options.insert("restore_token", word);
        }
        let with = |options| Variant::tuple_from_iter([path.clone(), options]);
        portal::request(REMOTE_DESKTOP, "SelectDevices", options, with, REMEMBERED)?;
        let start = |options| Variant::tuple_from_iter([path.clone(), "".to_variant(), options]);
        portal::request(REMOTE_DESKTOP, "Start", VariantDict::new(None), start, wait)
    })();
    match started {
        Ok(answer) => {
            remembered.keep(answer.lookup("restore_token").ok().flatten());
            Ok(session)
        }
        Err(refusal) => {
            close(&session);
            Err(refusal)
        }
    }
}

fn close(session: &str) {
    if let Ok(bus) = portal::bus() {
        portal::close(&bus, "Session", session);
    }
}

/// Sends a pointer move of no distance.
fn nudge(remembered: &Remembered) -> Result<(), Refusal> {
    let session = open_session(remembered, REMEMBERED)?;
    let path = ObjectPath::try_from(session.clone()).map_err(|_| Refusal::Portal)?.to_variant();
    let arguments = Variant::tuple_from_iter([path, VariantDict::new(None).end(), 0f64.to_variant(), 0f64.to_variant()]);
    let sent = portal::interface(REMOTE_DESKTOP).call(&portal::bus()?, "NotifyPointerMotion", Some(&arguments), "()");
    close(&session);
    sent.map(|_| ()).map_err(Into::into)
}

/// Whether an input goes now: nobody used the device for a while, and the last one of ours is as old.
fn due(idle: Option<Duration>, last: Option<Instant>, now: Instant) -> bool {
    idle.is_some_and(|idle| idle >= INTERVAL) && last.is_none_or(|last| now.duration_since(last) >= INTERVAL)
}

struct Session {
    /// Dropping it ends the thread.
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
    hold: Box<dyn AwakeHold>,
}

impl PresenceSession for Session {
    fn running(&mut self) -> bool {
        self.hold.held() == Ok(true) && self.thread.as_ref().is_some_and(|thread| !thread.is_finished())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Moves the pointer now and then until it is told to stop, or until the desktop no longer lets it.
fn keep_moving(remembered: &Remembered, stopped: &mpsc::Receiver<()>) {
    let mut last = None;
    while stopped.recv_timeout(Duration::from_secs(1)) == Err(RecvTimeoutError::Timeout) {
        let now = Instant::now();
        if !due(idle(), last, now) {
            continue;
        }
        last = Some(now);
        if nudge(remembered) == Err(Refusal::Person) {
            // The person took the permission back in the settings of the desktop.
            remembered.keep(None);
            return;
        }
    }
}

impl Presence for Pointer {
    fn supported(&self) -> bool {
        true
    }

    fn permission(&self) -> InputPermission {
        match Remembered::here() {
            Some(remembered) if remembered.word().is_some() => InputPermission::Granted,
            Some(_) => InputPermission::Required,
            None => InputPermission::Unavailable,
        }
    }

    /// Opens a session once, which is what makes the desktop ask.
    fn request_permission(&self) -> Result<(), Code> {
        const FAILED: Code = "accessibilityRequestFailed";
        let remembered = Remembered::here().ok_or(FAILED)?;
        match open_session(&remembered, portal::PERSON) {
            Ok(session) => {
                close(&session);
                Ok(())
            }
            Err(Refusal::Person) => Ok(()),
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
        let remembered = Remembered::here().ok_or("workerUnavailable")?;
        let hold = power::adapter().hold(awake, None).map_err(|_| "workerUnavailable")?;
        let (stop, stopped) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("presence".into())
            .spawn(move || keep_moving(&remembered, &stopped))
            .map_err(|_| "workerUnavailable")?;
        Ok(Box::new(Session { stop: Some(stop), thread: Some(thread), hold }))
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
        nudge(&Remembered::here().unwrap()).unwrap();
        assert!(idle().unwrap() < before, "{before:?} {:?}", idle());
    }
}
