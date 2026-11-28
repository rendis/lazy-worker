//! The macOS adapter of `Power`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, Power};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn Power> {
    unsupported::power()
}
