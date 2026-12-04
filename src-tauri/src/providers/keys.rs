//! Provider keys, in the secret store of the system (`platform::SecretStore`, the login Keychain on macOS): service
//! `com.rendis.lazyworker.provider`, account = the id of the provider server, not synchronizable. The Keychain gives
//! the app that created the item access to it, and asks the user before any other app reads it.
//!
//! `kSecAttrAccessibleWhenUnlockedThisDeviceOnly` applies only to the data protection keychain,
//! which needs a `keychain-access-groups` entitlement: without it `SecItemAdd` fails with
//! `errSecMissingEntitlement` (-34018, seen on 2026-11-24 with an unsigned build). The login
//! Keychain is a file on this Mac that iCloud does not sync, unlocked by the user's login.
//!
//! No request answers a key. Only the gateway reads one, to put it in the requests it sends.

use crate::platform::{Code, SecretName, SecretStore};
use std::{fmt, sync::Arc};
#[cfg(test)]
use std::{collections::HashMap, sync::Mutex};

pub const SERVICE: &str = "com.rendis.lazyworker.provider";
const MAX_KEY: usize = 4096;

/// A key in memory. It shows as `Secret(..)` in a debug print and is wiped when dropped.
pub struct Secret(Vec<u8>);

impl Secret {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }
}

impl Clone for Secret {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(..)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        for byte in self.0.iter_mut() {
            // SAFETY: the pointer comes from a live `&mut u8`. A volatile write is not removed as dead code.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
    }
}

/// A key as the user typed it: printable ASCII, so it fits in an HTTP header, and not too long.
pub fn check_key(key: &str) -> Result<(), &'static str> {
    let key = key.trim();
    let valid = !key.is_empty() && key.len() <= MAX_KEY && key.bytes().all(|byte| (0x21..0x7f).contains(&byte));
    valid.then_some(()).ok_or("providerKeyInvalid")
}

pub trait KeyStore: Send + Sync {
    fn set(&self, id: &str, key: &str) -> Result<(), &'static str>;
    fn get(&self, id: &str) -> Result<Option<Secret>, &'static str>;
    fn has(&self, id: &str) -> Result<bool, &'static str>;
    /// Deleting a key that is not there succeeds.
    fn delete(&self, id: &str) -> Result<(), &'static str>;
}

/// Keys in memory, for tests.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryKeys(Mutex<HashMap<String, Secret>>);

#[cfg(test)]
impl KeyStore for MemoryKeys {
    fn set(&self, id: &str, key: &str) -> Result<(), &'static str> {
        check_key(key)?;
        let mut keys = self.0.lock().map_err(|_| "providerKeyFailed")?;
        keys.insert(id.to_owned(), Secret::new(key.trim().as_bytes().to_vec()));
        Ok(())
    }

    fn get(&self, id: &str) -> Result<Option<Secret>, &'static str> {
        Ok(self.0.lock().map_err(|_| "providerKeyFailed")?.get(id).cloned())
    }

    fn has(&self, id: &str) -> Result<bool, &'static str> {
        Ok(self.0.lock().map_err(|_| "providerKeyFailed")?.contains_key(id))
    }

    fn delete(&self, id: &str) -> Result<(), &'static str> {
        self.0.lock().map_err(|_| "providerKeyFailed")?.remove(id);
        Ok(())
    }
}

/// The keys in the secret store of this system (the login Keychain on macOS), which names them for this copy of the app.
pub struct Stored(pub Arc<dyn SecretStore>);

impl Stored {
    fn name(id: &str) -> SecretName<'_> {
        SecretName { service: SERVICE, account: id }
    }
}

/// A key that another copy of the app left keeps its own answer, which says what to do; any other failure is one.
fn failed(code: Code) -> &'static str {
    if code == "secretStoreForeign" {
        code
    } else {
        "providerKeyFailed"
    }
}

impl KeyStore for Stored {
    fn set(&self, id: &str, key: &str) -> Result<(), &'static str> {
        check_key(key)?;
        self.0.set(Self::name(id), key.trim().as_bytes()).map_err(failed)
    }

    fn get(&self, id: &str) -> Result<Option<Secret>, &'static str> {
        Ok(self.0.get(Self::name(id)).map_err(failed)?.map(|bytes| Secret::new(bytes.to_vec())))
    }

    fn has(&self, id: &str) -> Result<bool, &'static str> {
        self.0.has(Self::name(id)).map_err(failed)
    }

    fn delete(&self, id: &str) -> Result<(), &'static str> {
        self.0.delete(Self::name(id)).map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meetings_reads_the_same_keychain_items() {
        assert_eq!(SERVICE, crate::meetings::engine::PROVIDER_KEYS);
    }

    #[test]
    fn a_secret_never_prints_and_keys_are_checked() {
        let secret = Secret::new(b"sk-secret".to_vec());
        assert_eq!(format!("{secret:?}"), "Secret(..)");
        assert!(check_key(" sk-abc ").is_ok());
        for bad in ["", "   ", "sk abc", "sk\r\nX-Evil: 1", "clé"] {
            assert_eq!(check_key(bad), Err("providerKeyInvalid"), "{bad}");
        }
        assert!(check_key(&"a".repeat(4097)).is_err());
    }
}
