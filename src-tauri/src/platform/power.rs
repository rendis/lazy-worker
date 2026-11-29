//! Keeping this device awake, and its sleep with the lid closed.

use super::Code;

/// What a hold keeps awake. A field this system has no meaning for is ignored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeepAwake {
    pub system_idle: bool,
    pub display: bool,
    pub disk: bool,
    pub system_on_charger: bool,
    /// Tells the system the person is active.
    pub user_active: bool,
}

/// A live hold. Dropping it lets the device sleep again.
pub trait AwakeHold: Send {
    /// True while the hold still works.
    fn held(&mut self) -> Result<bool, Code>;
}

pub trait Power: Send + Sync {
    /// The fields of `KeepAwake` that mean something here.
    fn supports(&self) -> KeepAwake;
    /// Keeps the device awake as `how` says, for `seconds` or until dropped.
    fn hold(&self, how: &KeepAwake, seconds: Option<u64>) -> Result<Box<dyn AwakeHold>, Code>;
    fn on_charger(&self) -> bool;
    fn lid_sleep_disabled(&self) -> bool;
    fn set_lid_sleep_disabled(&self, disabled: bool) -> Result<(), Code>;
    /// True when the app may change lid sleep without a prompt.
    fn lid_authorized(&self) -> bool;
    /// Asks the person once to let the app change lid sleep.
    fn authorize_lid(&self) -> Result<(), Code>;
}
