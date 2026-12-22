//! The macOS adapter of `SecretStore`: each secret is a generic password in the login Keychain, not synchronizable.
//! The Keychain gives the app that made the item access to it and asks before any other app reads it.
//!
//! The data protection keychain would add `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`, but it needs a
//! `keychain-access-groups` entitlement: without it `SecItemAdd` fails with -34018 (see `providers/keys.rs`). Apple's
//! TN3137 says those entitlements need a provisioning profile, which a Developer ID app does not ship.
//!
//! Names: the Keychain lets only a copy that meets the signing requirement of the item's maker change it. Every
//! release is signed with Developer ID under the release's identifier, so each update keeps its items. Any other copy
//! keeps its items under names of its own (`<service>.dev`): a local build signed ad hoc, so it never makes an item that
//! the installed app may not replace, and Lazy Worker Dev, signed with the same certificate under its own identifier, so
//! it never takes the vault key or the device key of the installed app.
//!
//! Limit: the file-based keychain guards an item with an access list of apps, not with Touch ID. The Touch ID check of
//! Meetings (`UserVerification`) guards the app: it gates when the app reads the vault key, not the key at rest.

use crate::platform::{Code, Secret, SecretName, SecretStore};
use security_framework::{
    base::Error,
    os::macos::code_signing::{Flags, SecCode, SecRequirement},
    item::{ItemClass, ItemSearchOptions, Limit},
    passwords::{delete_generic_password_options, generic_password, set_generic_password_options, PasswordOptions},
};
use std::{borrow::Cow, str::FromStr, sync::Arc};

/// `errSecItemNotFound`.
const NOT_FOUND: i32 = -25300;
/// `errSecInvalidOwnerEdit`: the item belongs to another program, which alone may change it (measured on 2026-12-04
/// with an item that `security add-generic-password` made).
const NOT_OWNER: i32 = -25244;
const FAILED: Code = "secretStoreFailed";
/// An item of the same name that this app may not change: another copy of the app made it (a build with another
/// signature), and the Keychain lets only that copy change it.
const FOREIGN: Code = "secretStoreForeign";

/// A Developer ID signature, the one every release has (the markers of its certificate, as in the designated
/// requirement of a release), without naming the team.
const DEVELOPER_ID: &str = "anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
     and certificate leaf[field.1.2.840.113635.100.6.1.13] exists";

/// The identifier of the release (`tauri.conf.json`). The signature alone does not make a release: Lazy Worker Dev
/// carries the same certificate, so its permissions survive a rebuild.
const RELEASE_IDENTIFIER: &str = "com.rendis.lazyworker";

fn release_requirement() -> String {
    format!("identifier \"{RELEASE_IDENTIFIER}\" and {DEVELOPER_ID}")
}

/// An SSH session starts with the login Keychain locked, even while the person is logged in on the screen, and a program
/// there reads none of its items (measured on 2026-12-22, macOS 26.6: Claude Code says it is not logged in).
pub const UNLOCK_LINE: Option<&str> =
    Some("security show-keychain-info login.keychain-db >/dev/null 2>&1 || security unlock-keychain login.keychain-db; ");

/// The one store of this process: the signature is checked once.
pub fn adapter() -> Arc<dyn SecretStore> {
    static STORE: std::sync::OnceLock<Arc<dyn SecretStore>> = std::sync::OnceLock::new();
    STORE.get_or_init(|| Arc::new(Keychain { own: !released() })).clone()
}

/// Whether this copy is a release: its identifier and a Developer ID signature. Any doubt counts as another copy.
pub fn released() -> bool {
    let Ok(requirement) = SecRequirement::from_str(&release_requirement()) else { return false };
    SecCode::for_self(Flags::NONE).and_then(|code| code.check_validity(Flags::NONE, &requirement)).is_ok()
}

struct Keychain {
    /// A copy that is not a release keeps its items under names of its own.
    own: bool,
}

impl Keychain {
    fn service<'a>(&self, name: SecretName<'a>) -> Cow<'a, str> {
        service(name.service, self.own)
    }

    fn options(&self, name: SecretName) -> PasswordOptions {
        PasswordOptions::new_generic_password(&self.service(name), name.account)
    }
}

fn service(service: &str, own: bool) -> Cow<'_, str> {
    if own && cfg!(feature = "local-preview") {
        Cow::Owned(format!("{service}.preview"))
    } else if own {
        Cow::Owned(format!("{service}.dev"))
    } else {
        Cow::Borrowed(service)
    }
}

fn missing(error: &Error) -> bool {
    error.code() == NOT_FOUND
}

impl SecretStore for Keychain {
    fn asks_person(&self) -> bool {
        true
    }

    fn get(&self, name: SecretName) -> Result<Option<Secret>, Code> {
        match generic_password(self.options(name)) {
            Ok(bytes) => Ok(Some(Secret::new(bytes))),
            Err(error) if missing(&error) => Ok(None),
            Err(_) => Err(FAILED),
        }
    }

    fn set(&self, name: SecretName, value: &[u8]) -> Result<(), Code> {
        // A new item gets the settings below. An update would keep the settings of the old one.
        self.delete(name)?;
        let mut options = self.options(name);
        options.set_access_synchronized(Some(false));
        options.set_label("Lazy Worker");
        set_generic_password_options(value, options).map_err(|_| FAILED)
    }

    /// Looks at the attributes only, so the secret itself is not read.
    fn has(&self, name: SecretName) -> Result<bool, Code> {
        let found = ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(&self.service(name))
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
        match delete_generic_password_options(self.options(name)) {
            Ok(()) => Ok(()),
            Err(error) if missing(&error) => Ok(()),
            Err(error) => Err(refused(&error)),
        }
    }
}

/// Why a change failed: an item that another copy of the app owns says so, so the person can remove it in Keychain
/// Access; any other failure is one of the Keychain.
fn refused(error: &Error) -> Code {
    if error.code() == NOT_OWNER {
        FOREIGN
    } else {
        FAILED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_that_is_not_a_release_has_names_of_its_own() {
        assert_eq!(service("com.rendis.lazyworker.meetings", false), "com.rendis.lazyworker.meetings");
        let suffix = if cfg!(feature = "local-preview") { "preview" } else { "dev" };
        assert_eq!(service("com.rendis.lazyworker.meetings", true), format!("com.rendis.lazyworker.meetings.{suffix}"));
        // The requirement parses, and a test binary, signed ad hoc by the linker, is not a release.
        assert!(SecRequirement::from_str(&release_requirement()).is_ok());
        assert!(!released());
    }

    #[test]
    fn the_release_identifier_is_the_one_the_app_is_built_with() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../../../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], RELEASE_IDENTIFIER);
    }

    #[test]
    fn only_an_item_of_another_owner_reads_as_foreign() {
        assert_eq!(refused(&Error::from_code(NOT_OWNER)), FOREIGN);
        // A locked Keychain, a refused prompt, or anything else is a failure of the Keychain, never another copy.
        for code in [-25308, -25293, -128, -50] {
            assert_eq!(refused(&Error::from_code(code)), FAILED, "{code}");
        }
    }
}
