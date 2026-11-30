//! The macOS adapter of `WebPage`: `/usr/bin/open` with the address, which opens it in the default browser.

use crate::platform::{web_page::openable, Code, WebPage};
use std::sync::Arc;

const FAILED: Code = "webPageFailed";

pub fn adapter() -> Arc<dyn WebPage> {
    Arc::new(Open)
}

struct Open;

impl WebPage for Open {
    fn open(&self, url: &str) -> Result<(), Code> {
        if !openable(url) {
            return Err(FAILED);
        }
        // `--` ends the options, so an address is never read as one.
        let status = crate::spawn::command("/usr/bin/open").arg("--").arg(url).status().map_err(|_| FAILED)?;
        if status.success() {
            Ok(())
        } else {
            Err(FAILED)
        }
    }
}
