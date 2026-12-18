//! On a first launch, nothing reads or writes the Keychain on its own until the setup guide has said why.
//!
//! macOS asks the person before an app uses a Keychain item that another build made, such as the key of
//! this device after a new installation. A question about the Keychain in the first second of an app
//! that the person just installed reads as an alarm. So on a first launch the reads that run by
//! themselves wait (this device's key, the passphrase that `ssh` asks for, the warm-up of the provider
//! keys) until the guide's Keychain step allows them (`AllowKeychain`) or the guide closes after showing it.
//! A guide skipped before that step leaves the gate closed: the first read that needs it answers `WAITING`,
//! and the panel explains the Keychain and asks (`src/app/keychain.ts`). Every later launch starts open. Something the person starts, such as adding a provider key, is not gated.

use std::sync::atomic::{AtomicBool, Ordering};

static OPEN: AtomicBool = AtomicBool::new(true);

/// Closes the gate for a first launch, before anything runs.
pub fn close_until_allowed() {
    OPEN.store(false, Ordering::SeqCst);
}

/// Opens it: the person was told about the Keychain (the guide's step or the window that asks). True when it was closed.
pub fn allow() -> bool {
    !OPEN.swap(true, Ordering::SeqCst)
}

/// Whether a read that runs by itself may use the Keychain now.
pub fn is_open() -> bool {
    OPEN.load(Ordering::SeqCst)
}

/// The answer of a read that waits for the gate.
pub const WAITING: &str = "keychainWaiting";
