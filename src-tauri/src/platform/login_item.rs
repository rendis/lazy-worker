//! Starting the app when the person logs in.

use super::Code;

/// The argument that every adapter gives the app when the system opens it at login. The app then keeps its panel closed.
pub const AT_LOGIN: &str = "--at-login";

pub trait LoginItem: Send + Sync {
    fn enabled(&self) -> Result<bool, Code>;
    fn set(&self, on: bool) -> Result<(), Code>;
    /// Whether the system opened this run of the app because the person logged in.
    fn opened_app(&self) -> bool {
        std::env::args_os().any(|argument| argument == AT_LOGIN)
    }
    /// Brings up to date the item that an earlier version of the app left.
    fn renew(&self) {}
}
