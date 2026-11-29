//! The macOS adapter of `Links`: the workspace opens the address in the default browser.

use crate::platform::{self, Code};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};
use std::sync::Arc;

struct Workspace;

pub fn adapter() -> Arc<dyn platform::Links> {
    Arc::new(Workspace)
}

impl platform::Links for Workspace {
    fn open(&self, link: &str) -> Result<(), Code> {
        let url = NSURL::URLWithString(&NSString::from_str(link)).ok_or("openLinkFailed")?;
        if NSWorkspace::sharedWorkspace().openURL(&url) {
            Ok(())
        } else {
            Err("openLinkFailed")
        }
    }
}
