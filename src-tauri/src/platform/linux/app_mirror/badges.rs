//! The counts that apps show on their icons. Each app tells the docks of the desktop with a signal, in the way that Ubuntu
//! began (`com.canonical.Unity.LauncherEntry`), and nobody keeps them: only what was said since we listen is known.

use super::super::{bus, main_thread};
use crate::platform::{app_mirror::clean_badge, valid_bundle_id};
use gtk::{
    gio::DBusSignalFlags,
    glib::{Variant, VariantDict},
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Mutex, Once, PoisonError},
};

pub const INTERFACE: &str = "com.canonical.Unity.LauncherEntry";

/// The app of an `Update`, with its count or nothing when it shows none.
fn read(update: &Variant) -> Option<(String, Option<String>)> {
    if update.type_().as_str() != "(sa{sv})" {
        return None;
    }
    let address = update.child_value(0).get::<String>()?;
    let app = address.strip_prefix("application://")?.strip_suffix(".desktop")?;
    let about = VariantDict::new(Some(&update.child_value(1)));
    let shown = about.lookup::<bool>("count-visible").ok()??;
    let count = about.lookup::<i64>("count").ok().flatten().filter(|count| shown && *count > 0);
    valid_bundle_id(app).then(|| (app.to_owned(), count.map(|count| count.to_string())))
}

/// Hears each count from now on, on the main thread and until the program ends.
pub fn listen(tell: impl Fn(String, Option<String>) + Send + 'static) {
    // It stays for the life of the program.
    let _ = main_thread::run(move || {
        let bus = bus::session().ok()?;
        Some(bus.signal_subscribe(None, Some(INTERFACE), Some("Update"), None, None, DBusSignalFlags::NONE, move |_, _, _, _, _, update| {
            if let Some((app, count)) = read(update) {
                tell(app, count);
            }
        }))
    });
}

/// The counts that the apps showed since the first call.
pub fn known() -> HashMap<String, String> {
    static KNOWN: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    static LISTEN: Once = Once::new();
    let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    LISTEN.call_once(|| {
        listen(move |app, count| {
            match count.and_then(|count| clean_badge(&count)) {
                Some(count) => known().insert(app, count),
                None => known().remove(&app),
            };
        });
    });
    known().iter().map(|(app, count)| (app.clone(), count.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::glib::ToVariant;

    #[test]
    fn a_count_is_of_one_app_and_only_when_it_shows() {
        let update = |app: &str, count: i64, shown: bool| {
            let about = VariantDict::new(None);
            about.insert("count", count);
            about.insert("count-visible", shown);
            read(&Variant::tuple_from_iter([app.to_variant(), about.end()]))
        };
        assert_eq!(update("application://org.gnome.Geary.desktop", 3, true), Some(("org.gnome.Geary".into(), Some("3".into()))));
        assert_eq!(update("application://org.gnome.Geary.desktop", 3, false), Some(("org.gnome.Geary".into(), None)));
        assert_eq!(update("application://../x.desktop", 3, true), None);
        assert_eq!(update("org.gnome.Geary", 3, true), None);
        assert_eq!(read(&("a",).to_variant()), None);
    }
}
