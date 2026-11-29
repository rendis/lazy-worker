//! Starting the app when the person logs in.

use super::Code;

pub trait LoginItem: Send + Sync {
    fn enabled(&self) -> Result<bool, Code>;
    fn set(&self, on: bool) -> Result<(), Code>;
}
