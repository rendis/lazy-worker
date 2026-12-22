use super::Calls;
use crate::platform::{self, Code};
use std::{path::PathBuf, sync::Mutex};

/// Records each text written and whether it was concealed. A test puts what a paste finds in
/// `files` and `image`.
#[derive(Default)]
pub struct Clipboard {
    pub written: Calls<(String, bool)>,
    pub files: Mutex<Vec<PathBuf>>,
    pub image: Mutex<Option<Vec<u8>>>,
}

impl platform::Clipboard for Clipboard {
    fn write(&self, text: &str, concealed: bool) -> Result<(), Code> {
        self.written.push((text.to_owned(), concealed));
        Ok(())
    }

    fn pasted_files(&self) -> Vec<PathBuf> {
        self.files.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }

    fn pasted_image_png(&self) -> Option<Vec<u8>> {
        self.image.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }

    fn write_image_png(&self, png: &[u8]) -> Result<(), Code> {
        *self.image.lock().unwrap_or_else(|error| error.into_inner()) = Some(png.to_vec());
        Ok(())
    }
}
