//! The system clipboard.

use super::Code;
use std::path::PathBuf;

pub trait Clipboard: Send + Sync {
    /// Puts `text` on the clipboard. A concealed text stays out of clipboard history and away
    /// from other devices where the system allows that.
    fn write(&self, text: &str, concealed: bool) -> Result<(), Code>;

    /// The files and folders that the person copied, as absolute paths in their order. Empty when
    /// the clipboard holds none.
    fn pasted_files(&self) -> Vec<PathBuf>;

    /// A picture that the person copied, as PNG data. Nothing when the clipboard holds files or
    /// text: a copy of text, such as cells of a table, often carries a picture of itself too.
    fn pasted_image_png(&self) -> Option<Vec<u8>>;

    /// Places a PNG image directly onto the system clipboard.
    fn write_image_png(&self, png: &[u8]) -> Result<(), Code>;
}
