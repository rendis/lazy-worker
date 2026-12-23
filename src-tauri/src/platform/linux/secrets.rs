//! The Linux adapter of `SecretStore`: the keyring of the person (Secret Service), which GNOME and KDE open with the login.
//!
//! A device that logs in by itself has a closed keyring, or none: the desktop then asks for its password the first time.
//! So a call gives up after a while instead of waiting for an answer that may never come.
//!
//! Limit: any program that runs as the person can read an open keyring. The person's other accounts, and anyone with the
//! disk alone, cannot.

use super::bus;
use crate::platform::{secrets::service_of, Code, Secret, SecretName, SecretStore};
use base64::{engine::general_purpose::STANDARD, Engine};
use gtk::{
    gio::{prelude::*, Cancellable},
    glib::{variant::ObjectPath, Error, ToVariant},
};
use libsecret::{
    password_clear_sync, password_lookup_sync, password_search_sync, password_store_sync, Schema, SchemaAttributeType, SchemaFlags,
    SearchFlags, Service, COLLECTION_DEFAULT,
};
use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{
        mpsc::{self, Sender},
        Arc,
    },
    thread,
    time::Duration,
};
use zeroize::Zeroizing;

const FAILED: Code = "secretStoreFailed";
/// How long the person has to open the keyring.
const PATIENCE: Duration = Duration::from_secs(60);

pub fn adapter() -> Arc<dyn SecretStore> {
    Arc::new(Keyring { released: super::released() })
}

struct Keyring {
    released: bool,
}

/// Its own name takes no part in a search: a closed keyring hides that name, and would seem to have none of the secrets.
fn schema() -> Schema {
    let text = SchemaAttributeType::String;
    Schema::new("com.rendis.lazyworker.secret", SchemaFlags::DONT_MATCH_NAME, HashMap::from([("service", text), ("account", text)]))
}

/// Ends a call that takes longer than `PATIENCE`. Dropping it lets the call be.
struct Limit {
    call: Cancellable,
    _done: Sender<()>,
}

impl Limit {
    fn new() -> Self {
        let call = Cancellable::new();
        let (done, waits) = mpsc::channel::<()>();
        let late = call.clone();
        thread::spawn(move || {
            if waits.recv_timeout(PATIENCE) == Err(mpsc::RecvTimeoutError::Timeout) {
                late.cancel();
            }
        });
        Self { call, _done: done }
    }
}

impl Keyring {
    fn run<T>(&self, name: SecretName, call: impl FnOnce(&Schema, HashMap<&str, &str>, &Cancellable) -> Result<T, Error>) -> Result<T, Code> {
        let service: Cow<str> = service_of(name.service, self.released);
        let limit = Limit::new();
        call(&schema(), HashMap::from([("service", &*service), ("account", name.account)]), &limit.call).map_err(|_| {
            // The library keeps its session with the keyring, which a keyring that started again does not know.
            Service::disconnect();
            FAILED
        })
    }
}

/// Whether the keyring that keeps new secrets is open.
fn open() -> bool {
    let secrets = bus::Object { service: "org.freedesktop.secrets", path: "/org/freedesktop/secrets", interface: "org.freedesktop.Secret.Service" };
    let locked = || {
        let bus = bus::session().ok()?;
        let answer = secrets.call(&bus, "ReadAlias", Some(&(COLLECTION_DEFAULT.as_str(),).to_variant()), "(o)").ok()?;
        let (path,) = answer.get::<(ObjectPath,)>()?;
        let keyring = bus::Object { path: path.as_str(), interface: "org.freedesktop.Secret.Collection", ..secrets };
        keyring.property(&bus, "Locked").ok()?.get::<bool>()
    };
    locked() == Some(false)
}

impl SecretStore for Keyring {
    /// The keyring keeps text, so a secret goes in as base64.
    fn get(&self, name: SecretName) -> Result<Option<Secret>, Code> {
        let found = self.run(name, |schema, names, call| password_lookup_sync(Some(schema), names, Some(call)))?;
        // A keyring that the person left closed answers like one without the secret. Taken for "none", the app would say
        // that a key is lost, or make another in its place.
        if found.is_none() && self.has(name)? {
            return Err(FAILED);
        }
        found.map(|text| STANDARD.decode(text.as_bytes()).map(Secret::new).map_err(|_| FAILED)).transpose()
    }

    fn set(&self, name: SecretName, value: &[u8]) -> Result<(), Code> {
        let text = Zeroizing::new(STANDARD.encode(value));
        self.run(name, |schema, names, call| {
            password_store_sync(Some(schema), names, Some(COLLECTION_DEFAULT.as_str()), "Lazy Worker", &text, Some(call))
        })
    }

    /// Looks at the names only, which a closed keyring shows too.
    fn has(&self, name: SecretName) -> Result<bool, Code> {
        self.run(name, |schema, names, call| password_search_sync(Some(schema), names, SearchFlags::NONE, Some(call))).map(|found| !found.is_empty())
    }

    /// Clearing says "false" when there was nothing, which is no failure.
    fn delete(&self, name: SecretName) -> Result<(), Code> {
        if self.has(name)? {
            self.run(name, |schema, names, call| password_clear_sync(Some(schema), names, Some(call)))?;
        }
        Ok(())
    }

    fn asks_person(&self) -> bool {
        !open()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs the open keyring of a person: `cargo test a_secret_goes -- --ignored`.
    #[test]
    #[ignore = "needs a desktop session with an open keyring"]
    fn a_secret_goes_in_and_out_whole() {
        let store = Keyring { released: false };
        let name = SecretName { service: "com.rendis.lazyworker.test", account: "one" };
        let other = SecretName { account: "two", ..name };
        store.delete(name).unwrap();
        assert!(open() && !store.asks_person());
        assert_eq!((store.has(name), store.get(name).unwrap()), (Ok(false), None));
        for value in [&b"first"[..], &[0, 255, 10, 0], &[7; 9000]] {
            store.set(name, value).unwrap();
            assert_eq!(store.get(name).unwrap().unwrap().as_slice(), value);
        }
        assert_eq!((store.has(name), store.has(other)), (Ok(true), Ok(false)));
        store.delete(name).unwrap();
        assert_eq!((store.has(name), store.delete(name)), (Ok(false), Ok(())));
    }
}
