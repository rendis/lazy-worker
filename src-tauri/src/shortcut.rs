//! Main-thread bindings shared by the launcher and screen annotation shortcuts.
use crate::platform::{self, GlobalShortcut, Purpose, Shortcut, ShortcutConflict, ShortcutRegistration};
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PresetStatus {
    pub shortcut: Shortcut,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict: Option<ShortcutConflict>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ShortcutStatus {
    pub shortcut: Shortcut,
    pub registered: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict: Option<ShortcutConflict>,
    pub presets: Vec<PresetStatus>,
}

pub fn conflicts(a: &Shortcut, b: &Shortcut) -> bool {
    match (a.normalized(), b.normalized()) {
        (Ok(first), Ok(second)) => first.enabled && !first.key.is_empty() && first == second,
        _ => false,
    }
}

#[derive(Default)]
pub struct Binding {
    pub active: Option<Shortcut>,
    registration: Option<Box<dyn ShortcutRegistration>>,
    last_conflict: Option<ShortcutConflict>,
}

impl Binding {
    pub fn registered(&self) -> bool {
        self.registration.is_some()
    }

    /// The keys that the system gave to the app, if any.
    pub fn held(&self) -> Option<Shortcut> {
        self.registration.as_ref().and(self.active.clone())
    }

    pub fn apply(
        &mut self,
        system: &dyn GlobalShortcut,
        purpose: Purpose,
        shortcut: Shortcut,
        callback: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), platform::Code> {
        if self.registered() && self.active.as_ref() == Some(&shortcut) {
            return Ok(());
        }
        // Register before releasing the working shortcut so a conflict leaves it intact.
        let registration = if shortcut.enabled && !shortcut.key.is_empty() {
            match system.register(purpose, &shortcut, Box::new(callback)) {
                Ok(reg) => Some(reg),
                Err(code) => {
                    if !self.registered() {
                        self.last_conflict = Some(if code == platform::SHORTCUT_IN_USE {
                            ShortcutConflict::InUse
                        } else {
                            ShortcutConflict::Unavailable
                        });
                    }
                    return Err(code);
                }
            }
        } else {
            None
        };
        self.registration = registration;
        self.active = Some(shortcut);
        self.last_conflict = None;
        Ok(())
    }

    pub fn status(
        &self,
        system: &dyn GlobalShortcut,
        shortcut: &Shortcut,
        reserved: &Shortcut,
        presets: [Shortcut; 4],
    ) -> Result<Value, platform::Code> {
        let check = |candidate: &Shortcut| {
            if conflicts(candidate, reserved) {
                Some(ShortcutConflict::InUse)
            } else {
                system.check_conflict(candidate)
            }
        };
        let conflict = if shortcut.enabled && !shortcut.key.is_empty() {
            check(shortcut).or(self.last_conflict)
        } else {
            None
        };
        let presets = presets
            .into_iter()
            .map(|preset| PresetStatus {
                conflict: check(&preset),
                shortcut: preset,
            })
            .collect();
        serde_json::to_value(ShortcutStatus {
            shortcut: shortcut.clone(),
            registered: self.registered(),
            conflict,
            presets,
        })
        .map_err(crate::journal::because("workerUnavailable"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{platform::fake::FakeGlobalShortcut, whiteboard::host::default_shortcut};

    /// A default shortcut, also where the person has to turn it on.
    fn on(shortcut: Shortcut) -> Shortcut {
        Shortcut { enabled: true, ..shortcut }
    }

    #[test]
    fn old_preferences_default_to_screen_shortcut_and_custom_keys_survive_reopen() {
        use crate::preferences::Preferences;
        let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.whiteboard_shortcut, default_shortcut());
        prefs.whiteboard_shortcut.key = "w".into();
        let saved = serde_json::to_vec(&prefs).unwrap();
        let restored: Preferences = serde_json::from_slice(&saved).unwrap();
        assert_eq!(restored.whiteboard_shortcut, prefs.whiteboard_shortcut);
        assert_eq!(restored.launcher_shortcut, Shortcut::default());
    }

    #[test]
    fn screen_and_launcher_cannot_claim_each_others_keys() {
        let screen = on(default_shortcut());
        let mut other = Shortcut {
            key: " D ".into(),
            ..screen.clone()
        };
        assert!(conflicts(&screen, &other));
        assert!(conflicts(&other, &screen));
        other.enabled = false;
        assert!(!conflicts(&screen, &other));
        assert!(!conflicts(&on(Shortcut::default()), &screen));
        let os = FakeGlobalShortcut::default();
        let status = Binding::default()
            .status(
                &os,
                &Shortcut::default(),
                &screen,
                std::array::from_fn(|_| screen.clone()),
            )
            .unwrap();
        assert_eq!(status["presets"][0]["conflict"], "inUse");
    }

    #[test]
    fn failed_rebind_preserves_the_working_registration_and_clear_releases_it() {
        let os = FakeGlobalShortcut::default();
        let mut binding = Binding::default();
        binding.apply(&os, Purpose::Launcher, on(default_shortcut()), || {}).unwrap();
        *os.fail_with.lock().unwrap() = Some(platform::SHORTCUT_IN_USE);
        assert_eq!(
            binding.apply(&os, Purpose::Launcher, on(Shortcut::default()), || {}),
            Err(platform::SHORTCUT_IN_USE)
        );
        assert_eq!(binding.active, Some(on(default_shortcut())));
        assert!(binding.registered());
        binding
            .apply(
                &os,
                Purpose::Launcher,
                Shortcut {
                    key: String::new(),
                    ..default_shortcut()
                },
                || {},
            )
            .unwrap();
        assert!(!binding.registered());
    }
}
