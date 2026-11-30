use super::Calls;
use crate::platform::{self, Code, UNSUPPORTED};

/// Records each page it would open.
#[derive(Default)]
pub struct WebPage {
    pub opened: Calls<String>,
}

impl platform::WebPage for WebPage {
    fn open(&self, url: &str) -> Result<(), Code> {
        if !platform::web_page::openable(url) {
            return Err(UNSUPPORTED);
        }
        self.opened.push(url.to_owned());
        Ok(())
    }
}
