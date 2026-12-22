//! The macOS adapter of `Jobs`: the process groups of Unix.

use crate::platform::{unix::jobs::Groups, Jobs};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn Jobs> {
    Arc::new(Groups(super::processes::adapter()))
}
