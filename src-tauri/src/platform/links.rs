//! Web links, opened in the person's default browser.

use super::Code;

pub trait Links: Send + Sync {
    /// Opens `link`, a web address that the caller has checked, in the default browser.
    fn open(&self, link: &str) -> Result<(), Code>;
}
