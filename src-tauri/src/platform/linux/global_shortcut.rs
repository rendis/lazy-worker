//! The Linux adapter of `GlobalShortcut`: the GlobalShortcuts portal. The desktop shows the person the keys once, for each
//! combination, and gives them back at every later start without a question.
//!
//! The person may answer late, so `register` does not wait: it holds the request, and the keys work once they say yes.

use super::portal::{self, Refusal};
use crate::platform::{
    global_shortcut::{Purpose, Shortcut, ShortcutConflict, ShortcutRegistration},
    Code, GlobalShortcut, SHORTCUT_UNAVAILABLE,
};
use gtk::{
    gio::{prelude::*, DBusSignalFlags, Settings, SettingsSchemaSource, SignalSubscriptionId},
    glib::{variant::ObjectPath, MainContext, ToVariant, Variant, VariantDict},
};
use std::{
    sync::{Arc, Mutex},
    thread,
};

const GLOBAL_SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";

pub fn adapter() -> Arc<dyn GlobalShortcut> {
    Arc::new(Portal::default())
}

/// The keys that open the launcher, and the ones it suggests. GNOME leaves these free, and Ctrl+Shift belongs to the apps.
/// They start off, because the desktop asks the person about them: it asks when they turn them on.
pub fn launcher_shortcuts() -> [Shortcut; 4] {
    let keys = |cmd, key: &str| Shortcut { enabled: false, alt: true, cmd, ctrl: false, shift: !cmd, key: key.into() };
    [keys(false, "space"), keys(true, "space"), keys(false, "k"), keys(true, "k")]
}

#[derive(Default)]
struct Portal {
    /// The keys that the desktop or the person refused.
    refused: Arc<Mutex<Vec<String>>>,
}

/// The keys as the portal writes them: the modifiers, and the name of the key in `xkbcommon`.
fn trigger(shortcut: &Shortcut) -> String {
    let key = match shortcut.key.as_str() {
        "return" => "Return",
        "tab" => "Tab",
        "leftbracket" => "bracketleft",
        "rightbracket" => "bracketright",
        "quote" => "apostrophe",
        "intlbackslash" => "less",
        key => key,
    };
    let key = if key.len() > 1 && key.starts_with('f') && key[1..].parse::<u8>().is_ok() { key.to_uppercase() } else { key.to_owned() };
    let held = [(shortcut.ctrl, "CTRL"), (shortcut.alt, "ALT"), (shortcut.shift, "SHIFT"), (shortcut.cmd, "LOGO")];
    held.into_iter().filter(|(held, _)| *held).map(|(_, name)| name).chain([key.as_str()]).collect::<Vec<_>>().join("+")
}

/// The name of a combination for the desktop, which remembers the keys by it. New keys are a new name, so it asks again.
fn name(purpose: Purpose, trigger: &str) -> String {
    format!("{}-{}", purpose.id(), trigger.to_lowercase().replace('+', "-"))
}

/// Where the desktop keeps the keys of its own.
const OF_THE_DESKTOP: [&str; 5] = [
    "org.gnome.desktop.wm.keybindings",
    "org.gnome.shell.keybindings",
    "org.gnome.mutter.keybindings",
    "org.gnome.mutter.wayland.keybindings",
    "org.gnome.settings-daemon.plugins.media-keys",
];

/// Whether `accelerator`, as the settings of the desktop write it (`<Shift><Alt>Tab`), is `trigger`.
fn is_same(accelerator: &str, trigger: &str) -> bool {
    let mut parts: Vec<String> = accelerator.split(['<', '>']).filter(|part| !part.is_empty()).map(str::to_lowercase).collect();
    for part in &mut parts {
        match part.as_str() {
            "primary" | "control" => *part = "ctrl".into(),
            "super" | "mod4" => *part = "logo".into(),
            "mod1" => *part = "alt".into(),
            "above_tab" => *part = "grave".into(),
            _ => {}
        }
    }
    let mut wanted: Vec<String> = trigger.split('+').map(str::to_lowercase).collect();
    parts.sort();
    wanted.sort();
    parts == wanted
}

/// Whether the desktop changes the layout of the keyboard with the modifiers of `shortcut` alone, so it never gives them.
fn changes_layout(option: &str, shortcut: &Shortcut) -> bool {
    match option {
        "grp:alt_shift_toggle" | "grp:lalt_lshift_toggle" | "grp:ralt_rshift_toggle" => shortcut.alt && shortcut.shift,
        "grp:ctrl_shift_toggle" | "grp:lctrl_lshift_toggle" | "grp:rctrl_rshift_toggle" => shortcut.ctrl && shortcut.shift,
        "grp:ctrl_alt_toggle" => shortcut.ctrl && shortcut.alt,
        _ => false,
    }
}

/// Whether the desktop uses these keys itself, as the person has them set now.
fn desktop_uses(shortcut: &Shortcut) -> bool {
    let Some(source) = SettingsSchemaSource::default() else { return false };
    let options = source.lookup("org.gnome.desktop.input-sources", true).map(|_| Settings::new("org.gnome.desktop.input-sources").strv("xkb-options"));
    if options.is_some_and(|options| options.iter().any(|option| changes_layout(option, shortcut))) {
        return true;
    }
    let trigger = trigger(shortcut);
    OF_THE_DESKTOP.iter().filter_map(|name| Some((name, source.lookup(name, true)?))).any(|(name, schema)| {
        let settings = Settings::new(name);
        schema.list_keys().iter().any(|key| match settings.value(key).get::<Vec<String>>() {
            Some(keys) => keys.iter().any(|accelerator| is_same(accelerator, &trigger)),
            None => false,
        })
    })
}

/// The session that holds the keys, once the person said yes.
#[derive(Default)]
struct Held {
    session: Option<String>,
    heard: Option<SignalSubscriptionId>,
    ended: bool,
}

impl Held {
    fn end(&mut self) {
        self.ended = true;
        let Ok(bus) = portal::bus() else { return };
        if let Some(heard) = self.heard.take() {
            bus.signal_unsubscribe(heard);
        }
        if let Some(session) = self.session.take() {
            portal::close(&bus, "Session", &session);
        }
    }
}

struct Registration(Arc<Mutex<Held>>);

impl ShortcutRegistration for Registration {}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut held) = self.0.lock() {
            held.end();
        }
    }
}

/// Asks for the keys. It lasts as long as the person takes.
fn ask(held: &Arc<Mutex<Held>>, purpose: Purpose, trigger: &str, on_press: Box<dyn Fn() + Send + Sync>) -> Result<(), Refusal> {
    let session = portal::session(GLOBAL_SHORTCUTS)?;
    {
        let mut held = held.lock().map_err(|_| Refusal::Portal)?;
        held.session = Some(session.clone());
        if held.ended {
            held.end();
            return Ok(());
        }
    }
    let name = name(purpose, trigger);
    let facts = VariantDict::new(None);
    facts.insert("description", purpose.title());
    facts.insert("preferred_trigger", trigger);
    let shortcuts = Variant::array_from_iter_with_type(
        &gtk::glib::VariantType::new("(sa{sv})").expect("a fixed type"),
        [Variant::tuple_from_iter([name.to_variant(), facts.end()])],
    );
    let path = ObjectPath::try_from(session.clone()).map_err(|_| Refusal::Portal)?.to_variant();
    let arguments = |options| Variant::tuple_from_iter([path, shortcuts, "".to_variant(), options]);
    let answer = portal::request(GLOBAL_SHORTCUTS, "BindShortcuts", VariantDict::new(None), arguments, portal::PERSON)?;
    // A person who takes the keys away in the question still answers it.
    let given = answer.lookup_value("shortcuts", None).is_some_and(|shortcuts| shortcuts.n_children() > 0);
    if !given {
        return Err(Refusal::Person);
    }
    let held = held.clone();
    // The main thread hears the keys, as everything of the windows.
    MainContext::default().invoke(move || {
        let (Ok(bus), Ok(mut state)) = (portal::bus(), held.lock()) else { return };
        if state.ended {
            return;
        }
        let pressed = move |signal: &Variant| {
            let of = |at: usize| signal.child_value(at).str().map(str::to_owned);
            of(0).as_deref() == Some(&session) && of(1).as_deref() == Some(&name)
        };
        state.heard = Some(bus.signal_subscribe(
            Some(portal::SERVICE),
            Some(GLOBAL_SHORTCUTS),
            Some("Activated"),
            Some(portal::PATH),
            None,
            DBusSignalFlags::NONE,
            move |_, _, _, _, _, signal| {
                if pressed(signal) {
                    on_press();
                }
            },
        ));
    });
    Ok(())
}

impl GlobalShortcut for Portal {
    fn check_conflict(&self, shortcut: &Shortcut) -> Option<ShortcutConflict> {
        if desktop_uses(shortcut) {
            return Some(ShortcutConflict::System);
        }
        let refused = self.refused.lock().is_ok_and(|refused| refused.contains(&trigger(shortcut)));
        refused.then_some(ShortcutConflict::Unavailable)
    }

    fn register(&self, purpose: Purpose, shortcut: &Shortcut, on_press: Box<dyn Fn() + Send + Sync>) -> Result<Box<dyn ShortcutRegistration>, Code> {
        let trigger = trigger(shortcut);
        let held = Arc::new(Mutex::new(Held::default()));
        let (asked, refused) = (held.clone(), self.refused.clone());
        thread::Builder::new()
            .name("shortcut".into())
            .spawn(move || {
                let answer = ask(&asked, purpose, &trigger, on_press);
                if let Ok(mut refused) = refused.lock() {
                    refused.retain(|other| *other != trigger);
                    if answer.is_err() {
                        refused.push(trigger);
                    }
                }
                if answer.is_err() {
                    if let Ok(mut held) = asked.lock() {
                        held.end();
                    }
                }
            })
            .map_err(|_| SHORTCUT_UNAVAILABLE)?;
        Ok(Box::new(Registration(held)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::global_shortcut::ALLOWED_KEYS;

    #[test]
    fn the_keys_are_written_as_the_portal_reads_them() {
        let keys = |ctrl, alt, shift, cmd, key: &str| trigger(&Shortcut { enabled: true, alt, cmd, ctrl, shift, key: key.into() });
        assert_eq!(keys(false, true, true, false, "space"), "ALT+SHIFT+space");
        assert_eq!(keys(true, false, false, true, "k"), "CTRL+LOGO+k");
        assert_eq!(keys(false, false, false, false, "f11"), "F11");
        assert_eq!(keys(true, false, false, false, "f"), "CTRL+f");
        // Every key has a name that the desktop knows.
        for key in ALLOWED_KEYS {
            let name = keys(false, false, false, false, key);
            assert_ne!(*gtk::gdk::keys::Key::from_name(&name), 0xff_ffff, "{key} {name}");
        }
    }

    #[test]
    fn the_keys_of_the_desktop_are_known_as_it_writes_them() {
        let [first, second, ..] = launcher_shortcuts();
        assert!(is_same("<Shift><Alt>space", &trigger(&first)));
        assert!(is_same("<Super><Mod1>space", &trigger(&second)));
        assert!(!is_same("<Alt>space", &trigger(&first)));
        assert!(!is_same("<Shift><Super>space", &trigger(&second)));
        assert!(changes_layout("grp:alt_shift_toggle", &first) && !changes_layout("grp:alt_shift_toggle", &second));
        assert!(!changes_layout("caps:escape", &first));
    }

    /// Needs the GNOME of Ubuntu with the keys it comes with.
    #[test]
    #[ignore]
    fn the_desktop_leaves_the_suggested_keys_free() {
        for shortcut in launcher_shortcuts() {
            assert!(!desktop_uses(&shortcut), "{}", trigger(&shortcut));
        }
        assert!(desktop_uses(&Shortcut { enabled: true, alt: true, cmd: false, ctrl: false, shift: false, key: "space".into() }));
    }

    #[test]
    fn new_keys_have_a_new_name() {
        let [first, second, ..] = launcher_shortcuts();
        assert_ne!(name(Purpose::Launcher, &trigger(&first)), name(Purpose::Launcher, &trigger(&second)));
        assert_ne!(name(Purpose::Launcher, &trigger(&first)), name(Purpose::Boards, &trigger(&first)));
    }
}
