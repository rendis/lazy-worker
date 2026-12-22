//! The Windows adapter of `SecretStore`: each secret is a file that the data protection of Windows (DPAPI) encrypts
//! with the credentials of the person, in the private folder `secrets` of this app's settings.
//!
//! Credential Manager is not used: it holds at most 2560 bytes a secret, and the login of an AI plan can be longer.
//!
//! Names: each copy of the app has a settings folder of its own (`build.rs`), so a test build never reads or replaces a
//! secret of the installed one. The name of a file is a digest, and the name of the secret is also bound to its data, so
//! a file put in the place of another does not open.
//!
//! Limit: any program that runs as the person can ask Windows to decrypt a file, as with any use of DPAPI. The person's
//! other accounts, and anyone with the disk alone, cannot.

use super::{files, secure, IDENTIFIER};
use crate::platform::{Code, Secret, SecretName, SecretStore};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    io::Write,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{Arc, Mutex},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB},
};
use zeroize::Zeroize;

const FAILED: Code = "secretStoreFailed";
/// The identifier of the release (`tauri.conf.json`).
const RELEASE_IDENTIFIER: &str = "com.rendis.lazyworker";

pub fn adapter() -> Arc<dyn SecretStore> {
    Arc::new(Files { dir: files::config_root().map(|root| root.join(IDENTIFIER).join("secrets")), writing: Mutex::new(()) })
}

/// Whether this copy is a release: its identifier, in a build without debug checks.
pub fn released() -> bool {
    IDENTIFIER == RELEASE_IDENTIFIER && !cfg!(debug_assertions)
}

struct Files {
    dir: Option<PathBuf>,
    /// One write at a time, so two of the same secret never share the temporary file.
    writing: Mutex<()>,
}

/// What the data of a secret is bound to. No name holds a zero, so two names never read alike.
fn bound(name: SecretName) -> Vec<u8> {
    [name.service.as_bytes(), &[0], name.account.as_bytes()].concat()
}

fn blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB, Code> {
    Ok(CRYPT_INTEGER_BLOB { cbData: u32::try_from(bytes.len()).map_err(|_| FAILED)?, pbData: bytes.as_ptr().cast_mut() })
}

/// Takes the bytes that DPAPI allocated, and wipes and frees its copy.
fn take(answer: CRYPT_INTEGER_BLOB) -> Secret {
    if answer.pbData.is_null() {
        return Secret::new(Vec::new());
    }
    // SAFETY: the call that filled `answer` succeeded, so the pointer holds this many bytes, which nobody else uses.
    let bytes = unsafe { std::slice::from_raw_parts_mut(answer.pbData, answer.cbData as usize) };
    let copy = Secret::new(bytes.to_vec());
    bytes.zeroize();
    // SAFETY: DPAPI allocated it with `LocalAlloc`, and it is freed once.
    unsafe { LocalFree(answer.pbData.cast()) };
    copy
}

fn protect(name: SecretName, value: &[u8]) -> Result<Secret, Code> {
    let entropy = bound(name);
    let mut answer = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: the blobs name slices that live through the call, which does not write to them, and `answer` is a valid out
    // pointer. The rest may be null.
    let done = unsafe { CryptProtectData(&blob(value)?, null(), &blob(&entropy)?, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut answer) };
    if done == 0 { Err(FAILED) } else { Ok(take(answer)) }
}

fn unprotect(name: SecretName, data: &[u8]) -> Result<Secret, Code> {
    let entropy = bound(name);
    let mut answer = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: as in `protect`.
    let done = unsafe { CryptUnprotectData(&blob(data)?, null_mut(), &blob(&entropy)?, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut answer) };
    if done == 0 { Err(FAILED) } else { Ok(take(answer)) }
}

impl Files {
    fn path(&self, name: SecretName) -> Result<PathBuf, Code> {
        let digest = Sha256::digest(bound(name));
        let file: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(self.dir.as_ref().ok_or(FAILED)?.join(file))
    }
}

fn missing(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

impl SecretStore for Files {
    fn get(&self, name: SecretName) -> Result<Option<Secret>, Code> {
        match fs::read(self.path(name)?) {
            Ok(data) => unprotect(name, &data).map(Some),
            Err(error) if missing(&error) => Ok(None),
            Err(_) => Err(FAILED),
        }
    }

    /// The new file takes the place of the old one in one step, so a failure leaves the old secret whole.
    fn set(&self, name: SecretName, value: &[u8]) -> Result<(), Code> {
        let path = self.path(name)?;
        let data = protect(name, value)?;
        let dir = self.dir.as_ref().ok_or(FAILED)?;
        crate::platform::ensure_private_dir(dir).map_err(|_| FAILED)?;
        let _one = self.writing.lock().unwrap_or_else(|error| error.into_inner());
        let new = path.with_extension("new");
        let written = (|| {
            match fs::remove_file(&new) {
                Err(error) if !missing(&error) => return Err(error),
                _ => {}
            }
            let mut file = secure::open_private(&new, true)?;
            file.write_all(&data)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&new, &path)?;
            secure::sync_dir(dir, true)
        })();
        written.map_err(|_| {
            let _ = fs::remove_file(&new);
            FAILED
        })
    }

    fn has(&self, name: SecretName) -> Result<bool, Code> {
        self.path(name)?.try_exists().map_err(|_| FAILED)
    }

    fn delete(&self, name: SecretName) -> Result<(), Code> {
        match fs::remove_file(self.path(name)?) {
            Ok(()) => Ok(()),
            Err(error) if missing(&error) => Ok(()),
            Err(_) => Err(FAILED),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: SecretName = SecretName { service: "com.example.app", account: "one" };
    const OTHER: SecretName = SecretName { service: "com.example.app", account: "two" };

    fn store() -> Files {
        Files { dir: Some(crate::test_support::fresh_path("secrets")), writing: Mutex::new(()) }
    }

    #[test]
    fn a_secret_of_any_length_is_kept_encrypted_replaced_and_deleted() {
        let store = store();
        assert_eq!((store.get(KEY).unwrap(), store.has(KEY)), (None, Ok(false)));
        assert_eq!(store.delete(KEY), Ok(()), "deleting a secret that is not there succeeds");
        let long = b"token ".repeat(4000);
        for value in [b"".as_slice(), b"short", &long] {
            store.set(KEY, value).unwrap();
            assert_eq!(store.get(KEY).unwrap().unwrap().as_slice(), value);
            assert_eq!(store.has(KEY), Ok(true));
        }
        let path = store.path(KEY).unwrap();
        let data = fs::read(&path).unwrap();
        assert!(!data.windows(12).any(|part| part == b"token token "), "the file holds no part of the secret");
        assert_eq!(secure::check_private(&path), Ok(()));
        assert_eq!(fs::read_dir(store.dir.as_ref().unwrap()).unwrap().count(), 1, "no temporary file is left");
        store.delete(KEY).unwrap();
        assert_eq!(store.get(KEY).unwrap(), None);
    }

    #[test]
    fn a_damaged_file_or_the_file_of_another_secret_does_not_open() {
        let store = store();
        store.set(KEY, b"value").unwrap();
        fs::copy(store.path(KEY).unwrap(), store.path(OTHER).unwrap()).unwrap();
        assert_eq!(store.get(OTHER).map(|_| ()), Err(FAILED));
        let mut data = fs::read(store.path(KEY).unwrap()).unwrap();
        *data.last_mut().unwrap() ^= 1;
        fs::write(store.path(KEY).unwrap(), data).unwrap();
        assert_eq!(store.get(KEY).map(|_| ()), Err(FAILED));
    }

    #[test]
    fn the_release_identifier_is_the_one_the_app_is_built_with() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../../../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], RELEASE_IDENTIFIER);
        assert!(!released(), "a test is no release");
    }
}
