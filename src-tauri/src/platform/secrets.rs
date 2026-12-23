//! The secret store of the person: provider keys and the passphrase of the device key.

use super::Code;
use zeroize::Zeroizing;

/// A secret in memory, wiped when dropped.
pub type Secret = Zeroizing<Vec<u8>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SecretName<'a> {
    pub service: &'a str,
    pub account: &'a str,
}

/// Secrets of this user only, never synchronized to other devices.
pub trait SecretStore: Send + Sync {
    fn get(&self, name: SecretName) -> Result<Option<Secret>, Code>;
    fn set(&self, name: SecretName, value: &[u8]) -> Result<(), Code>;
    fn has(&self, name: SecretName) -> Result<bool, Code>;
    /// Deleting a secret that is not there succeeds.
    fn delete(&self, name: SecretName) -> Result<(), Code>;
    /// Whether the system may stop a read to ask the person, so the app first says why it reads (`keychain_gate`).
    fn asks_person(&self) -> bool {
        false
    }
}
