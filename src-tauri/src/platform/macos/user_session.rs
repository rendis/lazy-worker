//! The macOS adapter of `UserSession`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, UserSession};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn UserSession> {
    unsupported::user_session()
}
