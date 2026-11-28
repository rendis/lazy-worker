use crate::platform::{self, Code, Secret, SecretName};
use std::{collections::HashMap, sync::Mutex};

/// Secrets in memory, so a test never touches the store of the person who runs it.
#[derive(Default)]
pub struct Secrets(Mutex<HashMap<(String, String), Secret>>);

fn key(name: SecretName) -> (String, String) {
    (name.service.to_owned(), name.account.to_owned())
}

impl platform::SecretStore for Secrets {
    fn get(&self, name: SecretName) -> Result<Option<Secret>, Code> {
        Ok(self.0.lock().unwrap().get(&key(name)).cloned())
    }

    fn set(&self, name: SecretName, value: &[u8]) -> Result<(), Code> {
        self.0.lock().unwrap().insert(key(name), Secret::new(value.to_vec()));
        Ok(())
    }

    fn has(&self, name: SecretName) -> Result<bool, Code> {
        Ok(self.0.lock().unwrap().contains_key(&key(name)))
    }

    fn delete(&self, name: SecretName) -> Result<(), Code> {
        self.0.lock().unwrap().remove(&key(name));
        Ok(())
    }
}
