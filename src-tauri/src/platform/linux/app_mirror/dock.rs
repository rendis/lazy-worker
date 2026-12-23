//! The place of a viewer in the dock. A dock takes the name and the icon of a window from an entry of the desktop, so each
//! viewer has one while it is open: it is in no list of apps, and it goes with the window.

use super::{
    super::{bus, entry},
    badges,
};
use gtk::{
    gdk_pixbuf::Pixbuf,
    glib::{self, prelude::*, Variant, VariantDict},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

const PREFIX: &str = "com.rendis.lazyworker.mirror-";
const ENDING: &str = ".desktop";

fn folder() -> PathBuf {
    glib::user_data_dir().join("applications")
}

fn icon_of(name: &str) -> PathBuf {
    glib::user_runtime_dir().join(format!("{name}.png"))
}

/// Removes the entries of viewers that ended without doing it.
pub fn sweep() {
    for file in fs::read_dir(folder()).into_iter().flatten().flatten() {
        let name = file.file_name();
        let Some(name) = name.to_str().and_then(|name| name.strip_suffix(ENDING)) else { continue };
        let Some(process) = name.strip_prefix(PREFIX).filter(|process| process.bytes().all(|byte| byte.is_ascii_digit())) else { continue };
        if !Path::new("/proc").join(process).exists() {
            remove(name);
        }
    }
}

fn remove(name: &str) {
    let _ = fs::remove_file(folder().join(format!("{name}{ENDING}")));
    let _ = fs::remove_file(icon_of(name));
}

pub struct Place {
    /// The class of the window, which is the name of its entry too.
    pub name: String,
    title: String,
}

impl Place {
    /// `title` comes from another device.
    pub fn new(title: &str) -> Self {
        sweep();
        let place = Self { name: format!("{PREFIX}{}", std::process::id()), title: title.to_owned() };
        // The icon that the package brings.
        place.write("lazy-worker");
        place
    }

    fn write(&self, icon: &str) {
        let file = glib::KeyFile::new();
        let facts = [("Type", "Application"), ("Name", &self.title), ("Exec", "/usr/bin/lazy-worker"), ("Icon", icon), ("NoDisplay", "true"), ("StartupWMClass", &self.name)];
        facts.iter().for_each(|(name, value)| file.set_string(entry::GROUP, name, value));
        let text = file.to_data();
        // A dock that reads it meanwhile sees the whole one.
        let (folder, new) = (folder(), format!(".{}.new", self.name));
        let written = fs::create_dir_all(&folder).and_then(|()| fs::write(folder.join(&new), text.as_str())).and_then(|()| fs::rename(folder.join(&new), folder.join(format!("{}{ENDING}", self.name))));
        if let Err(error) = written {
            eprintln!("mirror: the window has no place of its own in the dock: {error}");
        }
    }

    pub fn icon(&self, icon: &Pixbuf) {
        let path = icon_of(&self.name);
        if icon.savev(&path, "png", &[]).is_ok() {
            self.write(&path.to_string_lossy());
        }
    }

    /// The count beside the icon. Docks show a number, and no other word.
    pub fn count(&self, count: Option<&str>) {
        let number = count.and_then(|count| count.parse::<i64>().ok());
        let about = VariantDict::new(None);
        about.insert("count", number.unwrap_or(0));
        about.insert("count-visible", number.is_some());
        let update = Variant::tuple_from_iter([format!("application://{}{ENDING}", self.name).to_variant(), about.end()]);
        if let Ok(bus) = bus::session() {
            let _ = bus.emit_signal(None, "/com/rendis/lazyworker/Mirror", badges::INTERFACE, "Update", Some(&update));
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        remove(&self.name);
    }
}
