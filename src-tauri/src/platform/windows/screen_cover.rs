//! The Windows adapter of `ScreenCover`. Windows leaves a protected window out of every capture by itself
//! (`WDA_EXCLUDEFROMCAPTURE`, from Windows 10 2004), so there is no signal to watch.

use crate::platform::{screen_cover::Report, Code, ScreenCover, Watching, UNSUPPORTED};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn ScreenCover> {
    Arc::new(Excluded)
}

struct Excluded;

impl ScreenCover for Excluded {
    fn protects_windows(&self) -> bool {
        true
    }

    fn watch(&self, _: Report) -> Result<Box<dyn Watching>, Code> {
        Err(UNSUPPORTED)
    }
}
