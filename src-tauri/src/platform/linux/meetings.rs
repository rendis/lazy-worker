//! The Linux adapter of `MeetingSupport`. PipeWire gives the audio of another program on every desktop that this app
//! runs on, so only the processor can be in the way.

use crate::platform::{MeetingSupport, Reason, Support};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn MeetingSupport> {
    Arc::new(Desktop)
}

struct Desktop;

impl MeetingSupport for Desktop {
    fn support(&self) -> Support {
        if fast_enough() {
            Support::Supported
        } else {
            Support::Unsupported(Reason::Processor)
        }
    }
}

/// The helpers that run the models are built for processors with AVX2 (x86-64-v3, since 2013). See `build.rs`.
#[cfg(target_arch = "x86_64")]
fn fast_enough() -> bool {
    is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("bmi2") && is_x86_feature_detected!("f16c")
}

#[cfg(not(target_arch = "x86_64"))]
fn fast_enough() -> bool {
    true
}
