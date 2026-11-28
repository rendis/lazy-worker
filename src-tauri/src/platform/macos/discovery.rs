//! The macOS adapter of `Discovery`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, Discovery};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn Discovery> {
    unsupported::discovery()
}
