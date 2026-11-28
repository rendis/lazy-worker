//! The macOS adapter of `SecretStore`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, SecretStore};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn SecretStore> {
    unsupported::secrets()
}
