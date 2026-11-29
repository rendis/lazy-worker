//! Which key sshd accepted for the session of a helper.
//!
//! With `ExposeAuthInfo yes` in our drop-in, sshd writes the methods and keys that authenticated a
//! connection to a file of the user, `/tmp/sshauth.` and 15 random characters (`mkstemp`, so 0600),
//! and names it in `SSH_USER_AUTH` in the environment of the session. Each method that succeeded is
//! one line: `method[/submethod][ <key type> <base64>][ <info>]`. For our lines, which allow
//! `publickey` only (`AuthenticationMethods publickey`), it is `publickey ssh-ed25519 <base64>`.
//! See `sshd_config(5)` and `auth2_update_session_info` in OpenSSH's `auth2.c`, the same from 8.6
//! to 10.x.
//!
//! The app reads the variable from the environment that the kernel recorded when the helper started
//! (`Processes::environment`), never from what the helper says, then the file itself, and requires the
//! one key in it to be the key stored for the line that the helper claims. A process of this user
//! can still write such a file and start the helper with it, so this binds the key for every login
//! that can only run its forced command. A login with a full shell of this user is this user.

use std::{
    ffi::{OsStr, OsString},
    io::Read,
    path::Path,
};

/// The variable that sshd sets in the session.
pub const ENV: &str = "SSH_USER_AUTH";
/// The longest file that is read. One key line is under 120 bytes.
const MAX_FILE: u64 = 4096;
/// The file name as sshd makes it: `/tmp/sshauth.XXXXXXXXXXXXXXX`.
const PREFIX: &str = "/tmp/sshauth.";
const RANDOM: usize = 15;

/// What the environment of the helper says about the file, as the kernel recorded it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exposed {
    /// sshd set no variable: the server does not expose it.
    Absent,
    /// One path.
    Path(OsString),
    /// More than one value, or none that could be read.
    Invalid,
}

impl Exposed {
    pub fn from_values(values: Option<Vec<OsString>>) -> Self {
        match values {
            None => Exposed::Invalid,
            Some(mut values) => match values.len() {
                0 => Exposed::Absent,
                1 => Exposed::Path(values.remove(0)),
                _ => Exposed::Invalid,
            },
        }
    }
}

/// Whether the session of the helper authenticated with `expected` (`ssh-ed25519 <base64>`).
/// `required` holds while our drop-in exposes the file: then a session without it is refused. While
/// an older drop-in stays, a session without it is let in with the check of the process alone, and
/// the device view asks the person there to update the protection. A file that is there must always
/// name the key. `read` reads the file (`read_file` in the app).
pub fn confirm(exposed: &Exposed, expected: &str, required: bool, read: impl FnOnce(&Path) -> Result<String, &'static str>) -> Result<(), &'static str> {
    let path = match exposed {
        Exposed::Absent if required => return Err("userAuthMissing"),
        Exposed::Absent => return Ok(()),
        Exposed::Invalid => return Err("userAuthInvalid"),
        Exposed::Path(path) => valid_path(path).ok_or("userAuthInvalid")?,
    };
    let key = accepted_key(&read(path)?)?;
    let expected = ssh_key::PublicKey::from_openssh(expected).map_err(|_| "userAuthKey")?;
    if key.key_data() == expected.key_data() { Ok(()) } else { Err("userAuthKey") }
}

/// The path as sshd names it, and nothing else: no other folder, no `..`, no other characters.
fn valid_path(path: &OsStr) -> Option<&Path> {
    let text = path.to_str()?;
    let random = text.strip_prefix(PREFIX)?;
    (random.len() == RANDOM && random.bytes().all(|byte| byte.is_ascii_alphanumeric())).then(|| Path::new(path))
}

/// The one key that authenticated the session. The file must hold one line, `publickey` with an
/// ed25519 key and nothing after it: any other method, a certificate, or a second method is refused.
pub fn accepted_key(text: &str) -> Result<ssh_key::PublicKey, &'static str> {
    let line = text.strip_suffix('\n').ok_or("userAuthInvalid")?;
    if line.contains(['\n', '\r', '\0']) {
        return Err("userAuthMethod");
    }
    let mut words = line.split(' ');
    if words.next() != Some("publickey") {
        return Err("userAuthMethod");
    }
    let (Some(kind), Some(base64), None) = (words.next(), words.next(), words.next()) else {
        return Err("userAuthInvalid");
    };
    if kind != "ssh-ed25519" {
        return Err("userAuthMethod");
    }
    let key = ssh_key::PublicKey::from_openssh(&format!("{kind} {base64}")).map_err(|_| "userAuthInvalid")?;
    if key.algorithm() != ssh_key::Algorithm::Ed25519 {
        return Err("userAuthMethod");
    }
    Ok(key)
}

/// Reads the file as sshd writes it: a regular file of this user, readable by no one else, with one
/// link, and short. A link in its place is not followed.
#[cfg(unix)]
pub fn read_file(path: &Path) -> Result<String, &'static str> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| "userAuthUnreadable")?;
    let meta = file.metadata().map_err(|_| "userAuthUnreadable")?;
    if !meta.file_type().is_file() || meta.uid() != super::our_uid() || meta.mode() & 0o077 != 0 || meta.nlink() != 1 || meta.len() > MAX_FILE {
        return Err("userAuthUnreadable");
    }
    let mut text = String::new();
    file.take(MAX_FILE + 1).read_to_string(&mut text).map_err(|_| "userAuthUnreadable")?;
    if text.len() as u64 > MAX_FILE {
        return Err("userAuthUnreadable");
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::{pairing_key, peers::testing::KEY};
    use std::os::unix::fs::PermissionsExt;

    const OTHER: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHKjGk2Wx4XBjjiB3D8MToO7hsZa2IGGUxDFhJHVv/Lo";
    const PATH: &str = "/tmp/sshauth.AbC123dEf456GhI";

    fn line(key: &str) -> String {
        format!("publickey {key}\n")
    }

    fn exposed() -> Exposed {
        Exposed::Path(PATH.into())
    }

    #[test]
    fn the_one_publickey_line_of_the_stored_key_is_accepted() {
        assert_eq!(confirm(&exposed(), KEY, true, |_| Ok(line(KEY))), Ok(()));
        assert_eq!(confirm(&exposed(), KEY, false, |_| Ok(line(KEY))), Ok(()));
        // The stored key may carry a comment; the keys are compared, not their text.
        assert_eq!(confirm(&exposed(), &format!("{KEY} me@studio"), true, |_| Ok(line(KEY))), Ok(()));
        assert_eq!(accepted_key(&line(pairing_key::PUBLIC)).unwrap(), ssh_key::PublicKey::from_openssh(pairing_key::PUBLIC).unwrap());
    }

    #[test]
    fn another_key_is_refused() {
        assert_ne!(KEY, OTHER);
        assert_eq!(confirm(&exposed(), KEY, true, |_| Ok(line(OTHER))), Err("userAuthKey"));
        assert_eq!(confirm(&exposed(), KEY, false, |_| Ok(line(OTHER))), Err("userAuthKey"));
        assert_eq!(confirm(&exposed(), "not a key", true, |_| Ok(line(KEY))), Err("userAuthKey"));
    }

    #[test]
    fn other_methods_and_hostile_content_are_refused() {
        let base64 = KEY.split(' ').nth(1).unwrap();
        for (text, code) in [
            ("password\n".to_owned(), "userAuthMethod"),
            ("keyboard-interactive/pam\n".to_owned(), "userAuthMethod"),
            ("hostbased ssh-ed25519 x\n".to_owned(), "userAuthMethod"),
            (format!("{}keyboard-interactive/pam\n", line(KEY)), "userAuthMethod"),
            (format!("{}{}", line(KEY), line(KEY)), "userAuthMethod"),
            (format!("password\n{}", line(KEY)), "userAuthMethod"),
            (format!("publickey ssh-ed25519-cert-v01@openssh.com {base64}\n"), "userAuthMethod"),
            (format!("publickey ssh-rsa {base64}\n"), "userAuthMethod"),
            (format!("publickey {KEY} ID x (serial 1) CA ssh-ed25519 SHA256:y\n"), "userAuthInvalid"),
            (format!("publickey {KEY}"), "userAuthInvalid"),
            (format!("publickey {KEY}\r\n"), "userAuthMethod"),
            (format!("publickey  {KEY}\n"), "userAuthInvalid"),
            (format!("publickey ssh-ed25519 {base64}\0\n"), "userAuthMethod"),
            ("publickey ssh-ed25519 !!!!\n".to_owned(), "userAuthInvalid"),
            ("publickey\n".to_owned(), "userAuthInvalid"),
            (" publickey x\n".to_owned(), "userAuthMethod"),
            (String::new(), "userAuthInvalid"),
            ("\n".to_owned(), "userAuthMethod"),
        ] {
            assert_eq!(confirm(&exposed(), KEY, true, |_| Ok(text.clone())), Err(code), "{text:?}");
        }
        // A file that could not be read.
        assert_eq!(confirm(&exposed(), KEY, false, |_| Err("userAuthUnreadable")), Err("userAuthUnreadable"));
    }

    #[test]
    fn only_a_path_as_sshd_names_it_is_read() {
        for path in [
            "/tmp/sshauth.AbC123",
            "/tmp/sshauth.AbC123dEf456GhI7",
            "/tmp/sshauth.AbC123dEf456Gh/",
            "/tmp/sshauth.../../etc/xyz",
            "/private/tmp/sshauth.AbC123dEf456GhI",
            "/tmp/x/sshauth.AbC123dEf456GhI",
            "tmp/sshauth.AbC123dEf456GhI",
            "",
        ] {
            let read = |_: &Path| -> Result<String, &'static str> { panic!("{path} was read") };
            assert_eq!(confirm(&Exposed::Path(path.into()), KEY, true, read), Err("userAuthInvalid"), "{path}");
        }
        let read = |seen: &Path| {
            assert_eq!(seen, Path::new(PATH));
            Ok(line(KEY))
        };
        assert_eq!(confirm(&exposed(), KEY, true, read), Ok(()));
    }

    #[test]
    fn a_session_without_the_file_passes_only_while_an_older_drop_in_stays() {
        let read = |_: &Path| -> Result<String, &'static str> { panic!("nothing to read") };
        assert_eq!(confirm(&Exposed::Absent, KEY, true, read), Err("userAuthMissing"));
        assert_eq!(confirm(&Exposed::Absent, KEY, false, read), Ok(()));
        assert_eq!(confirm(&Exposed::Invalid, KEY, false, read), Err("userAuthInvalid"));
        assert_eq!(Exposed::from_values(None), Exposed::Invalid);
        assert_eq!(Exposed::from_values(Some(Vec::new())), Exposed::Absent);
        assert_eq!(Exposed::from_values(Some(vec![PATH.into()])), exposed());
        assert_eq!(Exposed::from_values(Some(vec![PATH.into(), PATH.into()])), Exposed::Invalid);
    }

    #[test]
    fn the_file_must_be_as_sshd_writes_it() {
        let dir = crate::remote::testing::scratch("user-auth");
        let good = dir.join("good");
        std::fs::write(&good, line(KEY)).unwrap();
        std::fs::set_permissions(&good, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_file(&good).as_deref(), Ok(line(KEY).as_str()));
        let open = dir.join("open");
        std::fs::write(&open, line(KEY)).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o644)).unwrap();
        let linked = dir.join("linked");
        std::os::unix::fs::symlink(&good, &linked).unwrap();
        let hard = dir.join("hard");
        std::fs::hard_link(&good, &hard).unwrap();
        let long = dir.join("long");
        std::fs::write(&long, "a".repeat(MAX_FILE as usize + 1)).unwrap();
        std::fs::set_permissions(&long, std::fs::Permissions::from_mode(0o600)).unwrap();
        let folder = dir.join("folder");
        std::fs::create_dir(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        for bad in [&open, &linked, &hard, &long, &folder, &dir.join("missing")] {
            assert_eq!(read_file(bad), Err("userAuthUnreadable"), "{}", bad.display());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
