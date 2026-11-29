//! The macOS adapter of `LoginItem`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, LoginItem};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn LoginItem> {
    unsupported::login_item()
}
