//! The macOS adapter of `Processes`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, Processes};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn Processes> {
    unsupported::processes()
}
