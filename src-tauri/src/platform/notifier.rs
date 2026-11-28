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

pub struct Notice<'a> {
    /// The entry of the bell that the banner shows.
    pub id: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    /// Where a click on the banner opens the panel.
    pub route: &'a str,
}

/// The sounds the person can choose in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Tink,
    Pop,
    Glass,
}

/// Gets the entry id and the route of a banner the person clicked.
pub type OnClick = Box<dyn Fn(Option<String>, String) + Send + Sync>;

pub trait Notifier: Send + Sync {
    /// Routes clicks on banners to `on_click` and asks for permission once.
    fn install(&self, on_click: OnClick);
    fn permission(&self) -> Permission;
    /// Asks for permission again. `answered` runs when the person answers.
    fn request(&self, answered: Box<dyn FnOnce() + Send>);
    fn post(&self, notice: &Notice);
    fn play(&self, sound: Sound);
}
