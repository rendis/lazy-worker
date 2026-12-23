//! A folder as one zip file, for the systems that have no tool of their own for it.

use std::{fs::{self, File}, io, path::Path};
use zip::{write::SimpleFileOptions, ZipWriter};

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

/// Writes `folder` into a new zip file, under its own name.
pub fn folder(folder: &Path, zip: &Path) -> io::Result<()> {
    let name = folder.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let mut writer = ZipWriter::new(File::create(zip)?);
    add(&mut writer, folder, Path::new(name))?;
    writer.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::remote::testing::scratch;
    use std::io::Read;
    use super::*;

    #[test]
    fn a_folder_keeps_its_name_and_its_files_in_the_zip() {
        let base = scratch("zip");
        let folder = base.join("Diseño ñ 日本");
        fs::create_dir_all(folder.join("dentro").join("vacía")).unwrap();
        fs::write(folder.join("uno.txt"), "one").unwrap();
        fs::write(folder.join("dentro").join("dos.txt"), "two".repeat(5000)).unwrap();
        let zip = base.join("out.zip");
        super::folder(&folder, &zip).unwrap();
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
}
