//! The Linux adapter of `WebPage`: the default browser of the person.

use crate::platform::{web_page::openable, Code, WebPage};
use gtk::gio::{AppInfo, AppLaunchContext};
use std::sync::Arc;

const FAILED: Code = "webPageFailed";

pub fn adapter() -> Arc<dyn WebPage> {
    Arc::new(Browser)
}

struct Browser;

impl WebPage for Browser {
    fn open(&self, url: &str) -> Result<(), Code> {
        // Only a web address goes on, since GIO also opens files and other apps.
        let opened = openable(url) && AppInfo::launch_default_for_uri(url, AppLaunchContext::NONE).is_ok();
        opened.then_some(()).ok_or(FAILED)
    }
}
