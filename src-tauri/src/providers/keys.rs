//! Provider keys. Each one is a generic password in the login Keychain: service
//! `com.rendis.lazyworker.provider`, account = the id of the provider server, not synchronizable.
//! The Keychain gives the app that created the item access to it, and asks the user before any
//! other app reads it.
//!
//! `kSecAttrAccessibleWhenUnlockedThisDeviceOnly` applies only to the data protection keychain,
//! which needs a `keychain-access-groups` entitlement: without it `SecItemAdd` fails with
//! `errSecMissingEntitlement` (-34018, seen on 2026-11-24 with an unsigned build). The login
//! Keychain is a file on this Mac that iCloud does not sync, unlocked by the user's login.
//!
//! No request answers a key. Only the gateway reads one, to put it in the requests it sends.

use std::fmt;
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

/// A system without a Keychain keeps no key.
#[cfg(not(target_os = "macos"))]
pub struct Unsupported;

#[cfg(not(target_os = "macos"))]
impl KeyStore for Unsupported {
    fn set(&self, _id: &str, _key: &str) -> Result<(), &'static str> {
        Err("unsupported")
    }

    fn get(&self, _id: &str) -> Result<Option<Secret>, &'static str> {
        Ok(None)
    }

    fn has(&self, _id: &str) -> Result<bool, &'static str> {
        Ok(false)
    }

    fn delete(&self, _id: &str) -> Result<(), &'static str> {
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub use keychain::Keychain;

#[cfg(target_os = "macos")]
mod keychain {
    use super::{check_key, KeyStore, Secret, SERVICE};
    use security_framework::{
        base::Error,
        item::{ItemClass, ItemSearchOptions, Limit},
        passwords::{delete_generic_password_options, generic_password, set_generic_password_options, PasswordOptions},
    };

    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    pub struct Keychain;

    fn options(id: &str) -> PasswordOptions {
        PasswordOptions::new_generic_password(SERVICE, id)
    }

    fn missing(error: &Error) -> bool {
        error.code() == NOT_FOUND
    }

    impl KeyStore for Keychain {
        fn set(&self, id: &str, key: &str) -> Result<(), &'static str> {
            check_key(key)?;
            // A new item gets the settings below. An update would keep the settings of the old one.
            self.delete(id)?;
            let mut options = options(id);
            options.set_access_synchronized(Some(false));
            options.set_label("Lazy Worker provider key");
            set_generic_password_options(key.trim().as_bytes(), options).map_err(|_| "providerKeyFailed")
        }

        fn get(&self, id: &str) -> Result<Option<Secret>, &'static str> {
            match generic_password(options(id)) {
                Ok(bytes) => Ok(Some(Secret::new(bytes))),
                Err(error) if missing(&error) => Ok(None),
                Err(_) => Err("providerKeyFailed"),
            }
        }

        /// Looks at the attributes only, so the key itself is not read.
        fn has(&self, id: &str) -> Result<bool, &'static str> {
            let found = ItemSearchOptions::new()
                .class(ItemClass::generic_password())
                .service(SERVICE)
                .account(id)
                .load_attributes(true)
                .limit(Limit::Max(1))
                .search();
            match found {
                Ok(items) => Ok(!items.is_empty()),
                Err(error) if missing(&error) => Ok(false),
                Err(_) => Err("providerKeyFailed"),
            }
        }

        fn delete(&self, id: &str) -> Result<(), &'static str> {
            match delete_generic_password_options(options(id)) {
                Ok(()) => Ok(()),
                Err(error) if missing(&error) => Ok(()),
                Err(_) => Err("providerKeyFailed"),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Writes, reads, and deletes one real Keychain item. Run it by hand on a Mac:
        /// `cargo test --manifest-path src-tauri/Cargo.toml keychain -- --ignored`.
        #[test]
        #[ignore = "writes to the login Keychain of the user who runs it"]
        fn a_key_round_trips_through_the_keychain() {
            let id = "lazy-worker-test-key";
            let keychain = Keychain;
            keychain.delete(id).unwrap();
            assert!(!keychain.has(id).unwrap());
            keychain.set(id, "sk-test-123").unwrap();
            assert!(keychain.has(id).unwrap());
            assert_eq!(keychain.get(id).unwrap().unwrap().as_str(), Some("sk-test-123"));
            keychain.set(id, "sk-test-456").unwrap();
            assert_eq!(keychain.get(id).unwrap().unwrap().as_str(), Some("sk-test-456"));
            keychain.delete(id).unwrap();
            assert!(keychain.get(id).unwrap().is_none());
            keychain.delete(id).unwrap();
        }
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
