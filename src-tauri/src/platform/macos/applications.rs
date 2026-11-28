//! The macOS adapter of `Applications`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, Applications};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn Applications> {
    unsupported::applications()
}
