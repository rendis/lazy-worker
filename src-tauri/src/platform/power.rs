//! Keeping this device awake, and its sleep with the lid closed.

use super::Code;
use serde::Serialize;
use std::path::Path;

/// What a hold keeps awake. A field this system has no meaning for is ignored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeepAwake {
    pub system_idle: bool,
    pub display: bool,
    pub disk: bool,
    pub system_on_charger: bool,
    /// Tells the system the person is active.
    pub user_active: bool,
}

/// A live hold. Dropping it lets the device sleep again, and so does the end of this app.
pub trait AwakeHold: Send {
    /// True while the hold lasts, false once its time is over, and an error when it ended by itself. Ask on every clock
    /// tick: where the system does not follow the charger for a hold, the adapter does it here.
    fn held(&mut self) -> Result<bool, Code>;
}

pub trait Power: Send + Sync {
    /// The fields of `KeepAwake` that mean something here.
    fn supports(&self) -> KeepAwake;
    /// Keeps the device awake as `how` says, for `seconds` or until dropped.
    fn hold(&self, how: &KeepAwake, seconds: Option<u32>) -> Result<Box<dyn AwakeHold>, Code>;
    /// Keeps the device awake as `how` says for `seconds` more, also once this app has ended, while its next run starts.
    /// `lid` is the file that leaves the lid switch on for that run, which takes the file (`lid::Lid`). When it is still
    /// there after that time nobody came for it: the file goes, and the lid sleeps again.
    fn hold_past_exit(&self, _how: &KeepAwake, _seconds: u32, _lid: Option<&Path>) -> Result<(), Code> {
        Err("caffeinateStartFailed")
    }
    /// Whether the charger is connected, or `None` when the system did not say. It can be slow.
    fn on_charger(&self) -> Option<bool>;
    /// Whether the app can keep this device awake with its lid closed.
    fn supports_lid(&self) -> bool;
    fn lid_sleep_disabled(&self) -> bool;
    fn set_lid_sleep_disabled(&self, disabled: bool) -> Result<(), Code>;
    /// True when the app may change lid sleep without a prompt.
    fn lid_authorized(&self) -> bool;
    /// Asks the person once to let the app change lid sleep.
    fn authorize_lid(&self) -> Result<(), Code>;
}
