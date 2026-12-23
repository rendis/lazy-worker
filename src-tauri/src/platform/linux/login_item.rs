//! The Linux adapter of `LoginItem`: an entry of the desktop in the `autostart` folder of the person, which the settings
//! of the desktop list.

use super::{entry, IDENTIFIER};
use crate::platform::{own_program, login_item::AT_LOGIN, Code, LoginItem};
use gtk::glib::{self, KeyFile, KeyFileFlags};
use std::{fs, path::PathBuf, sync::Arc};

const FAILED: Code = "loginLaunchSaveFailed";
/// Where GNOME keeps what the person turned off in Settings.
const GNOME_ON: &str = "X-GNOME-Autostart-enabled";

pub fn adapter() -> Arc<dyn LoginItem> {
    Arc::new(Autostart { folder: glib::user_config_dir().join("autostart") })
}

struct Autostart {
    folder: PathBuf,
}

impl Autostart {
    fn file(&self) -> PathBuf {
        self.folder.join(format!("{IDENTIFIER}.desktop"))
    }
}

impl LoginItem for Autostart {
    fn enabled(&self) -> Result<bool, Code> {
        let file = KeyFile::new();
        if file.load_from_file(self.file(), KeyFileFlags::NONE).is_err() {
            return Ok(false);
        }
        let says = |key, value| file.boolean(entry::GROUP, key) == Ok(value);
        Ok(!says("Hidden", true) && !says(GNOME_ON, false))
    }

    fn set(&self, on: bool) -> Result<(), Code> {
        if !on {
            return match fs::remove_file(self.file()) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(FAILED),
                _ => Ok(()),
            };
        }
        let program = own_program().map_err(|_| FAILED)?;
        let command = entry::command([program.to_str().ok_or(FAILED)?, AT_LOGIN]);
        let file = KeyFile::new();
        for (key, value) in [("Type", "Application"), ("Name", "Lazy Worker"), ("Icon", "lazy-worker"), ("Exec", &command)] {
            file.set_string(entry::GROUP, key, value);
        }
        fs::create_dir_all(&self.folder).map_err(|_| FAILED)?;
        file.save_to_file(self.file()).map_err(|_| FAILED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::testing::scratch;

    #[test]
    fn the_entry_follows_the_app_and_the_settings_of_the_desktop() {
        let item = Autostart { folder: scratch("autostart").join("autostart") };
        assert_eq!(item.enabled(), Ok(false));
        assert_eq!(item.set(false), Ok(()));
        item.set(true).unwrap();
        assert_eq!(item.enabled(), Ok(true));
        let written = fs::read_to_string(item.file()).unwrap();
        assert!(written.contains(AT_LOGIN), "{written}");
        // GNOME turns an entry off in place.
        fs::write(item.file(), format!("{written}\n{GNOME_ON}=false\n")).unwrap();
        assert_eq!(item.enabled(), Ok(false));
        item.set(true).unwrap();
        assert_eq!(item.enabled(), Ok(true));
        item.set(false).unwrap();
        assert!(!item.file().exists());
    }
}
