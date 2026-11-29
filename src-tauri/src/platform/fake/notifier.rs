use super::Calls;
use crate::platform::{self, Notice, OnClick, Permission, Sound};
use std::sync::Mutex;

/// A banner the fake got.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Posted {
    pub id: String,
    pub title: String,
    pub body: String,
    pub route: String,
}

/// Records each banner and sound. `click` plays a click of the person on a banner.
pub struct Notifier {
    pub permission: Mutex<Permission>,
    pub posted: Calls<Posted>,
    pub played: Calls<Sound>,
    on_click: Mutex<Option<OnClick>>,
}

impl Default for Notifier {
    fn default() -> Self {
        Self {
            permission: Mutex::new(Permission::Allowed),
            posted: Calls::default(),
            played: Calls::default(),
            on_click: Mutex::new(None),
        }
    }
}

impl Notifier {
    pub fn click(&self, id: Option<&str>, route: &str) {
        if let Some(on_click) = self.on_click.lock().unwrap().as_ref() {
            on_click(id.map(str::to_owned), route.to_owned());
        }
    }
}

impl platform::Notifier for Notifier {
    fn install(&self, on_click: OnClick) {
        *self.on_click.lock().unwrap() = Some(on_click);
    }

    fn permission(&self) -> Permission {
        *self.permission.lock().unwrap()
    }

    fn request(&self, answered: Box<dyn FnOnce() + Send>) {
        answered();
    }

    fn post(&self, notice: &Notice) {
        self.posted.push(Posted {
            id: notice.id.to_owned(),
            title: notice.title.to_owned(),
            body: notice.body.to_owned(),
            route: notice.route.to_owned(),
        });
    }

    fn play(&self, sound: Sound) {
        self.played.push(sound);
    }
}
