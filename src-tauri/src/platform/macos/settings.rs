//! The macOS adapter of `SystemSettings`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, SystemSettings};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn SystemSettings> {
    unsupported::settings()
}
