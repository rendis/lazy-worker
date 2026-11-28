//! The macOS adapter of `ScreenSharing`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, ScreenSharing};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn ScreenSharing> {
    unsupported::screen()
}
