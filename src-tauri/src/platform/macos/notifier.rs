//! The macOS adapter of `Notifier`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, Notifier};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn Notifier> {
    unsupported::notifier()
}
