//! The macOS adapter of `Terminal`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, Terminal};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn Terminal> {
    unsupported::terminal()
}
