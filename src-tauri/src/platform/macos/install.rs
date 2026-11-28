//! The macOS adapter of `Install`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, Install};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn Install> {
    unsupported::install()
}
