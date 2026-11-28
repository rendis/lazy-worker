//! The macOS adapter of `DeviceInfo`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, DeviceInfo};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn DeviceInfo> {
    unsupported::device()
}
