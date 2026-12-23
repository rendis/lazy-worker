//! The Linux adapter of `UserVerification`: polkit asks for the password of this account, or for a fingerprint when the
//! person set one up. The words of the question come from the policy of the package, since polkit takes the ones of a
//! program only from an administrator.

use super::bus::{self, Object};
use crate::platform::{Code, UserVerification, VERIFY_DENIED, VERIFY_UNAVAILABLE};
use gtk::{
    gio::{self, DBusCallFlags},
    glib::{ToVariant, VariantTy},
};
use std::{
    collections::HashMap,
    sync::{Arc, Once, OnceLock},
    thread,
};

const ACTION: &str = "com.rendis.lazyworker.open-meetings";
const POLKIT: Object = Object {
    service: "org.freedesktop.PolicyKit1",
    path: "/org/freedesktop/PolicyKit1/Authority",
    interface: "org.freedesktop.PolicyKit1.Authority",
};
const FINGERPRINT: Object = Object {
    service: "net.reactivated.Fprint",
    path: "/net/reactivated/Fprint/Manager",
    interface: "net.reactivated.Fprint.Manager",
};
/// `AllowUserInteraction`: polkit may ask the person.
const ASK: u32 = 1;

pub fn adapter() -> Arc<dyn UserVerification> {
    Arc::new(Polkit)
}

struct Polkit;

impl UserVerification for Polkit {
    fn verify(&self, _: &str) -> Result<(), Code> {
        let bus = bus::system().map_err(|_| VERIFY_UNAVAILABLE)?;
        // The connection stands for this process, so no other one can take its place.
        let own = bus.unique_name().ok_or(VERIFY_UNAVAILABLE)?;
        let subject = ("system-bus-name", HashMap::from([("name", own.as_str().to_variant())]));
        let question = (subject, ACTION, HashMap::<String, String>::new(), ASK, "").to_variant();
        // No limit of time: the person types.
        let answer = bus.call_sync(
            Some(POLKIT.service),
            POLKIT.path,
            POLKIT.interface,
            "CheckAuthorization",
            Some(&question),
            Some(VariantTy::new("((bba{ss}))").expect("a fixed type")),
            DBusCallFlags::NONE,
            i32::MAX,
            gio::Cancellable::NONE,
        );
        match answer {
            Ok(answer) if answer.child_value(0).child_value(0).get::<bool>() == Some(true) => Ok(()),
            Ok(_) => Err(VERIFY_DENIED),
            // Without a policy (a copy that no package installed) or without polkit nobody can ask.
            Err(_) => Err(VERIFY_UNAVAILABLE),
        }
    }

    /// The service of fingerprints may have to start first, so the first answer is no and a thread looks.
    fn biometrics(&self) -> bool {
        static ENROLLED: OnceLock<bool> = OnceLock::new();
        static LOOK: Once = Once::new();
        LOOK.call_once(|| {
            thread::spawn(|| ENROLLED.set(enrolled().unwrap_or(false)));
        });
        ENROLLED.get().copied().unwrap_or(false)
    }
}

/// Whether this account has a finger enrolled in the reader of the device.
fn enrolled() -> Option<bool> {
    let bus = bus::system().ok()?;
    let reader = FINGERPRINT.call(&bus, "GetDefaultDevice", None, "(o)").ok()?.child_value(0);
    let reader = Object { path: reader.str()?, interface: "net.reactivated.Fprint.Device", ..FINGERPRINT };
    let fingers = reader.call(&bus, "ListEnrolledFingers", Some(&("",).to_variant()), "(as)").ok()?;
    Some(fingers.child_value(0).n_children() > 0)
}
