use super::Calls;
use crate::platform::{self, Code};

/// Records each text written and whether it was concealed.
#[derive(Default)]
pub struct Clipboard {
    pub written: Calls<(String, bool)>,
}

impl platform::Clipboard for Clipboard {
    fn write(&self, text: &str, concealed: bool) -> Result<(), Code> {
        self.written.push((text.to_owned(), concealed));
        Ok(())
    }
}
