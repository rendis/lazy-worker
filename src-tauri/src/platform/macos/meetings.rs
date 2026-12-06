//! The macOS adapter of `MeetingSupport`: Apple silicon and macOS 14.2 or later, the first system that gives the
//! audio of another program without the Screen Recording permission (Core Audio process taps).

use crate::platform::{MeetingSupport, Reason, Support};
use std::sync::Arc;

pub fn adapter() -> Arc<dyn MeetingSupport> {
    Arc::new(Macos)
}

struct Macos;

impl MeetingSupport for Macos {
    fn support(&self) -> Support {
        support_of(cfg!(target_arch = "aarch64"), system_version().as_deref())
    }

    /// `hw.memsize`: the physical memory, which the GPU of Apple silicon shares.
    fn memory(&self) -> Option<u64> {
        let mut bytes = 0u64;
        let mut size = std::mem::size_of::<u64>();
        // SAFETY: `bytes` holds the 8 bytes that `hw.memsize` writes, and `size` says so.
        let read = unsafe { libc::sysctlbyname(c"hw.memsize".as_ptr(), (&raw mut bytes).cast(), &mut size, std::ptr::null_mut(), 0) };
        (read == 0 && size == std::mem::size_of::<u64>() && bytes > 0).then_some(bytes)
    }
}

/// `kern.osproductversion`, such as `14.2.1`.
fn system_version() -> Option<String> {
    let name = c"kern.osproductversion";
    let mut size = 0usize;
    // SAFETY: the first call only asks for the size, with a null buffer.
    if unsafe { libc::sysctlbyname(name.as_ptr(), std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) } != 0 || size == 0 {
        return None;
    }
    let mut buffer = vec![0u8; size];
    // SAFETY: the buffer holds `size` bytes, which the call updates with what it wrote.
    if unsafe { libc::sysctlbyname(name.as_ptr(), buffer.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) } != 0 {
        return None;
    }
    buffer.truncate(size);
    while buffer.last() == Some(&0) {
        buffer.pop();
    }
    String::from_utf8(buffer).ok()
}

fn support_of(apple_silicon: bool, version: Option<&str>) -> Support {
    if !apple_silicon {
        return Support::Unsupported(Reason::Processor);
    }
    let mut parts = version.unwrap_or_default().split('.').map(|part| part.parse::<u32>().ok());
    match (parts.next().flatten(), parts.next().flatten().unwrap_or(0)) {
        (Some(major), minor) if (major, minor) >= (14, 2) => Support::Supported,
        _ => Support::Unsupported(Reason::SystemVersion),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meetings_need_apple_silicon_and_macos_14_2() {
        assert_eq!(support_of(true, Some("14.2")), Support::Supported);
        assert_eq!(support_of(true, Some("14.2.1")), Support::Supported);
        assert_eq!(support_of(true, Some("15")), Support::Supported);
        assert_eq!(support_of(true, Some("26.0")), Support::Supported);
        assert_eq!(support_of(true, Some("14.1.2")), Support::Unsupported(Reason::SystemVersion));
        assert_eq!(support_of(true, Some("12.7")), Support::Unsupported(Reason::SystemVersion));
        assert_eq!(support_of(true, None), Support::Unsupported(Reason::SystemVersion));
        assert_eq!(support_of(false, Some("26.0")), Support::Unsupported(Reason::Processor));
    }
}
