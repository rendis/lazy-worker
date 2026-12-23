//! The Linux adapter of `MeetingAudio`. Nothing records here yet: only the echo canceller is there.

use crate::platform::{echo::EchoCanceller, unix::echo::Aec3, AudioSession, Code, MeetingAudio, UNSUPPORTED};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn MeetingAudio> {
    Arc::new(Desktop)
}

struct Desktop;

impl MeetingAudio for Desktop {
    fn open(&self) -> Result<Box<dyn AudioSession>, Code> {
        Err(UNSUPPORTED)
    }

    fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, Code> {
        Ok(Box::new(Aec3::new()?))
    }
}
