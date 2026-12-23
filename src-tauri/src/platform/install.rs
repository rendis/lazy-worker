//! How a new version of this app is put in place.

use super::Code;

/// A version that the updater downloaded and whose signature it checked.
#[derive(Clone, Copy)]
pub struct NewVersion<'a> {
    pub package: &'a [u8],
    /// The signature of the package, as the manifest gives it.
    pub signature: &'a str,
    /// Whether it is older than the running one: the stable version that a beta goes back to.
    pub back: bool,
}

pub trait Install: Send + Sync {
    /// Puts the version in place of this one, or nothing where the updater of Tauri does it well.
    fn install(&self, _: NewVersion) -> Option<Result<(), Code>> {
        None
    }
}
