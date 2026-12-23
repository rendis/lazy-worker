//! The Linux adapter of `Documents`.

use super::bus;
use crate::platform::{zip, BackupExclusion, Code, Documents};
use gtk::{
    gio::{prelude::FileExt, AppInfo, AppLaunchContext, File},
    glib::ToVariant,
};
use std::{fs, path::Path, sync::Arc};

const NOT_OPENED: Code = "filesOpenFailed";
/// The file manager of the desktop, whichever it is.
const FILE_MANAGER: bus::Object = bus::Object {
    service: "org.freedesktop.FileManager1",
    path: "/org/freedesktop/FileManager1",
    interface: "org.freedesktop.FileManager1",
};

pub fn adapter() -> Arc<dyn Documents> {
    Arc::new(Desktop)
}

struct Desktop;

impl Documents for Desktop {
    /// The entry of an application opens as text here, so a file that arrived never starts a program.
    fn open(&self, file: &Path) -> Result<(), Code> {
        AppInfo::launch_default_for_uri(&File::for_path(file).uri(), AppLaunchContext::NONE).map_err(|_| NOT_OPENED)
    }

    fn reveal(&self, file: &Path) -> Result<(), Code> {
        let files = (vec![File::for_path(file).uri().to_string()], "").to_variant();
        let shown = bus::session().and_then(|bus| FILE_MANAGER.call(&bus, "ShowItems", Some(&files), "()"));
        shown.map(|_| ()).map_err(|_| NOT_OPENED)
    }

    /// Linux checks no file for where it came from. A program that arrives cannot run until the person allows it, since a
    /// new file has no right to run.
    fn mark_from_elsewhere(&self, _: &Path) {}

    /// The kernel shares the blocks of the original where the disk can.
    fn fast_copy(&self, from: &Path, to: &Path) -> Result<(), Code> {
        fs::copy(from, to).map(|_| ()).map_err(|_| "copyFailed")
    }

    fn compress_folder(&self, folder: &Path, to: &Path) -> Result<(), Code> {
        zip::folder(folder, to).map_err(|_| "compressFailed")
    }

    /// Ubuntu backs up only what the person chose, with no mark that keeps a folder out.
    fn exclude_from_backup(&self, _: &Path) -> BackupExclusion {
        BackupExclusion::Unsupported
    }
}
