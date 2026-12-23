//! The macOS adapter of `UserSession`: the user database, as on any Unix.

use crate::platform::{unix::user_session::Session, UserSession};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn UserSession> {
    Arc::new(Session::of_this_user())
}
