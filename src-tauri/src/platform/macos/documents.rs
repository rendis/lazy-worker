//! The macOS adapter of `Documents`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, Documents};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn Documents> {
    unsupported::documents()
}
