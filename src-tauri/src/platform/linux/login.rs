//! What the login manager (`systemd-logind`) says of the sessions of this device.

use super::bus::{self, Object};
use crate::platform::unix::local;
use gtk::glib::{prelude::*, variant::ObjectPath};

const SERVICE: &str = "org.freedesktop.login1";

/// Whether a session is a login of this user that the sshd of the system accepted. PAM names the service, and only root
/// can open a session.
pub fn is_ssh(session: &str) -> bool {
    let facts = || {
        let bus = bus::system().ok()?;
        let manager = Object { service: SERVICE, path: "/org/freedesktop/login1", interface: "org.freedesktop.login1.Manager" };
        let (path,) = manager.call(&bus, "GetSession", Some(&(session,).to_variant()), "(o)").ok()?.get::<(ObjectPath,)>()?;
        let session = Object { service: SERVICE, path: path.as_str(), interface: "org.freedesktop.login1.Session" };
        let service = session.property(&bus, "Service").ok()?.get::<String>()?;
        let remote = session.property(&bus, "Remote").ok()?.get::<bool>()?;
        let (user, _) = session.property(&bus, "User").ok()?.get::<(u32, ObjectPath)>()?;
        Some(service == "sshd" && remote && local::user(user) == local::this_user())
    };
    facts().unwrap_or(false)
}
