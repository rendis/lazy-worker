//! The end of a mirror at the device that has the app: a screen that the desktop makes for it, the windows of the app on
//! it, its picture on the wire and the input that comes back.

use super::{
    super::{applications, device_info, input::Input, main_thread, portal::{self, Refusal}, posted, remote_desktop::{Controls, Permission, Session, REMEMBERED}, screencast::{Screencast, Seen}, session_activity},
    badges,
    keys::{self, Keys, Way},
    pace::{self, Here, Pace},
    permission,
    video::{Encoded, Encoder, Failed, Picture},
    windows::{self, News, Windows},
    wire::{self, Kind, Wire},
};
use crate::platform::{unix::mirror_process::{EXIT_FAILED, EXIT_NOT_ALLOWED, EXIT_UNSUPPORTED}, MirrorSize};
use gtk::{gdk, gio, glib, prelude::*};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs::File,
    path::Path,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const RATE: u32 = 60;
/// How long the app has to show a window.
const OPENING: Duration = Duration::from_secs(30);
/// How long an app may have no window before the mirror ends: one closes and another opens.
const NO_WINDOW: Duration = Duration::from_secs(3);
/// How long the desktop has to make a screen.
const SCREEN: Duration = Duration::from_secs(5);
const LOOK: Duration = Duration::from_millis(250);
/// The last picture of a change keeps the quality of the rush, so it goes again a few times once nothing changes.
const REFINE: Duration = Duration::from_millis(70);
const REFINED: u8 = 4;
/// The bytes a second that a wheel of a mouse and a trackpad count alike: one step of a wheel is ten points.
const WHEEL_STEP: f64 = 10.0;
/// The side of the icon on the wire. The viewer takes no larger one.
const ICON: u32 = 256;

enum Event {
    Message(Kind, Vec<u8>),
    /// There is a new picture.
    Picture,
    Encoded(Encoded),
    Windows(News),
    /// The count that waits in the app, or that none does.
    Badge(Option<String>),
    /// The other end left, or the app asked this program to end.
    Leave,
    /// The desktop ended the screen, or its picture.
    Stopped,
}

/// Why a mirror did not open or ended, for the log, with the exit code that says it to the app.
struct End(i32, String);

impl From<Failed> for End {
    fn from(error: Failed) -> Self {
        Self(EXIT_FAILED, error.to_string())
    }
}

impl From<glib::Error> for End {
    fn from(error: glib::Error) -> Self {
        Self(EXIT_FAILED, error.message().to_owned())
    }
}

/// Runs until the mirror ends, and gives its exit code. For the main thread.
pub fn run(app: &str, entry: &Path, size: MirrorSize) -> i32 {
    let wire = match Wire::open() {
        Ok(wire) => wire,
        Err(error) => {
            eprintln!("mirror: {error}");
            return EXIT_FAILED;
        }
    };
    // The portal takes the name of the app only before GTK speaks with it.
    let _ = portal::bus();
    if gtk::init().is_err() {
        eprintln!("mirror: no desktop");
        return EXIT_UNSUPPORTED;
    }
    // The pointer moves by itself when a screen comes or goes, as the one of another mirror does.
    if let Some(screens) = gdk::Screen::default() {
        screens.connect_monitors_changed(|_| posted::mark());
    }
    let (sender, events) = mpsc::channel();
    let leave = sender.clone();
    glib::unix_signal_add(libc::SIGTERM, move || {
        let _ = leave.send(Event::Leave);
        glib::ControlFlow::Continue
    });
    let heard = sender.clone();
    thread::spawn(move || {
        wire::listen(|kind, body| drop(heard.send(Event::Message(kind, body))));
        let _ = heard.send(Event::Leave);
    });
    let (app, entry) = (app.to_owned(), entry.to_owned());
    thread::spawn(move || {
        let End(code, why) = match open(&app, &entry, size, &wire, sender, &events) {
            Ok(mut host) => {
                let end = host.serve(&events);
                host.let_go();
                end
            }
            Err(end) => end,
        };
        eprintln!("mirror: {why}");
        wire.flush(Duration::from_secs(1));
        std::process::exit(code);
    });
    gtk::main();
    EXIT_FAILED
}

/// Waits for the event that `wanted` takes, and answers what it made of it. The other end may leave meanwhile.
fn wait<T>(events: &Receiver<Event>, limit: Duration, mut wanted: impl FnMut(Event) -> Option<T>) -> Result<Option<T>, End> {
    let until = Instant::now() + limit;
    loop {
        match events.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Event::Leave) | Err(RecvTimeoutError::Disconnected) => return Err(End(0, "the other end left".into())),
            Ok(event) => {
                if let Some(found) = wanted(event) {
                    return Ok(Some(found));
                }
            }
            Err(RecvTimeoutError::Timeout) => return Ok(None),
        }
    }
}

/// Opens the app from its entry.
fn launch(entry: &Path) -> Result<(), End> {
    let entry = entry.to_owned();
    let started = main_thread::run(move || {
        // What the app prints is of nobody here, and what it reads is not the wire.
        let app = gio::DesktopAppInfo::from_filename(&entry).ok_or("no such app")?;
        let nowhere = || File::options().read(true).write(true).open("/dev/null").map_err(|_| "no /dev/null");
        app.launch_uris_as_manager_with_fds(&[], gio::AppLaunchContext::NONE, glib::SpawnFlags::SEARCH_PATH, None, None, &mut nowhere()?, &mut nowhere()?, &mut nowhere()?)
            .map_err(|_| "the app did not open")
    });
    started.unwrap_or(Err("the desktop does not answer")).map_err(|why| End(EXIT_FAILED, why.into()))
}

type Latest = Arc<Mutex<Option<Arc<Picture>>>>;

fn open(app: &str, entry: &Path, size: MirrorSize, wire: &Wire, sender: Sender<Event>, events: &Receiver<Event>) -> Result<Host, End> {
    let permission = permission().ok_or_else(|| End(EXIT_UNSUPPORTED, "no folder of the person".into()))?;
    if !windows::running() || !permission.given() {
        return Err(End(EXIT_NOT_ALLOWED, "the person here has not allowed it".into()));
    }
    // One mirror opens at a time: the word that opens a session works once, and the new screen is known by being new.
    let turn = super::turn().map_err(|error| End(EXIT_FAILED, error.to_string()))?;
    let known = windows::made_screens()?;
    let mut session = open_session(&permission)?;
    let ended = sender.clone();
    let _ = session.on_end(move || drop(ended.send(Event::Stopped)));
    let latest = Latest::default();
    let (kept, told) = (latest.clone(), sender.clone());
    let node = session.shown.ok_or_else(|| End(EXIT_FAILED, "no screen".into()))?.node;
    let remote = session.pictures().map_err(|_| End(EXIT_FAILED, "no pictures".into()))?;
    let capture = Screencast::start(remote, node, RATE, Some((size.width, size.height)), move |seen| match seen {
        Seen::Picture { width, height, stride, pixels } => {
            let row = width as usize * 4;
            let pixels = pixels.chunks(stride).take(height as usize).flat_map(|line| &line[..row]).copied().collect();
            *kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(Picture { width, height, pixels }));
            let _ = told.send(Event::Picture);
        }
        Seen::Pointer(_) => {}
        Seen::Ended => drop(told.send(Event::Stopped)),
    })
    .map_err(|code| End(EXIT_FAILED, code.into()))?;
    let until = Instant::now() + SCREEN;
    let screen = loop {
        if let Some(made) = windows::made_screens()?.difference(&known).next() {
            break made.clone();
        }
        if Instant::now() > until {
            return Err(End(EXIT_FAILED, "the desktop made no screen".into()));
        }
        wait(events, Duration::from_millis(50), |_| None::<()>)?;
    };
    // The area of the screen is there once the screen is.
    let input = session.input((size.width, size.height)).map_err(|_| End(EXIT_FAILED, "no pointer and no keys".into()))?;
    drop(turn);

    let news = sender.clone();
    let windows = Windows::of(app, screen, move |told| drop(news.send(Event::Windows(told))))?;
    let mut host = Host::new(wire.clone(), Shown { session, input, capture, latest, size }, windows, sender, super::runs_commands(app));
    if !host.windows.take()? {
        launch(entry)?;
        let came = wait(events, OPENING, |event| match event {
            Event::Windows(News::Any(true)) => Some(()),
            _ => None,
        })?;
        came.ok_or_else(|| End(EXIT_FAILED, "the app has no window".into()))?;
    }
    host.focused = host.windows.front();
    host.connect(entry)?;
    let (own, told) = (app.to_owned(), host.sender.clone());
    badges::listen(move |app, count| {
        if app == own {
            let _ = told.send(Event::Badge(count));
        }
    });
    Ok(host)
}

fn open_session(permission: &Permission) -> Result<Session, End> {
    Session::open(permission, Controls::OwnScreen, REMEMBERED).map_err(|refusal| {
        // The desktop asks again when the person took the permission back.
        if refusal != Refusal::Portal {
            permission.forget();
        }
        End(EXIT_NOT_ALLOWED, format!("the desktop does not give a screen: {refusal:?}"))
    })
}

/// The screen that was made for the app: what it shows, and the way in.
struct Shown {
    session: Session,
    input: Input,
    capture: Screencast,
    latest: Latest,
    size: MirrorSize,
}

struct Host {
    wire: Wire,
    windows: Windows,
    _capture: Screencast,
    _session: Session,
    input: Input,
    latest: Latest,
    sender: Sender<Event>,
    size: MirrorSize,
    encoder: Option<Encoder>,
    pace: Pace,
    /// The next picture must need nothing before it.
    whole: bool,
    refined: u8,
    encoded: Instant,
    /// The person here is using the device: the windows went back to them and the viewer waits.
    paused: bool,
    /// The keys go to a window of the app.
    focused: bool,
    /// What the keys of the viewer mean here.
    typed: Keys,
    terminal: bool,
    here: Here,
    /// The window of the viewer cannot be seen since then.
    hidden: Option<Instant>,
    /// Someone used or looked at the viewer.
    used: Instant,
    close_after: u32,
    reads_reason: bool,
    reads_badge: bool,
    no_window: Option<Instant>,
    keys: BTreeSet<u32>,
    buttons: BTreeSet<u32>,
}

impl Host {
    fn new(wire: Wire, shown: Shown, windows: Windows, sender: Sender<Event>, terminal: bool) -> Self {
        let Shown { session, input, capture, latest, size } = shown;
        let now = Instant::now();
        Self {
            wire,
            windows,
            _capture: capture,
            _session: session,
            input,
            latest,
            sender,
            size,
            encoder: None,
            pace: Pace::default(),
            whole: true,
            refined: 0,
            encoded: now,
            paused: false,
            focused: false,
            typed: Keys::default(),
            terminal,
            here: Here::default(),
            hidden: None,
            used: now,
            close_after: 0,
            reads_reason: false,
            reads_badge: false,
            no_window: None,
            keys: BTreeSet::new(),
            buttons: BTreeSet::new(),
        }
    }

    /// The app is there: the viewer hears its size, its name and its icon, and gets the picture at once.
    fn connect(&mut self, entry: &Path) -> Result<(), End> {
        self.used = Instant::now();
        self.wire.json(Kind::Geometry, &json!({ "w": f64::from(self.size.width), "h": f64::from(self.size.height) }));
        let path = entry.to_owned();
        let name = main_thread::run(move || gio::DesktopAppInfo::from_filename(path).map(|entry| entry.display_name().to_string())).flatten();
        let about = json!({
            "name": name.unwrap_or_default(),
            "device": device_info::adapter().name().unwrap_or_default(),
            "system": "linux",
            "terminal": self.terminal,
        })
        .to_string();
        let mut body = (about.len() as u32).to_be_bytes().to_vec();
        body.extend(about.as_bytes());
        body.extend(applications::adapter().icon_png(entry, ICON).unwrap_or_default());
        self.wire.send(Kind::Info, &body);
        eprintln!("mirror: viewer ready");
        self.encode(false)
    }

    fn serve(&mut self, events: &Receiver<Event>) -> End {
        let start = Instant::now();
        let (mut pulse, mut look) = (start, start);
        loop {
            let event = events.recv_timeout((pulse + wire::PULSE).saturating_duration_since(Instant::now()));
            let served = match event {
                Ok(Event::Leave) | Err(RecvTimeoutError::Disconnected) => return End(0, "the other end left".into()),
                Ok(Event::Stopped) => return End(EXIT_FAILED, "the desktop ended the screen".into()),
                Ok(Event::Picture) => {
                    self.refined = 0;
                    self.encode(false)
                }
                Ok(Event::Encoded(one)) => self.send(&one),
                Ok(Event::Windows(news)) => self.news(news),
                Ok(Event::Badge(count)) => {
                    if self.reads_badge {
                        self.wire.send(Kind::Badge, count.unwrap_or_default().as_bytes());
                    }
                    Ok(())
                }
                Ok(Event::Message(kind, body)) => self.message(kind, body),
                Err(RecvTimeoutError::Timeout) => Ok(()),
            };
            if let Err(end) = served {
                return end;
            }
            let now = Instant::now();
            if now - pulse >= wire::PULSE {
                pulse = now;
                self.wire.send(Kind::Pulse, &nanos(start).to_be_bytes());
                if self.refined < REFINED && now - self.encoded > REFINE {
                    self.refined += 1;
                    if let Err(end) = self.encode(false) {
                        return end;
                    }
                }
            }
            if now - look >= LOOK {
                look = now;
                if let Err(end) = self.look(now) {
                    return end;
                }
            }
        }
    }

    /// What is looked at four times a second.
    fn look(&mut self, now: Instant) -> Result<(), End> {
        if self.no_window.is_some_and(|since| now - since > NO_WINDOW) {
            return Err(End(0, "the app has no window any more".into()));
        }
        if self.pace.keeps_up(now) {
            self.level()?;
        }
        if self.here.used(now, session_activity::idle(), posted::age()) && !self.paused {
            self.give_way();
        }
        let hidden = self.hidden.map(|since| now - since);
        if let Some(reason) = pace::unused(self.close_after, now - self.used, hidden).filter(|_| self.reads_reason) {
            let mut body = vec![reason as u8];
            body.extend((self.close_after as u16).to_be_bytes());
            self.wire.send(Kind::Reason, &body);
            return Err(End(0, format!("nobody used the mirror: {reason:?}")));
        }
        Ok(())
    }

    /// The last picture, when the viewer sees it. A connection that is behind gets the one that is there once it is not.
    fn encode(&mut self, again: bool) -> Result<(), End> {
        if self.hidden.is_some() || self.paused {
            return Ok(());
        }
        let Some(picture) = self.latest.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() else { return Ok(()) };
        if self.wire.waiting() > self.pace.limit() {
            self.refined = 0;
            self.encoded = Instant::now();
            return if self.pace.skipped(Instant::now()) { self.level() } else { Ok(()) };
        }
        self.pace.sent();
        if !self.encoder.as_ref().is_some_and(|encoder| encoder.fits(&picture)) {
            let sender = self.sender.clone();
            self.encoder = Some(Encoder::new(picture.width, picture.height, self.pace.quality(), move |one| drop(sender.send(Event::Encoded(one))))?);
            self.whole = true;
        }
        let whole = std::mem::take(&mut self.whole) || again;
        self.encoded = Instant::now();
        if let Some(encoder) = &mut self.encoder {
            encoder.push(picture, whole)?;
        }
        Ok(())
    }

    fn send(&mut self, one: &Encoded) -> Result<(), End> {
        if let Some(format) = &one.format {
            self.wire.send(Kind::Format, format);
        }
        // When it was seen and sent, which only a measure reads, and whether it needs nothing before it.
        let mut body = vec![0; 16];
        body.push(u8::from(one.format.is_some()));
        body.extend(&one.data);
        if !self.wire.send(Kind::Frame, &body) {
            self.whole = true;
        }
        Ok(())
    }

    /// The quality changed: the picture starts anew with it, and the viewer shows it in its menu.
    fn level(&mut self) -> Result<(), End> {
        self.encoder = None;
        self.refined = 0;
        self.wire.send(Kind::Level, &[self.pace.level() as u8]);
        eprintln!("mirror: quality step {}", self.pace.level());
        Ok(())
    }

    fn news(&mut self, news: News) -> Result<(), End> {
        match news {
            News::Any(true) => {
                self.no_window = None;
                self.focused = self.windows.front();
            }
            // The windows that went back to the person here are not lost.
            News::Any(false) => self.no_window = (!self.paused).then(Instant::now),
            News::Focused(focused) => self.focused = focused,
            News::Dragged => {
                // The press was for the window, which is the one of the viewer.
                self.button(272, false);
                self.wire.send(Kind::Moved, &[0]);
            }
        }
        Ok(())
    }

    /// The person here uses the device: they get the windows of the app back where they had them.
    fn give_way(&mut self) {
        self.paused = true;
        self.let_go();
        self.windows.give_back();
        self.wire.send(Kind::State, &[1]);
        eprintln!("mirror: the person here uses this device; the mirror waits");
    }

    fn resume(&mut self) -> Result<(), End> {
        if !std::mem::take(&mut self.paused) {
            return Ok(());
        }
        // This is the input of the viewer, and the one of the person here was before it.
        posted::mark();
        self.no_window = (!self.windows.take()?).then(Instant::now);
        self.focused = self.windows.front();
        self.wire.send(Kind::State, &[0]);
        self.whole = true;
        self.refined = 0;
        self.encode(true)
    }

    fn let_go(&mut self) {
        self.typed.release();
        for key in std::mem::take(&mut self.keys) {
            self.input.key(key, false);
        }
        for button in std::mem::take(&mut self.buttons) {
            self.input.button(button, false);
        }
    }

    /// A button goes up only when it went down here.
    fn button(&mut self, button: u32, down: bool) {
        if if down { self.buttons.insert(button) } else { self.buttons.remove(&button) } {
            self.input.button(button, down);
        }
    }

    /// The desktop repeats a held key by itself, so one that is down goes once.
    fn key(&mut self, code: u16, down: bool) {
        let Some(key) = keys::to_linux(code).map(u32::from) else { return };
        if if down { self.keys.insert(key) } else { self.keys.remove(&key) } {
            self.input.key(key, down);
        }
    }

    fn set_close_after(&mut self, minutes: &Value) {
        if let Some(minutes) = minutes.as_f64().filter(|minutes| (0.0..=1440.0).contains(minutes)) {
            self.close_after = minutes.round() as u32;
            // The time counts from now.
            self.used = Instant::now();
            self.hidden = self.hidden.map(|_| Instant::now());
        }
    }

    fn message(&mut self, kind: Kind, body: Vec<u8>) -> Result<(), End> {
        if kind == Kind::Pulse && body.len() == 8 {
            self.wire.send(Kind::Pulse, &[&body[..], &[0; 8]].concat());
        }
        if kind != Kind::Input {
            return Ok(());
        }
        let message: Value = serde_json::from_slice(&body).unwrap_or_default();
        let number = |name: &str, limit: f64| message[name].as_f64().filter(|value| value.is_finite() && value.abs() <= limit);
        let what = message["t"].as_str().unwrap_or_default();
        match what {
            // What the viewer reads beyond the first version.
            "hello" => {
                self.reads_reason = message["reason"] == true;
                self.reads_badge = message["badge"] == true;
                self.typed.way = match (message["system"].as_str(), self.terminal) {
                    (Some("linux"), _) => Way::Same,
                    (_, true) => Way::FromMacToTerminal,
                    _ => Way::FromMac,
                };
                self.set_close_after(&message["closeAfter"]);
            }
            "resume" => return self.resume(),
            "present" => self.used = Instant::now(),
            "closeAfter" => self.set_close_after(&message["minutes"]),
            "quality" => {
                self.pace.choose(message["level"].as_str().unwrap_or_default());
                self.level()?;
                return self.encode(true);
            }
            "shown" => {
                let shown = message["on"].as_bool().unwrap_or(true);
                self.hidden = (!shown).then(Instant::now);
                if shown {
                    self.used = Instant::now();
                    return self.encode(true);
                }
            }
            "mouse" | "scroll" | "key" if self.paused => {}
            "mouse" | "scroll" => {
                let (Some(x), Some(y)) = (number("x", 10.0), number("y", 10.0)) else { return Ok(()) };
                self.used = Instant::now();
                // A drag past an edge stays at it. The last point of a screen is one before its size.
                let inside = |part: f64, side: u32| (part.clamp(0.0, 1.0) * f64::from(side)).min(f64::from(side) - 1.0);
                self.input.move_to(inside(x, self.size.width), inside(y, self.size.height));
                if what == "scroll" {
                    let step = if message["p"].as_bool().unwrap_or(true) { 1.0 } else { WHEEL_STEP };
                    // A Mac counts how the page moves, and Linux how the view does.
                    self.input.scroll(-number("dx", 1e5).unwrap_or(0.0) * step, -number("dy", 1e5).unwrap_or(0.0) * step);
                } else {
                    let button = [272, 273, 274][message["b"].as_u64().unwrap_or(0).min(2) as usize];
                    match message["k"].as_str() {
                        Some("down") => self.button(button, true),
                        Some("up") => self.button(button, false),
                        _ => {}
                    }
                }
            }
            "key" => {
                let Some(code) = message["c"].as_u64().and_then(|code| u16::try_from(code).ok()) else { return Ok(()) };
                self.used = Instant::now();
                let down = message["d"].as_bool().unwrap_or(true);
                // A key never goes to another app: the person here, or another mirror, may have used one meanwhile.
                self.focused = self.focused || self.windows.front();
                if down && !self.focused {
                    return Ok(());
                }
                if code == keys::CAPS_LOCK {
                    // The viewer says whether it is on now, and here each press changes it.
                    self.key(code, true);
                    self.key(code, false);
                } else {
                    for key in self.typed.key(code, down) {
                        self.key(key.code, key.down);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn nanos(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX)
}
