//! The macOS adapter of `SshServer`. Not done yet: it answers as the unsupported adapter.

use crate::platform::{unsupported, SshServer};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn SshServer> {
    unsupported::ssh_server()
}
