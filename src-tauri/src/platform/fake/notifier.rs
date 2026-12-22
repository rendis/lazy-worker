use super::Calls;
use crate::platform::{self, Answer, Notice, OnAnswer, Permission, Sound};
use std::sync::Mutex;

/// A banner the fake got.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Posted {
    pub id: String,
    pub title: String,
    pub body: String,
    pub route: String,
    /// The ids of its buttons.
    pub buttons: Vec<String>,
}

/// Records each banner and sound. `answer` plays what the person does with a banner.
pub struct Notifier {
    pub permission: Mutex<Permission>,
    pub posted: Calls<Posted>,
    pub played: Calls<Sound>,
    pub withdrawn: Calls<String>,
    on_answer: Mutex<Option<OnAnswer>>,
}

impl Default for Notifier {
    fn default() -> Self {
        Self {
            permission: Mutex::new(Permission::Allowed),
            posted: Calls::default(),
            played: Calls::default(),
            withdrawn: Calls::default(),
            on_answer: Mutex::new(None),
        }
    }
}

impl Notifier {
    pub fn answer(&self, id: &str, route: &str, button: Option<&str>) {
        if let Some(on_answer) = self.on_answer.lock().unwrap().as_ref() {
            on_answer(Answer { id: id.to_owned(), route: route.to_owned(), button: button.map(str::to_owned) });
        }
    }
}

impl platform::Notifier for Notifier {
    fn install(&self, on_answer: OnAnswer) {
        *self.on_answer.lock().unwrap() = Some(on_answer);
    }

    fn permission(&self) -> Permission {
        *self.permission.lock().unwrap()
    }

    fn request(&self, answered: Box<dyn Fn() + Send>) {
        answered();
    }

    fn post(&self, notice: &Notice) {
        self.posted.push(Posted {
            id: notice.id.to_owned(),
            title: notice.title.to_owned(),
            body: notice.body.to_owned(),
            route: notice.route.to_owned(),
            buttons: notice.buttons.iter().map(|button| button.id.to_owned()).collect(),
        });
    }

    fn withdraw(&self, id: &str) {
        self.withdrawn.push(id.to_owned());
    }

    fn play(&self, sound: Sound) {
        self.played.push(sound);
    }
}
