//! The pointer and the keys of a screen that the desktop made for a session (libei). The portal has no other way for one: it
//! takes a point only inside the size that a screen had before the session, and this one had none.

use super::posted;
use reis::{
    ei,
    event::{Connection, Device, DeviceCapability, EiEvent, Region},
};
use std::{
    os::{fd::OwnedFd, unix::net::UnixStream},
    sync::{mpsc::sync_channel, Arc, Condvar, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

type Failed = Box<dyn std::error::Error + Send + Sync>;

/// How long the desktop has to give the first pointer.
const FIRST: Duration = Duration::from_secs(3);

/// The devices that the desktop lets this program play now. It takes them back and gives new ones when a screen changes.
#[derive(Default)]
struct Devices {
    list: Mutex<Vec<Device>>,
    changed: Condvar,
}

impl Devices {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Device>> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Input {
    connection: Connection,
    devices: Arc<Devices>,
    /// The size of the screen, which is the one of its area among the ones of a pointer.
    size: (u32, u32),
    start: Instant,
}

/// The area of the screen with this size.
fn area(device: &Device, size: (u32, u32)) -> Option<&Region> {
    device.regions().iter().find(|region| (region.width, region.height) == size)
}

impl Input {
    /// Plays the devices of the session behind `remote`, whose screen has this size.
    pub fn open(remote: OwnedFd, size: (u32, u32)) -> Result<Self, Failed> {
        let context = ei::Context::new(UnixStream::from(remote))?;
        let devices = Arc::new(Devices::default());
        let (known, met) = sync_channel(1);
        let kept = devices.clone();
        thread::Builder::new().name("input".into()).spawn(move || {
            let devices = kept;
            let (connection, events) = match context.handshake_blocking("Lazy Worker", ei::handshake::ContextType::Sender) {
                Ok(met) => met,
                Err(error) => return drop(known.send(Err(error.to_string()))),
            };
            let _ = known.send(Ok(connection.clone()));
            let mut sequence = 0;
            for event in events {
                match event {
                    Ok(EiEvent::SeatAdded(added)) => {
                        added.seat.bind_capabilities(DeviceCapability::PointerAbsolute | DeviceCapability::Button | DeviceCapability::Scroll | DeviceCapability::Keyboard);
                    }
                    Ok(EiEvent::DeviceResumed(resumed)) => {
                        sequence += 1;
                        resumed.device.device().start_emulating(resumed.serial, sequence);
                        devices.list().push(resumed.device);
                    }
                    Ok(EiEvent::DevicePaused(paused)) => devices.list().retain(|device| *device != paused.device),
                    Ok(EiEvent::DeviceRemoved(removed)) => devices.list().retain(|device| *device != removed.device),
                    Ok(EiEvent::Disconnected(_)) => break,
                    Ok(_) => {}
                    Err(error) => {
                        eprintln!("lazy-worker: the desktop takes no input: {error}");
                        break;
                    }
                }
                let _ = connection.flush();
                devices.changed.notify_all();
            }
            devices.list().clear();
        })?;
        let input = Self { connection: met.recv_timeout(FIRST)??, devices, size, start: Instant::now() };
        let ready = |list: &mut Vec<Device>| !list.iter().any(|device| input.points(device));
        let (first, late) = input.devices.changed.wait_timeout_while(input.devices.list(), FIRST, ready).unwrap_or_else(PoisonError::into_inner);
        drop(first);
        if late.timed_out() {
            return Err("the desktop gives no pointer for the screen".into());
        }
        Ok(input)
    }

    fn points(&self, device: &Device) -> bool {
        device.has_capability(DeviceCapability::PointerAbsolute) && area(device, self.size).is_some()
    }

    /// Does one thing with the first device that can, which every program of ours then knows as ours.
    fn play(&self, act: impl Fn(&Device) -> Option<()>) {
        posted::mark();
        if let Some(device) = self.devices.list().iter().find(|device| act(device).is_some()) {
            device.device().frame(self.connection.serial(), u64::try_from(self.start.elapsed().as_micros()).unwrap_or(u64::MAX));
        }
        let _ = self.connection.flush();
    }

    /// Moves the pointer to a point of the screen.
    pub fn move_to(&self, x: f64, y: f64) {
        self.play(|device| {
            let area = area(device, self.size)?;
            device.interface::<ei::PointerAbsolute>()?.motion_absolute((f64::from(area.x) + x) as f32, (f64::from(area.y) + y) as f32);
            Some(())
        });
    }

    /// A button by its number in Linux.
    pub fn button(&self, button: u32, down: bool) {
        self.play(|device| {
            let state = if down { ei::button::ButtonState::Press } else { ei::button::ButtonState::Released };
            device.interface::<ei::Button>()?.button(button, state);
            Some(())
        });
    }

    /// Scrolls by a distance, as a trackpad does. One step of a wheel is ten.
    pub fn scroll(&self, x: f64, y: f64) {
        self.play(|device| {
            device.interface::<ei::Scroll>()?.scroll(x as f32, y as f32);
            Some(())
        });
    }

    /// A key by its place on the keyboard: its number in Linux.
    pub fn key(&self, key: u32, down: bool) {
        self.play(|device| {
            let state = if down { ei::keyboard::KeyState::Press } else { ei::keyboard::KeyState::Released };
            device.interface::<ei::Keyboard>()?.key(key, state);
            Some(())
        });
    }
}
