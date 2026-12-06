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

    /// A device with room for the full local model.
    fn memory(&self) -> Option<u64> {
        Some(64 << 30)
    }
}
