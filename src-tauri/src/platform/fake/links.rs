use super::Calls;
use crate::platform::{self, Code};

/// Records each link opened.
#[derive(Default)]
pub struct Links {
    pub opened: Calls<String>,
}

impl platform::Links for Links {
    fn open(&self, link: &str) -> Result<(), Code> {
        self.opened.push(link.to_owned());
        Ok(())
    }
}
