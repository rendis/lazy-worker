//! What makes a file or a folder private to this user. Each system says it its own way (permission bits, an access
//! list), and the domain only needs to know what is wrong with one that is not.

use super::Code;
use std::{fs, io::ErrorKind, path::Path};

/// Why a file or folder is not private.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The system did not answer.
    Io,
    /// It belongs to another user.
    Owner,
    /// Another user can reach it.
    Open,
}

/// Creates the directory with mode 0700. Fixes the mode of an existing one that we own and
/// refuses one that someone else owns or that is a link.
pub fn ensure_private_dir(path: &Path) -> Result<(), Code> {
    match fs::symlink_metadata(path) {
        // The path is looked at before anything changes: a link never lends its target our permissions.
        Ok(meta) if !meta.is_dir() => return Err("remoteDirInvalid"),
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => super::create_private_dir(path).map_err(|_| "remoteIo")?,
        Err(_) => return Err("remoteIo"),
    }
    match super::check_private(path) {
        Ok(()) => Ok(()),
        Err(Fault::Open) => super::make_private(path).map_err(|_| "remoteIo"),
        Err(Fault::Owner) => Err("remoteDirOwner"),
        Err(Fault::Io) => Err("remoteIo"),
    }
}

#[cfg(test)]
mod tests {
    use super::Fault;
    use crate::platform::{check_private, create_private_dir, file_mode, make_private, open_private, open_to_everyone, read_at, sync, write_at};

    #[test]
    fn a_private_file_is_made_for_this_user_only_and_a_second_new_one_fails() {
        let path = crate::test_support::temp_root().join(format!("lw-private-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let file = open_private(&path, true).unwrap();
        assert_eq!(file_mode(&path).unwrap(), 0o600);
        assert!(open_private(&path, true).is_err());
        write_at(&file, b"abc", 4).unwrap();
        let mut buffer = [0u8; 3];
        read_at(&file, &mut buffer, 4).unwrap();
        assert_eq!(&buffer, b"abc");
        sync(&file, true).unwrap();
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_file_that_everyone_reads_is_found_and_closed() {
        let dir = crate::test_support::temp_root().join(format!("lw-private-dir-{}", std::process::id()));
        create_private_dir(&dir).unwrap();
        assert_eq!((check_private(&dir), file_mode(&dir).unwrap()), (Ok(()), 0o700));
        let path = dir.join("file");
        drop(open_private(&path, false).unwrap());
        assert_eq!(check_private(&path), Ok(()));
        for target in [&path, &dir] {
            open_to_everyone(target).unwrap();
            assert_eq!(check_private(target), Err(Fault::Open));
            make_private(target).unwrap();
            assert_eq!(check_private(target), Ok(()));
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(check_private(&dir), Err(Fault::Io));
    }
}
