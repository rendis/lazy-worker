//! The macOS adapter of `Jobs`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, Jobs};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn Jobs> {
    unsupported::jobs()
}
