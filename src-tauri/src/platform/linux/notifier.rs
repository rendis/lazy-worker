//! The Linux adapter of `Notifier`: the notifications of the desktop (`org.freedesktop.Notifications`). The desktop asks
//! nothing: banners are on until the person turns them off in its settings.

use super::{bus, child::launch, IDENTIFIER};
use crate::platform::{Answer, Notice, Notifier, OnAnswer, Permission, Sound};
use gtk::{
    gio::{prelude::*, DBusSignalFlags, Settings, SettingsSchemaSource},
    glib::{self, ToVariant, Variant, VariantDict},
};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Mutex},
};

/// The banners that are kept to hear their clicks.
const KEPT: usize = 32;
const NOTIFICATIONS: bus::Object = bus::Object {
    service: "org.freedesktop.Notifications",
    path: "/org/freedesktop/Notifications",
    interface: "org.freedesktop.Notifications",
};
/// The name of a click on the banner itself.
const CLICK: &str = "default";
/// The sounds of the standard theme, which every desktop brings.
const SOUNDS: &str = "/usr/share/sounds/freedesktop/stereo";

pub fn adapter() -> Arc<dyn Notifier> {
    Arc::new(Banners::default())
}

/// A banner as the desktop knows it.
struct Shown {
    number: u32,
    id: String,
    route: String,
}

#[derive(Default)]
struct Banners {
    shown: Arc<Mutex<VecDeque<Shown>>>,
}

impl Banners {
    /// The number that the desktop gave to the banner of an entry.
    fn number(&self, id: &str) -> Option<u32> {
        self.shown.lock().ok()?.iter().find(|shown| shown.id == id).map(|shown| shown.number)
    }

    fn show(&self, notice: &Notice) -> Result<(), glib::Error> {
        let hints = VariantDict::new(None);
        hints.insert("desktop-entry", IDENTIFIER);
        // The app plays the sound that the person chose.
        hints.insert("suppress-sound", true);
        let mut actions = vec![CLICK.to_owned(), String::new()];
        for button in notice.buttons {
            actions.extend([button.id.to_owned(), button.label.to_owned()]);
        }
        let arguments = Variant::tuple_from_iter([
            "Lazy Worker".to_variant(),
            self.number(notice.id).unwrap_or(0).to_variant(),
            "lazy-worker".to_variant(),
            notice.title.to_variant(),
            // The body is read as markup.
            glib::markup_escape_text(notice.body).to_variant(),
            actions.to_variant(),
            hints.end(),
            (-1i32).to_variant(),
        ]);
        let number = NOTIFICATIONS.call(&bus::session()?, "Notify", Some(&arguments), "(u)")?.child_value(0).get().unwrap_or(0);
        if let Ok(mut shown) = self.shown.lock() {
            shown.retain(|shown| shown.id != notice.id);
            shown.push_back(Shown { number, id: notice.id.to_owned(), route: notice.route.to_owned() });
            while shown.len() > KEPT {
                shown.pop_front();
            }
        }
        Ok(())
    }
}

/// What a click says, when the banner is one of ours.
fn answer(shown: &Mutex<VecDeque<Shown>>, signal: &Variant) -> Option<Answer> {
    let (number, action) = signal.get::<(u32, String)>()?;
    let shown = shown.lock().ok()?;
    let banner = shown.iter().find(|shown| shown.number == number)?;
    Some(Answer { id: banner.id.clone(), route: banner.route.clone(), button: (action != CLICK).then_some(action) })
}

/// The choices of GNOME for this app, when the desktop is GNOME. It names the app with dashes.
fn choices() -> Option<Settings> {
    const APP: &str = "org.gnome.desktop.notifications.application";
    // GIO ends the process when a schema is missing.
    SettingsSchemaSource::default()?.lookup(APP, true)?;
    let app: String = IDENTIFIER.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Some(Settings::with_path(APP, &format!("/org/gnome/desktop/notifications/application/{app}/")))
}

impl Notifier for Banners {
    fn install(&self, on_answer: OnAnswer) {
        let Ok(bus) = bus::session() else { return };
        let shown = self.shown.clone();
        // It lasts as long as the app, and hears on the main thread, which calls this.
        bus.signal_subscribe(
            None,
            Some(NOTIFICATIONS.interface),
            Some("ActionInvoked"),
            Some(NOTIFICATIONS.path),
            None,
            DBusSignalFlags::NONE,
            move |_, _, _, _, _, signal| {
                if let Some(answer) = answer(&shown, signal) {
                    on_answer(answer);
                }
            },
        );
    }

    fn permission(&self) -> Permission {
        if choices().is_some_and(|choices| !choices.boolean("enable") || !choices.boolean("show-banners")) {
            Permission::Denied
        } else {
            Permission::Allowed
        }
    }

    fn request(&self, answered: Box<dyn Fn() + Send>) {
        answered();
    }

    fn post(&self, notice: &Notice) {
        if let Err(error) = self.show(notice) {
            eprintln!("Could not show a notification: {error}");
        }
    }

    fn withdraw(&self, id: &str) {
        let Some(number) = self.number(id) else { return };
        if let Ok(bus) = bus::session() {
            let _ = NOTIFICATIONS.call(&bus, "CloseNotification", Some(&(number,).to_variant()), "()");
        }
        if let Ok(mut shown) = self.shown.lock() {
            shown.retain(|shown| shown.id != id);
        }
    }

    fn play(&self, sound: Sound) {
        let file = match sound {
            Sound::Tink => "message.oga",
            Sound::Pop => "message-new-instant.oga",
            Sound::Glass => "complete.oga",
        };
        let _ = launch(crate::spawn::command("pw-play").arg(Path::new(SOUNDS).join(file)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_answers_for_the_banner_that_got_it() {
        let shown = Mutex::new(VecDeque::from([Shown { number: 7, id: "entry".into(), route: "devices".into() }]));
        let click = |number: u32, action: &str| answer(&shown, &(number, action).to_variant());
        let of = |button: Option<&str>| Some(Answer { id: "entry".into(), route: "devices".into(), button: button.map(Into::into) });
        assert_eq!(click(7, CLICK), of(None));
        assert_eq!(click(7, "record"), of(Some("record")));
        // The banner of another app.
        assert_eq!(click(8, CLICK), None);
    }
}
