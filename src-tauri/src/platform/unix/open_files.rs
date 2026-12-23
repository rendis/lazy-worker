//! How many files this process may hold open.

/// Open files that the app asks for. Each stream of a link holds several: its two ends, their copies, and the socket
/// of its target.
const OPEN_FILES: libc::rlim_t = 8192;

/// The test process raises the limit before its first test, as the app does before its first link.
/// The limit belongs to the whole process, so without this a test that opens hundreds of sockets
/// passes or fails by whether another test raised it first: a terminal of macOS starts with 256.
#[cfg(all(test, target_os = "macos"))]
#[used]
#[link_section = "__DATA,__mod_init_func"]
static RAISE_BEFORE_TESTS: extern "C" fn() = {
    extern "C" fn raise() {
        raise_open_files();
    }
    raise
};

/// Raises how many files this process may hold open, once, before any stream. macOS starts an app with
/// 256, which a desktop app that opens dozens of connections at once uses up: past it no socket opens,
/// and every new connection fails at once. The hard limit of the system stays as it is.
pub fn raise_open_files() {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: both calls take a pointer to a live `rlimit`.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
            return;
        }
        let wanted = OPEN_FILES.min(limit.rlim_max);
        if limit.rlim_cur < wanted {
            limit.rlim_cur = wanted;
            libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_may_hold_thousands_of_files_open_after_the_raise() {
        raise_open_files();
        let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: a pointer to a live `rlimit`.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) }, 0);
        assert!(limit.rlim_cur >= OPEN_FILES.min(limit.rlim_max), "{}", limit.rlim_cur);
    }
}
