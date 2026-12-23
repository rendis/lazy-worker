//! Calls on the message buses of the desktop, through the GLib that GTK already uses.

use gtk::{
    gio::{self, prelude::*, BusType, DBusCallFlags, DBusConnection},
    glib::{Error, Variant, VariantTy},
};
use std::time::Duration;

/// One object of a service.
#[derive(Clone, Copy)]
pub struct Object<'a> {
    pub service: &'a str,
    pub path: &'a str,
    pub interface: &'a str,
}

/// How long a service that asks nobody has to answer.
pub const SOON: Duration = Duration::from_secs(5);

/// The login manager, logind.
pub const LOGIN: Object = Object {
    service: "org.freedesktop.login1",
    path: "/org/freedesktop/login1",
    interface: "org.freedesktop.login1.Manager",
};

/// The bus of the desktop session.
pub fn session() -> Result<DBusConnection, Error> {
    gio::bus_get_sync(BusType::Session, gio::Cancellable::NONE)
}

/// The bus of the system, where the login manager and the power of the device are.
pub fn system() -> Result<DBusConnection, Error> {
    gio::bus_get_sync(BusType::System, gio::Cancellable::NONE)
}

impl Object<'_> {
    /// Calls a method and waits for its answer, which must have the type `answer`.
    pub fn call(&self, bus: &DBusConnection, method: &str, arguments: Option<&Variant>, answer: &str) -> Result<Variant, Error> {
        let answer = VariantTy::new(answer).expect("a fixed type");
        let wait = i32::try_from(SOON.as_millis()).unwrap_or(i32::MAX);
        bus.call_sync(Some(self.service), self.path, self.interface, method, arguments, Some(answer), DBusCallFlags::NONE, wait, gio::Cancellable::NONE)
    }

    /// One property of the object.
    pub fn property(&self, bus: &DBusConnection, name: &str) -> Result<Variant, Error> {
        let properties = Object { interface: "org.freedesktop.DBus.Properties", ..*self };
        let answer = properties.call(bus, "Get", Some(&(self.interface, name).to_variant()), "(v)")?;
        Ok(answer.child_value(0).as_variant().expect("the type is checked"))
    }
}
