//! The Windows adapter of `Documents`: the shell of Windows opens and shows a file, as Explorer does.

use super::{registry::wide, shell};
use crate::platform::{BackupExclusion, Code, Documents};
use std::{fs::{self, File}, io, path::{Path, PathBuf}, ptr::null, sync::Arc};
use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};
use zip::{write::SimpleFileOptions, ZipWriter};

pub fn adapter() -> Arc<dyn Documents> {
    Arc::new(Explorer)
}

struct Explorer;

/// A path as the shell reads it, which does not know the long form that `canonicalize` gives.
fn plain(path: &Path) -> Option<&str> {
    let text = path.to_str()?;
    Some(text.strip_prefix(r"\\?\").unwrap_or(text))
}

/// Adds what `folder` holds, under `name` in the zip. A link is left out: it can lead out of the folder, or back into it.
fn add(zip: &mut ZipWriter<File>, folder: &Path, name: &Path) -> io::Result<()> {
    let options = SimpleFileOptions::default().large_file(true);
    zip.add_directory_from_path(name, options)?;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let (kind, name) = (entry.file_type()?, name.join(entry.file_name()));
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            add(zip, &entry.path(), &name)?;
        } else {
            zip.start_file_from_path(&name, options)?;
            io::copy(&mut File::open(entry.path())?, zip)?;
        }
    }
    Ok(())
}

impl Documents for Explorer {
    fn open(&self, file: &Path) -> Result<(), Code> {
        if plain(file).is_some_and(shell::open) { Ok(()) } else { Err("filesOpenFailed") }
    }

    fn reveal(&self, file: &Path) -> Result<(), Code> {
        let path = wide(plain(file).ok_or("filesOpenFailed")?);
        let shown = shell::in_apartment(move || {
            // SAFETY: the path ends with zero. The list that comes back is freed below.
            let item = unsafe { ILCreateFromPathW(path.as_ptr()) };
            if item.is_null() {
                return false;
            }
            // SAFETY: with no list of items, the call opens the folder of this one and selects it.
            let answer = unsafe { SHOpenFolderAndSelectItems(item, 0, null(), 0) };
            // SAFETY: it came from the call above and is used no more.
            unsafe { ILFree(item) };
            answer >= 0
        });
        if shown == Some(true) { Ok(()) } else { Err("filesOpenFailed") }
    }

    /// The mark that a browser leaves on a download, a stream beside the data. Windows then checks the file before it runs,
    /// and Office opens it protected. A disk without streams (FAT) keeps no mark.
    fn mark_from_elsewhere(&self, file: &Path) {
        let mut stream = file.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }

    fn fast_copy(&self, from: &Path, to: &Path) -> Result<(), Code> {
        fs::copy(from, to).map(|_| ()).map_err(|_| "copyFailed")
    }

    fn compress_folder(&self, folder: &Path, zip: &Path) -> Result<(), Code> {
        let work = || -> io::Result<()> {
            let name = folder.file_name().ok_or(io::ErrorKind::InvalidInput)?;
            let mut writer = ZipWriter::new(File::create(zip)?);
            add(&mut writer, folder, Path::new(name))?;
            writer.finish()?;
            Ok(())
        };
        work().map_err(|_| "compressFailed")
    }

    /// Windows has no backup of its own that takes the folder of an app.
    fn exclude_from_backup(&self, _: &Path) -> BackupExclusion {
        BackupExclusion::Unsupported
    }

    fn startup_places(&self, _: &Path) -> Vec<PathBuf> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::testing::scratch;
    use std::io::Read;

    #[test]
    fn a_folder_keeps_its_name_and_its_files_in_the_zip() {
        let base = scratch("zip");
        let folder = base.join("Diseño ñ 日本");
        fs::create_dir_all(folder.join("dentro").join("vacía")).unwrap();
        fs::write(folder.join("uno.txt"), "one").unwrap();
        fs::write(folder.join("dentro").join("dos.txt"), "two".repeat(5000)).unwrap();
        let zip = base.join("out.zip");
        Explorer.compress_folder(&folder, &zip).unwrap();
        let mut archive = zip::ZipArchive::new(File::open(&zip).unwrap()).unwrap();
        let mut names: Vec<String> = archive.file_names().map(|name| name.unwrap().into_owned()).collect();
        names.sort();
        let mut wanted = ["Diseño ñ 日本/", "Diseño ñ 日本/dentro/", "Diseño ñ 日本/dentro/dos.txt", "Diseño ñ 日本/dentro/vacía/", "Diseño ñ 日本/uno.txt"];
        wanted.sort_unstable();
        assert_eq!(names, wanted);
        let mut text = String::new();
        archive.by_name("Diseño ñ 日本/dentro/dos.txt").unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "two".repeat(5000));
        assert!(fs::metadata(&zip).unwrap().len() < 5000);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_file_from_another_device_carries_the_mark_of_a_download_and_keeps_its_data() {
        let base = scratch("mark");
        let file = base.join("a.txt");
        fs::write(&file, "data").unwrap();
        Explorer.mark_from_elsewhere(&file);
        assert!(fs::read_to_string(base.join("a.txt:Zone.Identifier")).unwrap().contains("ZoneId=3"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "data");
        fs::remove_dir_all(base).unwrap();
    }
}
