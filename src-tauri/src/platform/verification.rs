//! Asking the person at the device to prove that it is them (Touch ID or the account password).

use super::Code;

/// The person answered no: they cancelled, or the check failed.
pub const VERIFY_DENIED: Code = "verifyDenied";
/// This device cannot ask (no password set, or no adapter).
pub const VERIFY_UNAVAILABLE: Code = "verifyUnavailable";

pub trait UserVerification: Send + Sync {
    /// Shows the system's own prompt with `reason` and waits for the answer. It blocks, so never call it while a
    /// lock that the rest of the app needs is held. `Ok` only when the person proved themselves.
    fn verify(&self, reason: &str) -> Result<(), Code>;

    /// Whether the system offers a fingerprint (or face) check now, so a button can say so. Without one, `verify` still
    /// works with the account password. It never prompts and never blocks.
    fn biometrics(&self) -> bool {
        false
    }
}
