use crate::platform::{self, Support};

/// A device whose support the test sets. It supports meetings by default.
pub struct MeetingSupport(pub Support);

impl Default for MeetingSupport {
    fn default() -> Self {
        Self(Support::Supported)
    }
}

impl platform::MeetingSupport for MeetingSupport {
    fn support(&self) -> Support {
        self.0
    }
}
