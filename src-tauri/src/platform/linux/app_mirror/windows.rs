//! The windows of the shared app, through the extension of GNOME that the package brings (`linux/extension`): Wayland
//! tells no program about the windows of another, so only the desktop can put them on the screen made for them.

use super::super::{bus, portal};
use gtk::{
    gio::{self, prelude::*, DBusConnection, DBusSignalFlags, SignalSubscriptionId},
    glib::{Error, ToVariant, Variant},
};
use std::collections::HashSet;

/// The name of the extension, which is its folder.
pub const EXTENSION: &str = "lazy-worker@rendis.com";
pub const NAME: &str = "com.rendis.lazyworker.Windows";
const WINDOWS: bus::Object = bus::Object { service: NAME, path: "/com/rendis/lazyworker/Windows", interface: NAME };
const EXTENSIONS: bus::Object = bus::Object { service: "org.gnome.Shell.Extensions", path: "/org/gnome/Shell/Extensions", interface: "org.gnome.Shell.Extensions" };
const DISPLAYS: bus::Object = bus::Object { service: "org.gnome.Mutter.DisplayConfig", path: "/org/gnome/Mutter/DisplayConfig", interface: "org.gnome.Mutter.DisplayConfig" };
/// The maker that GNOME gives to the screens that a program asked for.
const MADE: &str = "MetaVendor";

/// Whether the package put the extension on this device.
pub fn installed() -> bool {
    gtk::glib::system_data_dirs().iter().any(|folder| folder.join("gnome-shell/extensions").join(EXTENSION).is_dir())
}

/// Whether the desktop runs the extension now.
pub fn running() -> bool {
    let named = |bus: &DBusConnection| {
        let desktop = bus::Object { service: "org.freedesktop.DBus", path: "/org/freedesktop/DBus", interface: "org.freedesktop.DBus" };
        desktop.call(bus, "NameHasOwner", Some(&(NAME,).to_variant()), "(b)").ok()?.child_value(0).get::<bool>()
    };
    portal::bus().ok().and_then(|bus| named(&bus)).unwrap_or(false)
}

/// The settings of the desktop where the list of its extensions is. Only GNOME has them.
fn settings() -> Option<gio::Settings> {
    gio::SettingsSchemaSource::default()?.lookup("org.gnome.shell", true)?;
    Some(gio::Settings::new("org.gnome.shell"))
}

/// Whether the person turned the extension on. One that came after they signed in starts the next time they do.
pub fn turned_on() -> bool {
    settings().is_some_and(|settings| settings.strv("enabled-extensions").iter().any(|one| one == EXTENSION))
}

/// Turns the extension on.
pub fn turn_on() -> Result<(), Error> {
    let known = EXTENSIONS.call(&bus::session()?, "EnableExtension", Some(&(EXTENSION,).to_variant()), "(b)")?;
    if known.child_value(0).get() == Some(true) || turned_on() {
        return Ok(());
    }
    let settings = settings().ok_or_else(|| Error::new(gio::IOErrorEnum::NotFound, "no settings of GNOME"))?;
    let mut list: Vec<String> = settings.strv("enabled-extensions").iter().map(ToString::to_string).collect();
    list.push(EXTENSION.to_owned());
    settings.set_strv("enabled-extensions", list.iter().map(String::as_str).collect::<Vec<_>>()).map_err(|error| Error::new(gio::IOErrorEnum::Failed, &error.message))?;
    gio::Settings::sync();
    Ok(())
}

/// The screens that programs asked the desktop for, by the name of their connector.
pub fn made_screens() -> Result<HashSet<String>, Error> {
    let state = DISPLAYS.call(&bus::session()?, "GetCurrentState", None, "(ua((ssss)a(siiddada{sv})a{sv})a(iiduba(ssss)a{sv})a{sv})")?;
    let name = |monitor: Variant| {
        let (connector, maker, ..) = monitor.child_value(0).get::<(String, String, String, String)>()?;
        (maker == MADE).then_some(connector)
    };
    Ok(state.child_value(1).iter().filter_map(name).collect())
}

/// What the desktop tells of the windows that were taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// The app has a window on its screen, or no more.
    Any(bool),
    /// The keys go to a window of the app, or to another one.
    Focused(bool),
    /// A drag began to move the window, which the viewer does with its own.
    Dragged,
}

/// The windows of one app. The desktop puts them back when this program ends, whatever the way.
pub struct Windows {
    bus: DBusConnection,
    heard: Option<SignalSubscriptionId>,
    app: String,
    screen: String,
}

impl Windows {
    /// `tell` runs on the main thread.
    pub fn of(app: &str, screen: String, tell: impl Fn(News) + Send + Sync + 'static) -> Result<Self, Error> {
        let bus = portal::bus()?;
        let heard = bus.signal_subscribe(Some(NAME), Some(NAME), None, Some(WINDOWS.path), None, DBusSignalFlags::NONE, move |_, _, _, _, signal, what| match signal {
            "Any" => tell(News::Any(what.child_value(0).get().unwrap_or(false))),
            "Focused" => tell(News::Focused(what.child_value(0).get().unwrap_or(false))),
            "Dragged" => tell(News::Dragged),
            _ => {}
        });
        Ok(Self { bus, heard: Some(heard), app: app.to_owned(), screen })
    }

    /// Brings every window of the app to its screen, and the ones that it opens from now on. Answers whether it has any.
    pub fn take(&self) -> Result<bool, Error> {
        let answer = WINDOWS.call(&self.bus, "Take", Some(&(&self.app, &self.screen).to_variant()), "(b)")?;
        Ok(answer.child_value(0).get().unwrap_or(false))
    }

    /// Gives the keys to the window of the app that the person used last, unless one has them. Answers whether one does.
    pub fn front(&self) -> bool {
        WINDOWS.call(&self.bus, "Front", None, "(b)").is_ok_and(|answer| answer.child_value(0).get() == Some(true))
    }

    /// Puts each window back where the person at this device had it.
    pub fn give_back(&self) {
        let _ = WINDOWS.call(&self.bus, "GiveBack", None, "()");
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        if let Some(heard) = self.heard.take() {
            self.bus.signal_unsubscribe(heard);
        }
        self.give_back();
    }
}
