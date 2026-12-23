//! The desktop portal (`xdg-desktop-portal`), which asks the person where the desktop wants to ask.
//!
//! A program outside a sandbox says which app it is, once and before anything else, so the desktop keeps the answers
//! under the name of the app. The portal takes the name only when an entry of the desktop has it.

use super::{bus, IDENTIFIER};
use gtk::{
    gio::{DBusConnection, DBusSignalFlags},
    glib::{Error, MainContext, ToVariant, Variant, VariantDict},
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        atomic::{AtomicU32, Ordering},
        OnceLock,
    },
    time::{Duration, Instant},
};

pub const SERVICE: &str = "org.freedesktop.portal.Desktop";
pub const PATH: &str = "/org/freedesktop/portal/desktop";
/// How long the person has to answer a question of the desktop.
pub const PERSON: Duration = Duration::from_secs(120);
/// How often a wait looks at the clock.
const TICK: Duration = Duration::from_millis(50);

/// Why a request gave nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The person closed the question or said no.
    Person,
    /// The person let the app look, and not use the pointer and the keys.
    LookOnly,
    /// The desktop has no such portal, or it failed.
    Portal,
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        eprintln!("lazy-worker: the desktop portal refused: {error}");
        Self::Portal
    }
}

/// One interface of the portal.
pub fn interface(name: &str) -> bus::Object<'_> {
    bus::Object { service: SERVICE, path: PATH, interface: name }
}

/// The bus of the session, on which the portal already knows the app. It is kept, since a session of the portal ends with
/// the connection that opened it.
pub fn bus() -> Result<DBusConnection, Error> {
    static KNOWN: OnceLock<DBusConnection> = OnceLock::new();
    if let Some(bus) = KNOWN.get() {
        return Ok(bus.clone());
    }
    let bus = bus::session()?;
    Ok(KNOWN
        .get_or_init(|| {
            let nothing = VariantDict::new(None).end();
            let app = Variant::tuple_from_iter([IDENTIFIER.to_variant(), nothing]);
            if let Err(error) = interface("org.freedesktop.host.portal.Registry").call(&bus, "Register", Some(&app), "()") {
                eprintln!("The desktop portal does not know this app: {error}");
            }
            bus
        })
        .clone())
}

/// A new name for a request or a session.
pub fn token() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("lw{}_{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Calls a method that answers later, and waits for the answer. `arguments` gets the options, which go in its last place.
/// Not for the main thread: the person may be the one who answers.
pub fn request(name: &str, method: &str, options: VariantDict, arguments: impl FnOnce(Variant) -> Variant, wait: Duration) -> Result<VariantDict, Refusal> {
    request_unless(&|| false, name, method, options, arguments, wait)
}

/// A request that ends without an answer once `useless` says so, and its question goes away.
pub fn request_unless(
    useless: &dyn Fn() -> bool,
    name: &str,
    method: &str,
    options: VariantDict,
    arguments: impl FnOnce(Variant) -> Variant,
    wait: Duration,
) -> Result<VariantDict, Refusal> {
    let bus = bus()?;
    let token = token();
    let sender = bus.unique_name().ok_or(Refusal::Portal)?.trim_start_matches(':').replace('.', "_");
    let path = format!("{PATH}/request/{sender}/{token}");
    options.insert("handle_token", token);
    // The answer comes to a context of this thread alone, which nobody else runs.
    let context = MainContext::new();
    let answer = Rc::new(RefCell::new(None));
    let got = context
        .with_thread_default(|| {
            let kept = answer.clone();
            let heard = bus.signal_subscribe(
                Some(SERVICE),
                Some("org.freedesktop.portal.Request"),
                Some("Response"),
                Some(&path),
                None,
                DBusSignalFlags::NONE,
                move |_, _, _, _, _, response| drop(kept.replace(Some(response.clone()))),
            );
            let called = interface(name).call(&bus, method, Some(&arguments(options.end())), "(o)");
            let until = Instant::now() + wait;
            while called.is_ok() && answer.borrow().is_none() && Instant::now() < until && !useless() {
                if !context.iteration(false) {
                    std::thread::sleep(TICK);
                }
            }
            bus.signal_unsubscribe(heard);
            if called.is_ok() && answer.borrow().is_none() {
                close(&bus, "Request", &path);
            }
            called
        })
        .map_err(|_| Refusal::Portal)?;
    got?;
    let answer = answer.take().ok_or(Refusal::Person)?;
    match answer.child_value(0).get::<u32>() {
        Some(0) => Ok(VariantDict::new(Some(&answer.child_value(1)))),
        Some(1) => Err(Refusal::Person),
        _ => Err(Refusal::Portal),
    }
}

/// Ends a request or a session of the portal.
pub fn close(bus: &DBusConnection, kind: &str, path: &str) {
    let interface = format!("org.freedesktop.portal.{kind}");
    let _ = bus::Object { service: SERVICE, path, interface: &interface }.call(bus, "Close", None, "()");
}

/// Starts a session of an interface and gives its path.
pub fn session(name: &str) -> Result<String, Refusal> {
    let options = VariantDict::new(None);
    options.insert("session_handle_token", token());
    let answer = request(name, "CreateSession", options, |options| Variant::tuple_from_iter([options]), PERSON)?;
    answer.lookup::<String>("session_handle").ok().flatten().ok_or(Refusal::Portal)
}
