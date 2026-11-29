//! The macOS adapter of `Clipboard`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, Clipboard};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn Clipboard> {
    unsupported::clipboard()
}
