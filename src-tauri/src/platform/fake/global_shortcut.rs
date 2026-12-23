use super::Calls;
use crate::platform::{Code, GlobalShortcut, Shortcut, ShortcutConflict, ShortcutRegistration};
use std::sync::Mutex;

#[derive(Default)]
pub struct FakeGlobalShortcut {
    pub registered: Calls<Shortcut>,
    pub fail_with: Mutex<Option<Code>>,
    pub conflict: Mutex<Option<ShortcutConflict>>,
}

struct FakeRegistration;
impl ShortcutRegistration for FakeRegistration {}

impl GlobalShortcut for FakeGlobalShortcut {
    fn check_conflict(&self, _: &Shortcut) -> Option<ShortcutConflict> {
        *self.conflict.lock().unwrap()
    }

    fn register(
        &self,
        _: crate::platform::Purpose, shortcut: &Shortcut,
        _on_press: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Box<dyn ShortcutRegistration>, Code> {
        let normalized = shortcut.normalized()?;
        if let Some(code) = *self.fail_with.lock().unwrap() {
            return Err(code);
        }
        self.registered.push(normalized);
        Ok(Box::new(FakeRegistration))
    }
}
