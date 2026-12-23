//! A session of the desktop portal: the pointer and the keys of the desktop, with its picture when it is asked for, which
//! the desktop asks the person once and gives a word that opens the next session without a question; or the picture of one
//! window, which the person chooses each time.

use super::{
    bus,
    input::Input,
    main_thread,
    portal::{self, Refusal},
    posted, IDENTIFIER,
};
use crate::platform::{open_private, unix::files};
use gtk::{
    gio::{self, prelude::*, DBusCallFlags, DBusSignalFlags, SignalSubscriptionId, UnixFDList},
    glib::{variant::ObjectPath, ToVariant, Variant, VariantDict, VariantTy},
};
use std::{
    fs,
    io::Write,
    os::fd::{FromRawFd, OwnedFd},
    path::PathBuf,
    time::Duration,
};

const REMOTE_DESKTOP: &str = "org.freedesktop.portal.RemoteDesktop";
const SCREEN_CAST: &str = "org.freedesktop.portal.ScreenCast";
/// How long the desktop has to open a session that the person already allowed. A longer wait is a question to them.
pub const REMEMBERED: Duration = Duration::from_secs(5);
const UNTIL_REVOKED: u32 = 2;
const MONITOR: u32 = 1;
/// The pointer comes apart from the picture.
const POINTER_APART: u32 = 4;
const WINDOW: u32 = 2;
/// A screen that is there only for the session.
const VIRTUAL: u32 = 4;
const NO_POINTER: u32 = 1;

/// What a session controls.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Controls {
    Pointer,
    /// The pointer and the keys, with the picture of a screen.
    Screen,
    /// The pointer and the keys, on a screen that the desktop makes for this session.
    OwnScreen,
}

impl Controls {
    fn devices(self) -> u32 {
        match self {
            Self::Pointer => 2,
            Self::Screen | Self::OwnScreen => 1 | 2,
        }
    }

    /// The kind of the source that the session shows, and how the pointer comes with it.
    fn shows(self) -> Option<(u32, u32)> {
        match self {
            Self::Pointer => None,
            Self::Screen => Some((MONITOR, POINTER_APART)),
            Self::OwnScreen => Some((VIRTUAL, NO_POINTER)),
        }
    }
}

/// The word that opens a session again without a question, in a private file. The desktop gives a new one each time.
pub struct Permission(PathBuf);

impl Permission {
    pub fn named(name: &str) -> Option<Self> {
        Some(Self(files::config_root()?.join(IDENTIFIER).join(name)))
    }

    fn word(&self) -> Option<String> {
        fs::read_to_string(&self.0).ok().filter(|word| !word.is_empty())
    }

    pub fn given(&self) -> bool {
        self.word().is_some()
    }

    pub fn forget(&self) {
        let _ = fs::remove_file(&self.0);
    }

    fn keep(&self, word: Option<String>) {
        self.forget();
        if let Some(word) = word {
            let _ = open_private(&self.0, true).and_then(|mut file| file.write_all(word.as_bytes()));
        }
    }
}

/// The screen or the window that a session shows.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    pub node: u32,
    /// The size of a screen as the pointer counts, which is smaller than the picture on a screen with a scale.
    pub size: Option<(i32, i32)>,
}

/// It ends when it drops.
pub struct Session {
    path: String,
    pub shown: Option<Shown>,
    heard: Option<SignalSubscriptionId>,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Ok(bus) = portal::bus() {
            if let Some(heard) = self.heard.take() {
                bus.signal_unsubscribe(heard);
            }
            portal::close(&bus, "Session", &self.path);
        }
    }
}

/// Whether the desktop can make a screen for a session.
pub fn makes_screens() -> bool {
    let kinds = || portal::interface(SCREEN_CAST).property(&portal::bus().ok()?, "AvailableSourceTypes").ok()?.get::<u32>();
    kinds().is_some_and(|kinds| kinds & VIRTUAL != 0)
}

impl Session {
    /// Opens a session, waiting `wait` for the person. Not for the main thread.
    pub fn open(permission: &Permission, controls: Controls, wait: Duration) -> Result<Self, Refusal> {
        let mut session = Self { path: portal::session(REMOTE_DESKTOP)?, shown: None, heard: None };
        let path = session.object()?;
        let with = |options| Variant::tuple_from_iter([path.clone(), options]);
        let options = VariantDict::new(None);
        options.insert("types", controls.devices());
        options.insert("persist_mode", UNTIL_REVOKED);
        if let Some(word) = permission.word() {
            options.insert("restore_token", word);
        }
        portal::request(REMOTE_DESKTOP, "SelectDevices", options, with, REMEMBERED)?;
        if let Some((source, pointer)) = controls.shows() {
            let options = VariantDict::new(None);
            options.insert("types", source);
            options.insert("cursor_mode", pointer);
            portal::request(SCREEN_CAST, "SelectSources", options, with, REMEMBERED)?;
        }
        let start = |options| Variant::tuple_from_iter([path.clone(), "".to_variant(), options]);
        let answer = portal::request(REMOTE_DESKTOP, "Start", VariantDict::new(None), start, wait)?;
        let given = answer.lookup::<u32>("devices").ok().flatten().unwrap_or(0);
        if given & controls.devices() != controls.devices() {
            permission.forget();
            return Err(Refusal::LookOnly);
        }
        permission.keep(answer.lookup("restore_token").ok().flatten());
        if controls.shows().is_some() {
            session.shown = Some(shown(&answer).ok_or(Refusal::Portal)?);
        }
        Ok(session)
    }

    /// Lets the person choose a window to look at, until `useless` says that nobody waits for it. Not for the main thread.
    pub fn choose_window(useless: &dyn Fn() -> bool) -> Result<Self, Refusal> {
        let mut session = Self { path: portal::session(SCREEN_CAST)?, shown: None, heard: None };
        let path = session.object()?;
        let options = VariantDict::new(None);
        options.insert("types", WINDOW);
        options.insert("cursor_mode", NO_POINTER);
        portal::request(SCREEN_CAST, "SelectSources", options, |options| Variant::tuple_from_iter([path.clone(), options]), REMEMBERED)?;
        let start = |options| Variant::tuple_from_iter([path.clone(), "".to_variant(), options]);
        let answer = portal::request_unless(useless, SCREEN_CAST, "Start", VariantDict::new(None), start, portal::PERSON)?;
        session.shown = Some(shown(&answer).ok_or(Refusal::Portal)?);
        Ok(session)
    }

    /// Hears, on the main thread, when the desktop ends the session: the person stopped it there, or the screen locked.
    pub fn on_end(&mut self, ended: impl Fn() + Send + 'static) -> Result<(), Refusal> {
        let (bus, path) = (portal::bus()?, self.path.clone());
        self.heard = main_thread::run(move || {
            bus.signal_subscribe(
                Some(portal::SERVICE),
                Some("org.freedesktop.portal.Session"),
                Some("Closed"),
                Some(&path),
                None,
                DBusSignalFlags::NONE,
                move |_, _, _, _, _, _| ended(),
            )
        });
        Ok(())
    }

    fn object(&self) -> Result<Variant, Refusal> {
        Ok(ObjectPath::try_from(self.path.clone()).map_err(|_| Refusal::Portal)?.to_variant())
    }

    /// Sends one input, which every program of ours then knows as ours.
    fn notify(&self, method: &str, arguments: impl IntoIterator<Item = Variant>) -> Result<(), Refusal> {
        posted::mark();
        let head = [self.object()?, VariantDict::new(None).end()];
        let arguments = Variant::tuple_from_iter(head.into_iter().chain(arguments));
        portal::interface(REMOTE_DESKTOP).call(&portal::bus()?, method, Some(&arguments), "()")?;
        Ok(())
    }

    /// Moves the pointer from where it is.
    pub fn move_by(&self, x: f64, y: f64) -> Result<(), Refusal> {
        self.notify("NotifyPointerMotion", [x.to_variant(), y.to_variant()])
    }

    /// Moves the pointer to a point of the shown screen.
    pub fn move_to(&self, x: f64, y: f64) -> Result<(), Refusal> {
        let node = self.shown.ok_or(Refusal::Portal)?.node;
        self.notify("NotifyPointerMotionAbsolute", [node.to_variant(), x.to_variant(), y.to_variant()])
    }

    /// A button by its number in Linux.
    pub fn button(&self, button: i32, down: bool) -> Result<(), Refusal> {
        self.notify("NotifyPointerButton", [button.to_variant(), u32::from(down).to_variant()])
    }

    /// Turns the wheel.
    pub fn scroll(&self, sideways: bool, steps: i32) -> Result<(), Refusal> {
        self.notify("NotifyPointerAxisDiscrete", [u32::from(sideways).to_variant(), steps.to_variant()])
    }

    /// A key by its symbol of X.
    pub fn key(&self, symbol: i32, down: bool) -> Result<(), Refusal> {
        self.notify("NotifyKeyboardKeysym", [symbol.to_variant(), u32::from(down).to_variant()])
    }

    /// The way to the pictures of the session.
    pub fn pictures(&self) -> Result<OwnedFd, Refusal> {
        self.way(SCREEN_CAST, "OpenPipeWireRemote")
    }

    /// The pointer and the keys of the session, on a screen that was made for it with this size.
    pub fn input(&self, size: (u32, u32)) -> Result<Input, Refusal> {
        Input::open(self.way(REMOTE_DESKTOP, "ConnectToEIS")?, size).map_err(|error| {
            eprintln!("lazy-worker: the desktop takes no input: {error}");
            Refusal::Portal
        })
    }

    fn way(&self, interface: &str, method: &str) -> Result<OwnedFd, Refusal> {
        let arguments = Variant::tuple_from_iter([self.object()?, VariantDict::new(None).end()]);
        let (answer, files) = portal::bus()?.call_with_unix_fd_list_sync(
            Some(portal::SERVICE),
            portal::PATH,
            interface,
            method,
            Some(&arguments),
            Some(VariantTy::new("(h)").expect("a fixed type")),
            DBusCallFlags::NONE,
            i32::try_from(bus::SOON.as_millis()).unwrap_or(i32::MAX),
            UnixFDList::NONE,
            gio::Cancellable::NONE,
        )?;
        let index = answer.child_value(0).get::<gtk::glib::variant::Handle>().map_or(0, |handle| handle.0);
        let file = files.get(index)?;
        // SAFETY: `get` gives a copy of its own, which nobody else closes.
        Ok(unsafe { OwnedFd::from_raw_fd(file) })
    }
}

/// The first stream of an answer: `a(ua{sv})`.
fn shown(answer: &VariantDict) -> Option<Shown> {
    let streams = answer.lookup_value("streams", None)?;
    let first = (streams.n_children() > 0).then(|| streams.child_value(0))?;
    let size = VariantDict::new(Some(&first.child_value(1))).lookup("size").ok().flatten();
    Some(Shown { node: first.child_value(0).get()?, size })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_an_answer_shows_is_its_first_stream() {
        let stream = |node: u32, size: Option<(i32, i32)>| {
            let properties = VariantDict::new(None);
            if let Some(size) = size {
                properties.insert("size", size);
            }
            Variant::tuple_from_iter([node.to_variant(), properties.end()])
        };
        let answer = |streams: Vec<Variant>| {
            let answer = VariantDict::new(None);
            answer.insert_value("streams", &Variant::array_from_iter_with_type(VariantTy::new("(ua{sv})").unwrap(), streams));
            answer
        };
        let found = shown(&answer(vec![stream(7, Some((1280, 800))), stream(9, Some((800, 600)))])).unwrap();
        assert_eq!((found.node, found.size), (7, Some((1280, 800))));
        assert!(shown(&answer(vec![])).is_none());
        assert_eq!(shown(&answer(vec![stream(7, None)])).unwrap().size, None);
        assert!(shown(&VariantDict::new(None)).is_none());
    }
}
