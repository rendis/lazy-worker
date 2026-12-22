//! System notifications and sounds.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// The person has not answered yet.
    Undecided,
    Denied,
    Allowed,
    /// The system did not answer in time.
    Unknown,
}

/// A button of a banner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button<'a> {
    pub id: &'a str,
    pub label: &'a str,
}

pub struct Notice<'a> {
    /// The entry of the bell that the banner shows. A second banner with the same id replaces the first.
    pub id: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    /// Where a click on the banner opens the panel.
    pub route: &'a str,
    pub buttons: &'a [Button<'a>],
}

/// What the person did with a banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub id: String,
    pub route: String,
    /// The button, or nothing for a click on the banner itself.
    pub button: Option<String>,
}

/// The sounds the person can choose in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Tink,
    Pop,
    Glass,
}

pub type OnAnswer = Box<dyn Fn(Answer) + Send + Sync>;

pub trait Notifier: Send + Sync {
    /// Sends what the person does with a banner to `on_answer`, and asks for permission once. Call it on the main thread.
    fn install(&self, on_answer: OnAnswer);
    fn permission(&self) -> Permission;
    /// Asks for permission again. `answered` runs when the person answers.
    fn request(&self, answered: Box<dyn Fn() + Send>);
    fn post(&self, notice: &Notice);
    /// Takes a banner back, on the screen or in the list of the system.
    fn withdraw(&self, id: &str);
    /// Call it on the main thread.
    fn play(&self, sound: Sound);
}
