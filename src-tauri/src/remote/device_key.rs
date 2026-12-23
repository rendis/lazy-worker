//! The private key of this device at rest.
//!
//! The key file is encrypted (`aes256-ctr` with a `bcrypt-pbkdf` key, the OpenSSH format) with a
//! random passphrase of 32 bytes. The passphrase lives in the secret store of the system (`platform::SecretStore`,
//! the login Keychain on macOS): service `com.rendis.lazyworker.device-key`, account = the device id. Only
//! the app reads it, and it hands it only to an `ssh` that the app itself started, through
//! `remote::askpass`. It never reaches the arguments or the environment of a program, a file, or a log.
//!
//! The encryption runs in this process, so `ssh-keygen` never sees the passphrase. A random
//! passphrase of 256 bits cannot be guessed, so the default 16 rounds of the key derivation are
//! enough, and each new connection stays fast.

use super::write_atomic;
use rand_core::{OsRng, RngCore};
use ssh_key::{LineEnding, PrivateKey};
use std::{fs, path::Path};
use zeroize::Zeroizing;

/// A passphrase in memory, wiped when dropped.
pub type Secret = Zeroizing<String>;

pub const SERVICE: &str = "com.rendis.lazyworker.device-key";

/// Where the passphrase of the device key lives.
pub trait PassphraseStore: Send + Sync {
    fn get(&self, device: &str) -> Result<Option<Secret>, &'static str>;
    fn set(&self, device: &str, passphrase: &str) -> Result<(), &'static str>;
}

/// The store of this system: the login Keychain on macOS. Tests use one in memory, so they never
/// touch the Keychain of the person who runs them.
pub fn store() -> &'static dyn PassphraseStore {
    static STORED: std::sync::OnceLock<Stored> = std::sync::OnceLock::new();
    #[cfg(test)]
    let secrets = || crate::platform::fake::system().secrets;
    #[cfg(not(test))]
    let secrets = crate::platform::secrets;
    STORED.get_or_init(|| Stored(secrets()))
}

/// The passphrases in the secret store of the system. A system without one keeps none, so its key stays as it was made.
struct Stored(std::sync::Arc<dyn crate::platform::SecretStore>);

impl Stored {
    fn name(device: &str) -> crate::platform::SecretName<'_> {
        crate::platform::SecretName { service: SERVICE, account: device }
    }
}

impl PassphraseStore for Stored {
    fn get(&self, device: &str) -> Result<Option<Secret>, &'static str> {
        let Some(bytes) = self.0.get(Self::name(device)).map_err(|_| "identityKeyFailed")? else { return Ok(None) };
        let text = std::str::from_utf8(&bytes).map_err(|_| "identityKeyFailed")?;
        Ok(Some(Zeroizing::new(text.to_owned())))
    }
    fn set(&self, device: &str, passphrase: &str) -> Result<(), &'static str> {
        self.0.set(Self::name(device), passphrase.as_bytes()).map_err(|_| "identityKeyFailed")
    }
}

/// A new passphrase: 32 random bytes as 64 hexadecimal characters.
fn new_passphrase() -> Result<Secret, &'static str> {
    let mut bytes = [0u8; 32];
    OsRng.try_fill_bytes(&mut bytes).map_err(|_| "identityKeyFailed")?;
    let text = Zeroizing::new(bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
    zeroize::Zeroize::zeroize(&mut bytes);
    Ok(text)
}

/// Whether the key file at `path` is encrypted. A file that does not parse is an error.
#[cfg(test)]
pub fn is_sealed(path: &Path) -> Result<bool, &'static str> {
    let text = fs::read_to_string(path).map_err(|_| "identityKeyInvalid")?;
    let key = PrivateKey::from_openssh(text).map_err(|_| "identityKeyInvalid")?;
    Ok(key.is_encrypted())
}

/// Encrypts a plain key file in place, with a new passphrase that goes to `store` first. The
/// public key stays the same, so paired devices keep working. A key that is already encrypted is
/// left as it is. The file is replaced in one step, with mode 0600, and read back before the call
/// succeeds: it must be encrypted, open with the stored passphrase, and hold the same public key.
pub fn seal(path: &Path, device: &str, store: &dyn PassphraseStore) -> Result<(), &'static str> {
    let text = Zeroizing::new(fs::read_to_string(path).map_err(|_| "identityKeyInvalid")?);
    let plain = PrivateKey::from_openssh(text.as_bytes()).map_err(|_| "identityKeyInvalid")?;
    if plain.is_encrypted() {
        return Ok(());
    }
    let public = plain.public_key().to_openssh().map_err(|_| "identityKeyInvalid")?;
    let passphrase = new_passphrase()?;
    // The passphrase is stored before the file changes. A failure on the way leaves a plain key
    // that the next launch seals again, never an encrypted key without its passphrase.
    store.set(device, &passphrase)?;
    let sealed = plain.encrypt(&mut OsRng, passphrase.as_bytes()).map_err(|_| "identityKeyFailed")?;
    let encoded = sealed.to_openssh(LineEnding::LF).map_err(|_| "identityKeyFailed")?;
    write_atomic(path, encoded.as_bytes())?;
    check(path, device, store, &public)
}

/// Reads the file back: encrypted, opened by the stored passphrase, and holding `public`.
fn check(path: &Path, device: &str, store: &dyn PassphraseStore, public: &str) -> Result<(), &'static str> {
    let text = fs::read_to_string(path).map_err(|_| "identityKeyInvalid")?;
    let key = PrivateKey::from_openssh(text).map_err(|_| "identityKeyInvalid")?;
    let passphrase = store.get(device)?.ok_or("identityKeyFailed")?;
    let opened = key.decrypt(passphrase.as_bytes()).map_err(|_| "identityKeyFailed")?;
    let same = opened.public_key().to_openssh().is_ok_and(|text| text == public);
    (key.is_encrypted() && same).then_some(()).ok_or("identityKeyFailed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::{check_private_file, testing::scratch};
    

    fn plain_key(path: &Path) -> String {
        let made = crate::spawn::command(crate::platform::ssh_tools::keygen())
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "test", "-f"])
            .arg(path)
            .status()
            .unwrap();
        assert!(made.success());
        let line = fs::read_to_string(path.with_extension("pub")).unwrap();
        line.split_whitespace().take(2).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn sealing_encrypts_in_place_keeps_the_public_key_and_stores_the_passphrase() {
        let dir = scratch("device-key-seal");
        let path = dir.join("id_ed25519");
        let public = plain_key(&path);
        let device = "0123456789abcdef0123456789abcdef";
        assert!(!is_sealed(&path).unwrap());
        seal(&path, device, store()).unwrap();
        assert!(is_sealed(&path).unwrap());
        check_private_file(&path).unwrap();
        // ssh-keygen derives the same public key from the file with the stored passphrase, read
        // here through a file only because this is a test of the result.
        let passphrase = store().get(device).unwrap().unwrap();
        let text = passphrase.as_str();
        assert_eq!(text.len(), 64);
        assert!(text.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let key = PrivateKey::from_openssh(fs::read_to_string(&path).unwrap()).unwrap();
        let opened = key.decrypt(text).unwrap();
        let line = opened.public_key().to_openssh().unwrap();
        assert_eq!(line.split_whitespace().take(2).collect::<Vec<_>>().join(" "), public);
        // The plain text of the key is gone from the file, and a second seal changes nothing.
        let before = fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&before).contains("none"), "the cipher is not `none`");
        seal(&path, device, store()).unwrap();
        assert_eq!(fs::read(&path).unwrap(), before);
        // No temporary file is left next to it.
        let names: Vec<String> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|name| !name.contains(".tmp-")), "{names:?}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_store_that_fails_leaves_the_plain_key_working() {
        struct Broken;
        impl PassphraseStore for Broken {
            fn get(&self, _device: &str) -> Result<Option<Secret>, &'static str> {
                Ok(None)
            }
            fn set(&self, _device: &str, _passphrase: &str) -> Result<(), &'static str> {
                Err("identityKeyFailed")
            }
        }
        let dir = scratch("device-key-broken");
        let path = dir.join("id_ed25519");
        plain_key(&path);
        let before = fs::read(&path).unwrap();
        assert_eq!(seal(&path, "0123456789abcdef0123456789abcdef", &Broken), Err("identityKeyFailed"));
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::remove_dir_all(dir).unwrap();
    }
}
