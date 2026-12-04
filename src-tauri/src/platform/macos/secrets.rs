//! The macOS adapter of `SecretStore`: each secret is a generic password in the login Keychain, not synchronizable.
//! The Keychain gives the app that made the item access to it and asks before any other app reads it.
//!
//! The data protection keychain would add `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`, but it needs a
//! `keychain-access-groups` entitlement: without it `SecItemAdd` fails with -34018 (see `providers/keys.rs`). Apple's
//! TN3137 says those entitlements need a provisioning profile, which a Developer ID app does not ship.
//!
//! Limit: the file-based keychain guards an item with an access list of apps, not with Touch ID. The Touch ID check of
//! Meetings (`UserVerification`) guards the app: it gates when the app reads the vault key, not the key at rest.

use crate::platform::{Code, Secret, SecretName, SecretStore};
use security_framework::{
    base::Error,
    item::{ItemClass, ItemSearchOptions, Limit},
    passwords::{delete_generic_password_options, generic_password, set_generic_password_options, PasswordOptions},
};
use std::sync::Arc;

/// `errSecItemNotFound`.
const NOT_FOUND: i32 = -25300;
const FAILED: Code = "secretStoreFailed";
/// An item of the same name that this app may not replace: another copy of the app made it (a build with another
/// signature), and the Keychain lets only that copy change it.
const FOREIGN: Code = "secretStoreForeign";

pub fn adapter() -> Arc<dyn SecretStore> {
    Arc::new(Keychain)
}

struct Keychain;

fn missing(error: &Error) -> bool {
    error.code() == NOT_FOUND
}

impl SecretStore for Keychain {
    fn get(&self, name: SecretName) -> Result<Option<Secret>, Code> {
        match generic_password(PasswordOptions::new_generic_password(name.service, name.account)) {
            Ok(bytes) => Ok(Some(Secret::new(bytes))),
            Err(error) if missing(&error) => Ok(None),
            Err(_) => Err(FAILED),
        }
    }

    fn set(&self, name: SecretName, value: &[u8]) -> Result<(), Code> {
        // A new item gets the settings below. An update would keep the settings of the old one. An old item that this
        // copy may not remove belongs to another copy of the app, and the person removes it in Keychain Access.
        self.delete(name).map_err(|_| FOREIGN)?;
        let mut options = PasswordOptions::new_generic_password(name.service, name.account);
        options.set_access_synchronized(Some(false));
        options.set_label("Lazy Worker");
        set_generic_password_options(value, options).map_err(|_| FAILED)
    }

    /// Looks at the attributes only, so the secret itself is not read.
    fn has(&self, name: SecretName) -> Result<bool, Code> {
        let found = ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(name.service)
            .account(name.account)
            .load_attributes(true)
            .limit(Limit::Max(1))
            .search();
        match found {
            Ok(items) => Ok(!items.is_empty()),
            Err(error) if missing(&error) => Ok(false),
            Err(_) => Err(FAILED),
        }
    }

    fn delete(&self, name: SecretName) -> Result<(), Code> {
        match delete_generic_password_options(PasswordOptions::new_generic_password(name.service, name.account)) {
            Ok(()) => Ok(()),
            Err(error) if missing(&error) => Ok(()),
            Err(_) => Err(FAILED),
        }
    }
}
