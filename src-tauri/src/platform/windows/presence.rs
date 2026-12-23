//! The Windows adapter of `Presence`: a pointer input that moves nothing, which Windows counts as one of the person. It
//! needs no permission.

use super::{power, session_activity::idle};
use crate::platform::{AwakeHold, Code, InputPermission, KeepAwake, Presence, PresenceSession};
use std::{
    sync::{
        mpsc::{self, RecvTimeoutError, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_MOUSE, MOUSEEVENTF_MOVE, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};

/// How long nobody must have used the device before the input, and between two of them. The macOS helper waits as long
/// (`native/IdleGate.swift`).
const INTERVAL: Duration = Duration::from_secs(45);

pub fn adapter() -> Arc<dyn Presence> {
    Arc::new(Pointer)
}

struct Pointer;

/// Whether an input goes now: nobody used the device for a while, and the last one of ours is as old.
fn due(idle: Option<Duration>, last: Option<Instant>, now: Instant) -> bool {
    idle.is_some_and(|idle| idle >= INTERVAL) && last.is_none_or(|last| now.duration_since(last) >= INTERVAL)
}

fn button_down() -> bool {
    // SAFETY: the call takes one plain value. The sign bit says that the key is down.
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].into_iter().any(|key| unsafe { GetAsyncKeyState(key.into()) } < 0)
}

/// Sends a pointer move of no distance. Windows refuses it while the screen is locked, and then nothing is to be done.
fn nudge() -> bool {
    // SAFETY: the struct is plain data, so all zeros is a valid value: a move of nothing.
    let mut input: INPUT = unsafe { std::mem::zeroed() };
    input.r#type = INPUT_MOUSE;
    input.Anonymous.mi.dwFlags = MOUSEEVENTF_MOVE;
    // SAFETY: one valid struct of the size that the call is told.
    unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) == 1 }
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

impl Presence for Pointer {
    fn supported(&self) -> bool {
        true
    }

    fn permission(&self) -> InputPermission {
        InputPermission::Granted
    }

    fn request_permission(&self) -> Result<(), Code> {
        Ok(())
    }

    fn start(&self, awake: &KeepAwake) -> Result<Box<dyn PresenceSession>, Code> {
        if idle().is_none() {
            return Err("idleMonitorUnavailable");
        }
        let hold = power::adapter().hold(awake, None).map_err(|_| "workerUnavailable")?;
        let (stop, stopped) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("presence".into())
            .spawn(move || {
                let mut last = None;
                while stopped.recv_timeout(Duration::from_secs(1)) == Err(RecvTimeoutError::Timeout) {
                    let now = Instant::now();
                    if due(idle(), last, now) && !button_down() && nudge() {
                        last = Some(now);
                    }
                }
            })
            .map_err(|_| "workerUnavailable")?;
        Ok(Box::new(Session { stop: Some(stop), thread: Some(thread), hold }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_input_goes_only_after_a_while_without_one() {
        let now = Instant::now() + INTERVAL * 4;
        assert!(!due(Some(INTERVAL - Duration::from_secs(1)), None, now));
        assert!(!due(None, None, now));
        assert!(due(Some(INTERVAL), None, now));
        assert!(!due(Some(INTERVAL), Some(now - Duration::from_secs(1)), now));
        assert!(due(Some(INTERVAL), Some(now - INTERVAL), now));
    }

    #[test]
    fn a_session_runs_until_it_is_dropped() {
        let mut session = Pointer.start(&KeepAwake { system_idle: true, ..KeepAwake::default() }).unwrap();
        assert!(session.running());
    }

    /// Needs the desktop of the person, which a test over SSH does not have: `cargo test the_pointer_input -- --ignored`.
    #[test]
    #[ignore]
    fn the_pointer_input_counts_as_one_of_the_person() {
        thread::sleep(Duration::from_secs(3));
        let before = idle().unwrap();
        assert!(before >= Duration::from_secs(2), "someone uses this device: {before:?}");
        assert!(nudge());
        thread::sleep(Duration::from_millis(100));
        assert!(idle().unwrap() < before);
    }
}
