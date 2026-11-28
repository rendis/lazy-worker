//! The system clipboard.

use super::Code;

pub trait Clipboard: Send + Sync {
    /// Puts `text` on the clipboard. A concealed text stays out of clipboard history and away
    /// from other devices where the system allows that.
    fn write(&self, text: &str, concealed: bool) -> Result<(), Code>;
}
