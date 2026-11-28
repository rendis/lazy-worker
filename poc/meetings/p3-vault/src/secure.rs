//! Process hardening and key memory: core dumps off, keys locked out of swap
//! and wiped on drop.

use std::sync::atomic::{AtomicUsize, Ordering};
use zeroize::Zeroize;

pub const KEY_LEN: usize = 32;

static MLOCK_OK: AtomicUsize = AtomicUsize::new(0);
static MLOCK_FAILED: AtomicUsize = AtomicUsize::new(0);

/// A 32-byte key on the heap, locked with `mlock`, wiped and unlocked on drop.
pub struct SecretKey(Box<[u8; KEY_LEN]>);

impl SecretKey {
    pub fn zeroed() -> Self {
        let key = Box::new([0u8; KEY_LEN]);
        // SAFETY: the pointer and length describe the boxed array, which does
        // not move while the box lives.
        let rc = unsafe { libc::mlock(key.as_ptr().cast(), KEY_LEN) };
        if rc == 0 {
            MLOCK_OK.fetch_add(1, Ordering::Relaxed);
        } else {
            MLOCK_FAILED.fetch_add(1, Ordering::Relaxed);
        }
        SecretKey(key)
    }

    pub fn random() -> Self {
        let mut key = Self::zeroed();
        crate::crypto::random(key.0.as_mut_slice());
        key
    }

    pub fn from_slice(bytes: &[u8]) -> Self {
        let mut key = Self::zeroed();
        key.0.copy_from_slice(bytes);
        key
    }

    pub fn bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    pub fn bytes_mut(&mut self) -> &mut [u8; KEY_LEN] {
        &mut self.0
    }
}

impl Drop for SecretKey {
    fn drop(&mut self) {
        self.0.zeroize();
        // SAFETY: same region that was locked in `zeroed`.
        unsafe { libc::munlock(self.0.as_ptr().cast(), KEY_LEN) };
    }
}

pub struct Hardening {
    pub core_before: (u64, u64),
    pub core_after: (u64, u64),
    pub memlock: (u64, u64),
}

fn limit(resource: libc::c_int) -> (u64, u64) {
    let mut rl = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: rl is a valid out pointer.
    unsafe { libc::getrlimit(resource, &mut rl) };
    (rl.rlim_cur, rl.rlim_max)
}

/// Turn off core dumps for this process. Call first in `main`.
pub fn harden() -> Hardening {
    let core_before = limit(libc::RLIMIT_CORE);
    let zero = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: zero is a valid rlimit.
    let rc = unsafe { libc::setrlimit(libc::RLIMIT_CORE, &zero) };
    assert_eq!(rc, 0, "setrlimit(RLIMIT_CORE, 0) failed");
    Hardening {
        core_before,
        core_after: limit(libc::RLIMIT_CORE),
        memlock: limit(libc::RLIMIT_MEMLOCK),
    }
}

pub fn mlock_counts() -> (usize, usize) {
    (MLOCK_OK.load(Ordering::Relaxed), MLOCK_FAILED.load(Ordering::Relaxed))
}
