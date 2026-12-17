use super::Calls;
use crate::platform::{Code, LauncherWindow as LauncherWindowTrait, Look, Native};

#[derive(Clone, Debug, PartialEq)]
pub enum LauncherCall {
    Dress,
    Show(f64, f64),
    Resize(f64),
    Hide(bool),
    Restore,
}

#[derive(Default)]
pub struct LauncherWindow {
    pub calls: Calls<LauncherCall>,
}

impl LauncherWindowTrait for LauncherWindow {
    fn dress(&self, _: Native) -> Result<Look, Code> {
        self.calls.push(LauncherCall::Dress);
        Ok(Look::Plain)
    }

    fn show(&self, _: Native, width: f64, height: f64) -> Result<(), Code> {
        self.calls.push(LauncherCall::Show(width, height));
        Ok(())
    }

    fn resize(&self, _: Native, height: f64) -> Result<(), Code> {
        self.calls.push(LauncherCall::Resize(height));
        Ok(())
    }

    fn hide(&self, _: Native, restore_previous: bool) -> Result<(), Code> {
        self.calls.push(LauncherCall::Hide(restore_previous));
        Ok(())
    }

    fn restore(&self, _: Native) -> Result<(), Code> {
        self.calls.push(LauncherCall::Restore);
        Ok(())
    }
}
