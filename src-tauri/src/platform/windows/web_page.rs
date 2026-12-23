//! The Windows adapter of `WebPage`: the shell opens the address in the default browser.

use crate::platform::{web_page::openable, Code, WebPage};
use std::sync::Arc;

const FAILED: Code = "webPageFailed";

pub fn adapter() -> Arc<dyn WebPage> {
    Arc::new(Open)
}

struct Open;

impl WebPage for Open {
    fn open(&self, url: &str) -> Result<(), Code> {
        // Only a web address reaches the shell, which would also start a program or open a file.
        (openable(url) && super::shell::open(url)).then_some(()).ok_or(FAILED)
    }
}
