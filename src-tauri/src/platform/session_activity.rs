//! What this system says about whether somebody is at the device.

pub trait SessionActivity: Send + Sync {
    /// The screen is locked, or the login window shows.
    fn screen_locked(&self) -> bool;
    /// Seconds since the last keyboard or pointer input of this session.
    fn idle_seconds(&self) -> u64;
}
