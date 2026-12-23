//! The Linux adapter of `Power`: the Inhibit portal keeps the device and its screen awake, and the login manager
//! (logind) leaves the lid alone. Both forget the app when it ends.
//!
//! The portal has no request that lasts only on the charger, so such a hold follows the charger on each `held`.

use super::{bus, portal};
use crate::platform::{AwakeHold, Code, KeepAwake, Power};
use gtk::{
    gio::{prelude::*, Cancellable, DBusCallFlags, DBusConnection, UnixFDList},
    glib::{ToVariant, Variant, VariantDict},
};
use std::{
    os::fd::{FromRawFd, OwnedFd},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const FAILED: Code = "caffeinateStartFailed";
const INHIBIT: &str = "org.freedesktop.portal.Inhibit";
/// The flags of the portal.
const SUSPEND: u32 = 4;
const IDLE: u32 = 8;

pub fn adapter() -> Arc<dyn Power> {
    static LID: Mutex<Option<OwnedFd>> = Mutex::new(None);
    Arc::new(Inhibitors { lid: &LID })
}

struct Inhibitors {
    /// What keeps the lid from suspending the device. One for the whole app.
    lid: &'static Mutex<Option<OwnedFd>>,
}

/// The flags that `how` asks for now. A screen that stays on keeps the device awake with it.
fn wanted(how: &KeepAwake, on_charger: impl FnOnce() -> bool) -> u32 {
    let screen = if how.display { IDLE } else { 0 };
    let device = how.system_idle || how.display || (how.system_on_charger && on_charger());
    screen | if device { SUSPEND } else { 0 }
}

/// A request that the portal holds until it is closed.
struct Inhibitor {
    bus: DBusConnection,
    path: String,
    /// The portal that holds it. Another one knows nothing of it.
    portal: String,
}

/// The program that is the portal now.
fn portal_now(bus: &DBusConnection) -> Option<String> {
    let names = bus::Object { service: "org.freedesktop.DBus", path: "/org/freedesktop/DBus", interface: "org.freedesktop.DBus" };
    names.call(bus, "GetNameOwner", Some(&(portal::SERVICE,).to_variant()), "(s)").ok()?.child_value(0).get()
}

impl Inhibitor {
    fn new(flags: u32) -> Option<Self> {
        let bus = portal::bus().ok()?;
        let options = VariantDict::new(None);
        options.insert("reason", "Lazy Worker keeps this device awake");
        let arguments = Variant::tuple_from_iter(["".to_variant(), flags.to_variant(), options.end()]);
        let answer = portal::interface(INHIBIT).call(&bus, "Inhibit", Some(&arguments), "(o)").ok()?;
        let path = answer.child_value(0).str()?.to_owned();
        let portal = portal_now(&bus)?;
        Some(Self { bus, path, portal })
    }

    fn lives(&self) -> bool {
        portal_now(&self.bus).is_some_and(|portal| portal == self.portal)
    }
}

impl Drop for Inhibitor {
    fn drop(&mut self) {
        portal::close(&self.bus, "Request", &self.path);
    }
}

struct Hold {
    how: KeepAwake,
    until: Option<Instant>,
    flags: u32,
    inhibitor: Option<Inhibitor>,
}

impl Hold {
    /// Asks for what is needed now, and only then lets go of what it had.
    fn follow(&mut self) -> Result<(), Code> {
        // A reading that failed says nothing about the charger, so what is held now stands.
        let flags = wanted(&self.how, || on_charger().unwrap_or(self.flags & SUSPEND != 0));
        if flags != self.flags {
            self.inhibitor = if flags == 0 { None } else { Some(Inhibitor::new(flags).ok_or(FAILED)?) };
            self.flags = flags;
        }
        Ok(())
    }
}

impl AwakeHold for Hold {
    fn held(&mut self) -> Result<bool, Code> {
        if self.until.is_some_and(|until| Instant::now() >= until) {
            return Ok(false);
        }
        if self.inhibitor.as_ref().is_some_and(|inhibitor| !inhibitor.lives()) {
            return Err("caffeinateExited");
        }
        self.follow().map_err(|_| "caffeinateExited")?;
        Ok(true)
    }
}

fn on_charger() -> Option<bool> {
    let power = bus::Object { service: "org.freedesktop.UPower", path: "/org/freedesktop/UPower", interface: "org.freedesktop.UPower" };
    let on_battery: bool = power.property(&bus::system().ok()?, "OnBattery").ok()?.get()?;
    Some(!on_battery)
}

/// Asks logind to leave the lid alone while the answer is open.
fn hold_lid() -> Option<OwnedFd> {
    let arguments = ("handle-lid-switch", "Lazy Worker", "Keeps this device awake with its lid closed", "block").to_variant();
    let (answer, files) = bus::system()
        .ok()?
        .call_with_unix_fd_list_sync(
            Some(bus::LOGIN.service),
            bus::LOGIN.path,
            bus::LOGIN.interface,
            "Inhibit",
            Some(&arguments),
            None,
            DBusCallFlags::NONE,
            bus::SOON.as_millis() as i32,
            UnixFDList::NONE,
            Cancellable::NONE,
        )
        .ok()?;
    let index = answer.child_value(0).get::<gtk::glib::variant::Handle>()?.0;
    // SAFETY: the list gives a copy of its descriptor that is ours alone.
    files.get(index).ok().map(|file| unsafe { OwnedFd::from_raw_fd(file) })
}

impl Power for Inhibitors {
    fn supports(&self) -> KeepAwake {
        KeepAwake { system_idle: true, display: true, system_on_charger: true, ..KeepAwake::default() }
    }

    fn hold(&self, how: &KeepAwake, seconds: Option<u32>) -> Result<Box<dyn AwakeHold>, Code> {
        let until = seconds.map(|seconds| Instant::now() + Duration::from_secs(seconds.into()));
        let mut hold = Hold { how: *how, until, flags: 0, inhibitor: None };
        hold.follow()?;
        Ok(Box::new(hold))
    }

    fn on_charger(&self) -> Option<bool> {
        on_charger()
    }

    fn supports_lid(&self) -> bool {
        true
    }

    fn lid_sleep_disabled(&self) -> bool {
        self.lid.lock().is_ok_and(|lid| lid.is_some())
    }

    fn set_lid_sleep_disabled(&self, disabled: bool) -> Result<(), Code> {
        let mut lid = self.lid.lock().map_err(|_| "lidChangeFailed")?;
        if !disabled {
            *lid = None;
        } else if lid.is_none() {
            *lid = Some(hold_lid().ok_or("lidChangeFailed")?);
        }
        Ok(())
    }

    /// The desktop session of the person may do it, with no question.
    fn lid_authorized(&self) -> bool {
        true
    }

    fn authorize_lid(&self) -> Result<(), Code> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hold_asks_for_no_more_than_it_needs() {
        let how = |system_idle, display, system_on_charger| KeepAwake { system_idle, display, system_on_charger, ..KeepAwake::default() };
        assert_eq!(wanted(&how(true, false, false), || unreachable!()), SUSPEND);
        assert_eq!(wanted(&how(false, true, false), || unreachable!()), SUSPEND | IDLE);
        assert_eq!(wanted(&how(false, false, true), || true), SUSPEND);
        assert_eq!(wanted(&how(false, false, true), || false), 0);
    }

    /// Needs the desktop of a person: `cargo test the_desktop_and_the_lid -- --ignored`.
    #[test]
    #[ignore = "needs a desktop session"]
    fn the_desktop_and_the_lid_are_held_and_let_go() {
        let session = bus::Object { service: "org.gnome.SessionManager", path: "/org/gnome/SessionManager", interface: "org.gnome.SessionManager" };
        let held = |flag: u32| {
            let answer = session.call(&bus::session().unwrap(), "IsInhibited", Some(&(flag,).to_variant()), "(b)").unwrap();
            answer.child_value(0).get::<bool>().unwrap()
        };
        let power = adapter();
        let mut hold = power.hold(&KeepAwake { display: true, ..KeepAwake::default() }, None).unwrap();
        assert_eq!(hold.held(), Ok(true));
        // The portal answers before the desktop has it.
        let wait_for = |state: (bool, bool)| {
            let until = Instant::now() + crate::test_support::WAIT_BOUND;
            while (held(SUSPEND), held(IDLE)) != state {
                assert!(Instant::now() < until, "{state:?}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        wait_for((true, true));
        drop(hold);
        wait_for((false, false));
        power.set_lid_sleep_disabled(true).unwrap();
        assert!(power.lid_sleep_disabled());
        let inhibitors = || format!("{:?}", bus::LOGIN.call(&bus::system().unwrap(), "ListInhibitors", None, "(a(ssssuu))").unwrap());
        assert!(inhibitors().contains("Lazy Worker"));
        power.set_lid_sleep_disabled(false).unwrap();
        assert!(!inhibitors().contains("Lazy Worker"));
    }
}
