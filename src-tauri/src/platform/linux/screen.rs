//! The Linux adapter of `ScreenSharing`. The desktop has no service that the viewers of other systems open, so the host
//! is ours: a session of the portal gives the picture and takes the pointer and the keys, and each connection speaks RFB
//! (`rfb`) on its stream. It listens on no port. The desktop shows its mark of a shared screen while one is open, and
//! ends it when the person says so there or the screen locks.
//!
//! The viewer is Remmina, which Ubuntu brings.

mod rfb;
mod zrle;

use super::{
    child, clipboard, main_thread,
    portal::{self, Refusal},
    power,
    remote_desktop::{Controls, Permission, Session, REMEMBERED},
    screencast::{Screencast, Seen},
    session_activity,
};
use crate::platform::{AwakeHold, Code, Duplex, KeepAwake, ScreenHost, ScreenSharing, ScreenState, SeenScreen};
use gtk::{gdk::{keys::Key, Display, Keymap}, glib};
use rand_core::{OsRng, RngCore};
use rfb::{Message, Painter, Picture};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Condvar, Mutex, OnceLock, Weak},
    thread,
    time::{Duration, Instant},
};

/// The most pictures in a second. More would only fill the link.
const RATE: u32 = 30;
const FAILED: Code = "screenChangeFailed";
const OFF: Code = "screenOff";
/// The desktop lets nobody in while the screen is locked.
const LOCKED: Code = "screenLocked";
const NOT_OPEN: Code = "screenOpenFailed";
/// How long the first picture may take.
const FIRST: Duration = Duration::from_secs(5);
/// How often a connection with nothing to send looks whether its viewer left.
const LOOK: Duration = Duration::from_secs(1);
/// The clipboard is looked at this often while a screen is open.
const CLIPBOARD: Duration = Duration::from_secs(1);

pub fn adapter() -> Arc<dyn ScreenSharing> {
    Arc::new(Desktop)
}

struct Desktop;

fn permission() -> Option<Permission> {
    Permission::named("screen-permission")
}

/// The password of the screens of this run (`ScreenHost::Own`). RFB reads eight letters of one.
fn password() -> &'static str {
    static PASSWORD: OnceLock<String> = OnceLock::new();
    PASSWORD.get_or_init(|| {
        const LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
        let letter = || loop {
            // Numbers past the last whole round would make the first letters more likely.
            let number = (OsRng.next_u32() & 0xff) as usize;
            if number < 256 - 256 % LETTERS.len() {
                return char::from(LETTERS[number % LETTERS.len()]);
            }
        };
        (0..8).map(|_| letter()).collect()
    })
}

/// The screen that every connection of now shows. The last one that leaves ends it.
struct Live {
    /// Ends before the session, whose pictures it takes.
    _pictures: Screencast,
    session: Session,
    board: Arc<Board>,
    _awake: Option<Mutex<Box<dyn AwakeHold>>>,
}

/// Where the capture leaves the last picture.
#[derive(Default)]
struct Board {
    now: Mutex<Now>,
    changed: Condvar,
}

#[derive(Default)]
struct Now {
    picture: Picture,
    /// Counts the changes.
    turn: u64,
    ended: bool,
}

impl Board {
    fn take(&self, seen: Seen) {
        let mut now = self.now.lock().unwrap();
        match seen {
            Seen::Picture { width, height, stride, pixels } => {
                let (width, height) = (width as usize, height as usize);
                let mut kept = Vec::with_capacity(width * height);
                for row in pixels.chunks(stride).take(height) {
                    kept.extend(row[..width * 4].chunks_exact(4).map(|pixel| u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0])));
                }
                now.picture = Picture { width, height, pixels: Arc::new(kept), pointer: now.picture.pointer.clone() };
            }
            Seen::Pointer(pointer) => now.picture.pointer = Arc::new(pointer),
            Seen::Ended => now.ended = true,
        }
        now.turn += 1;
        drop(now);
        self.changed.notify_all();
    }

    /// The picture after `turn`, waiting at most `wait`. Nothing when there is no newer one, an error when it ended.
    fn after(&self, turn: u64, wait: Duration) -> Result<Option<(u64, Picture)>, Code> {
        let now = self.now.lock().unwrap();
        let ready = |now: &Now| now.ended || (now.turn > turn && now.picture.width > 0);
        let (now, _) = self.changed.wait_timeout_while(now, wait, |now| !ready(now)).unwrap();
        match now.ended {
            true => Err(NOT_OPEN),
            false => Ok(ready(&now).then(|| (now.turn, now.picture.clone()))),
        }
    }

    fn ended(&self) -> bool {
        self.now.lock().unwrap().ended
    }
}

static LIVE: Mutex<Weak<Live>> = Mutex::new(Weak::new());

/// The open screen, or a new one.
fn live() -> Result<Arc<Live>, Code> {
    let mut slot = LIVE.lock().unwrap();
    if let Some(live) = slot.upgrade().filter(|live| !live.board.ended()) {
        return Ok(live);
    }
    let permission = permission().filter(Permission::given).ok_or(OFF)?;
    if session_activity::adapter().screen_locked() {
        return Err(LOCKED);
    }
    let mut session = Session::open(&permission, Controls::Screen, REMEMBERED).map_err(|refusal| {
        // The person took it back, so the desktop asked again and nobody was there to answer.
        if refusal == Refusal::Person {
            permission.forget();
        }
        OFF
    })?;
    let board = Arc::new(Board::default());
    let (taking, ending) = (board.clone(), board.clone());
    session.on_end(move || ending.take(Seen::Ended)).map_err(|_| NOT_OPEN)?;
    let node = session.shown.ok_or(NOT_OPEN)?.node;
    let pictures = Screencast::start(session.pictures().map_err(|_| NOT_OPEN)?, node, RATE, None, move |seen| taking.take(seen))?;
    // A screen that somebody looks at does not go dark or lock.
    let awake = power::adapter().hold(&KeepAwake { display: true, system_idle: true, ..KeepAwake::default() }, None).ok().map(Mutex::new);
    let live = Arc::new(Live { _pictures: pictures, session, board, _awake: awake });
    live.board.after(0, FIRST)?.ok_or(NOT_OPEN)?;
    *slot = Arc::downgrade(&live);
    Ok(live)
}

/// One viewer, until it leaves or the screen ends.
fn serve(stream: Duplex, live: &Arc<Live>) {
    if let (Ok(mut hello), Ok(writer)) = (stream.try_clone(), stream.try_clone()) {
        let mut challenge = [0; 16];
        OsRng.fill_bytes(&mut challenge);
        let name = crate::platform::device().name().unwrap_or_else(|| "Linux".into());
        if let Ok(Some((_, picture))) = live.board.after(0, FIRST) {
            if rfb::welcome(&mut hello, password(), challenge, &name, &picture).is_ok() {
                let asked = Arc::new((Mutex::new(Asked::default()), Condvar::new()));
                let (sender, painting) = (asked.clone(), live.clone());
                let painter = thread::spawn(move || {
                    let _ = paint(&writer, &painting, &sender, &picture);
                    // The screen ended, or the viewer does not take more: its reader ends too.
                    writer.end();
                });
                listen(&mut hello, live, &asked);
                asked.0.lock().unwrap().gone = true;
                asked.1.notify_all();
                stream.end();
                let _ = painter.join();
            }
        }
    }
    stream.end();
}

/// What a viewer asked for and did not get yet.
#[derive(Default)]
struct Asked {
    /// It waits for what changed.
    update: bool,
    all: bool,
    format: Option<zrle::Format>,
    encodings: Option<Vec<i32>>,
    gone: bool,
}

type Wishes = Arc<(Mutex<Asked>, Condvar)>;

/// Sends the changes, one message for each that the viewer asked for.
fn paint(mut writer: &Duplex, live: &Live, wishes: &Wishes, first: &Picture) -> std::io::Result<()> {
    let ended = || std::io::Error::from(std::io::ErrorKind::BrokenPipe);
    let mut painter = Painter::new(first);
    let mut turn = 0;
    let mut last = first.clone();
    let mut copied = Copied::new();
    loop {
        let all = {
            let asked = wishes.1.wait_while(wishes.0.lock().unwrap(), |asked| !asked.update && !asked.gone).unwrap();
            let mut asked = asked;
            if asked.gone {
                return Ok(());
            }
            if let Some(format) = asked.format.take() {
                painter.set_format(format);
            }
            if let Some(encodings) = asked.encodings.take() {
                painter.set_encodings(encodings);
            }
            std::mem::take(&mut asked.all)
        };
        if all {
            painter.send_all();
        }
        let newer = live.board.after(turn, if all || turn == 0 { Duration::ZERO } else { LOOK.min(CLIPBOARD) }).map_err(|_| ended())?;
        if let Some((now, picture)) = newer {
            (turn, last) = (now, picture);
        }
        if let Some(text) = copied.new_text() {
            writer.write_all(&text)?;
        }
        if let Some(message) = painter.paint(&last)? {
            wishes.0.lock().unwrap().update = false;
            writer.write_all(&message)?;
        }
    }
}

/// The clipboard here, as the viewer knows it.
struct Copied {
    known: Option<String>,
    looked: Instant,
}

impl Copied {
    /// What was copied before the viewer came stays here.
    fn new() -> Self {
        Self { known: clipboard::shared_text(), looked: Instant::now() }
    }

    fn new_text(&mut self) -> Option<Vec<u8>> {
        if self.looked.elapsed() < CLIPBOARD {
            return None;
        }
        self.looked = Instant::now();
        let text = clipboard::shared_text();
        if text == self.known {
            return None;
        }
        self.known = text;
        rfb::text(self.known.as_deref()?)
    }
}

/// Takes what the viewer sends until it leaves, then lets go of what it held.
fn listen(from: &mut Duplex, live: &Live, wishes: &Wishes) {
    let mut held = Held::default();
    while let Ok(message) = rfb::read(from) {
        let wish = |change: &mut dyn FnMut(&mut Asked)| {
            change(&mut wishes.0.lock().unwrap());
            wishes.1.notify_all();
            Ok(())
        };
        let done = match message {
            Message::Format(format) => wish(&mut |asked| asked.format = Some(format)),
            Message::Encodings(encodings) => wish(&mut |asked| asked.encodings = Some(encodings.clone())),
            Message::Update { all } => wish(&mut |asked| (asked.update, asked.all) = (true, asked.all || all)),
            Message::Key { symbol, down } => held.key(&live.session, symbol, down),
            Message::Pointer { buttons, x, y } => held.pointer(&live.session, &live.board, buttons, x, y),
            Message::Text(text) => {
                let _ = crate::platform::Clipboard::write(&*clipboard::adapter(), &text, false);
                Ok(())
            }
        };
        if done.is_err() {
            break;
        }
    }
    held.release(&live.session);
}

/// The keys and the buttons that a viewer holds down.
#[derive(Default)]
struct Held {
    keys: HashSet<i32>,
    buttons: u8,
}

/// The buttons of RFB, by their bit, as Linux numbers them: left, middle, right.
const BUTTONS: [i32; 3] = [0x110, 0x112, 0x111];
/// The turns of the wheel that RFB sends as buttons: sideways or not, and which way.
const WHEEL: [(bool, i32); 4] = [(false, -1), (false, 1), (true, -1), (true, 1)];

const CONTROL: i32 = 0xffe3;
const SHIFT: i32 = 0xffe1;
/// The desktop writes a letter by its code a moment after the last key, and a key that comes before would be lost.
const WRITTEN: Duration = Duration::from_millis(60);
/// Both Shift, and the key of the third symbol of a key.
const LEVELS: [i32; 3] = [SHIFT, 0xffe2, 0xfe03];

/// Control, Meta, Alt or Super: a letter with one of them is a command, and not a letter to write.
fn command(key: i32) -> bool {
    matches!(key, 0xffe3 | 0xffe4 | 0xffe7..=0xffec)
}

/// The letter of a symbol that no key of the keyboard here makes, such as an ñ or an á on an American one. The desktop
/// would drop it.
fn missing_letter(symbol: u32) -> Option<char> {
    let letter = Key::from(symbol).to_unicode().filter(|letter| !letter.is_ascii() && !letter.is_control())?;
    let made = main_thread::run(move || Display::default().and_then(|display| Keymap::for_display(&display)).is_some_and(|keys| !keys.entries_for_keyval(symbol).is_empty()))?;
    (!made).then_some(letter)
}

/// The keys that write a letter by its code, as the desktop takes it anywhere: Ctrl+Shift+U, the code, and a space. The
/// person may hold Shift, which would change them.
fn by_code(letter: char, held: &HashSet<i32>) -> Vec<(i32, bool)> {
    let press = |key: i32| [(key, true), (key, false)];
    let levels = || LEVELS.into_iter().filter(|level| held.contains(level));
    let mut keys: Vec<_> = levels().map(|level| (level, false)).collect();
    keys.extend([(CONTROL, true), (SHIFT, true), ('u' as i32, true), ('u' as i32, false), (SHIFT, false), (CONTROL, false)]);
    keys.extend(format!("{:x} ", u32::from(letter)).chars().flat_map(|digit| press(digit as i32)));
    keys.extend(levels().map(|level| (level, true)));
    keys
}

impl Held {
    fn key(&mut self, session: &Session, symbol: u32, down: bool) -> Result<(), Refusal> {
        let Ok(key) = i32::try_from(symbol) else { return Ok(()) };
        if !down {
            // A letter that went by its code was never held.
            if self.keys.remove(&key) {
                let _ = session.key(key, false);
            }
            return Ok(());
        }
        if !self.keys.iter().any(|held| command(*held)) {
            if let Some(letter) = missing_letter(symbol) {
                for (key, down) in by_code(letter, &self.keys) {
                    let _ = session.key(key, down);
                }
                thread::sleep(WRITTEN);
                return Ok(());
            }
        }
        self.keys.insert(key);
        let _ = session.key(key, true);
        Ok(())
    }

    fn pointer(&mut self, session: &Session, board: &Board, buttons: u8, x: u16, y: u16) -> Result<(), Refusal> {
        let shown = session.shown.ok_or(Refusal::Portal)?;
        let (width, height) = {
            let now = board.now.lock().unwrap();
            (now.picture.width.max(1) as f64, now.picture.height.max(1) as f64)
        };
        let place = |at: u16, picture: f64, size: i32| (f64::from(at) * f64::from(size) / picture).min(f64::from(size - 1)).max(0.0);
        let size = shown.size.unwrap_or((width as i32, height as i32));
        session.move_to(place(x, width, size.0), place(y, height, size.1))?;
        let changed = buttons ^ self.buttons;
        self.buttons = buttons;
        for (bit, button) in BUTTONS.into_iter().enumerate().filter(|(bit, _)| changed >> bit & 1 == 1) {
            session.button(button, buttons >> bit & 1 == 1)?;
        }
        for (_, (sideways, step)) in WHEEL.into_iter().enumerate().filter(|(at, _)| (changed & buttons) >> (at + BUTTONS.len()) & 1 == 1) {
            session.scroll(sideways, step)?;
        }
        Ok(())
    }

    fn release(self, session: &Session) {
        for key in self.keys {
            let _ = session.key(key, false);
        }
        for (_, button) in BUTTONS.into_iter().enumerate().filter(|(bit, _)| self.buttons >> bit & 1 == 1) {
            let _ = session.button(button, false);
        }
    }
}

/// The password as Remmina keeps it: hidden with a key that only the files of the person have.
fn hidden(password: &str) -> Option<String> {
    let mut remmina = crate::spawn::command("remmina");
    let mut child = remmina.arg("--encrypt-password").env("LC_ALL", "C").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    child.stdin.take()?.write_all(format!("{password}\n").as_bytes()).ok()?;
    let output = child.wait_with_output().ok()?;
    String::from_utf8(output.stdout).ok()?.lines().find_map(encrypted).map(str::to_owned)
}

/// The word of the line that says it. Remmina ends with an error also when it did it.
fn encrypted(line: &str) -> Option<&str> {
    let word = line.strip_prefix("Encrypted password: ")?.trim();
    let known = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=');
    (!word.is_empty() && word.bytes().all(known)).then_some(word)
}

/// The connection of Remmina to a screen: its window has the name of the device, fits the whole screen and sends it as
/// it is, since the link is the one of the devices.
fn connection(seen: &SeenScreen<'_>, hidden: Option<&str>) -> String {
    let file = glib::KeyFile::new();
    let set = |key: &str, value: &str| file.set_string("remmina", key, value);
    set("name", seen.name);
    set("protocol", "VNC");
    set("server", &format!("127.0.0.1:{}", seen.port));
    set("username", seen.user);
    if let Some(hidden) = hidden {
        set("password", hidden);
    }
    for (key, value) in [("quality", "9"), ("colordepth", "32"), ("scale", "1"), ("viewmode", "1"), ("window_width", "1280"), ("window_height", "800"), ("disablepasswordstoring", "1")] {
        set(key, value);
    }
    file.to_data().into()
}

/// Writes the connection where only the person reads it. The folder empties when they log out, and the password of a
/// screen ends with the app that gave it.
fn write_connection(port: u16, text: &str) -> std::io::Result<PathBuf> {
    let folder = glib::user_runtime_dir().join("lazy-worker-screens");
    crate::platform::ensure_private_dir(&folder).map_err(std::io::Error::other)?;
    let path = folder.join(format!("{port}.remmina"));
    if let Err(error) = fs::remove_file(&path) {
        if error.kind() != std::io::ErrorKind::NotFound {
            return Err(error);
        }
    }
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?.write_all(text.as_bytes())?;
    Ok(path)
}

impl ScreenSharing for Desktop {
    fn status(&self) -> ScreenState {
        ScreenState { on: permission().is_some_and(|permission| permission.given()), user_allowed: Some(true), ours: true }
    }

    /// Opens a session once, which is what makes the desktop ask.
    fn enable(&self) -> Result<(), Code> {
        match Session::open(&permission().ok_or(FAILED)?, Controls::Screen, portal::PERSON) {
            Ok(_) => Ok(()),
            Err(Refusal::Person) => Err("adminCanceled"),
            Err(Refusal::LookOnly) => Err("screenLookOnly"),
            Err(Refusal::Portal) => Err(FAILED),
        }
    }

    fn disable(&self) -> Result<(), Code> {
        permission().ok_or(FAILED)?.forget();
        if let Some(live) = LIVE.lock().unwrap().upgrade() {
            live.board.take(Seen::Ended);
        }
        Ok(())
    }

    fn host(&self) -> Result<ScreenHost, Code> {
        let live = live()?;
        Ok(ScreenHost::Own { password: password().into(), serve: Box::new(move |stream| serve(stream, &live)) })
    }

    fn open_viewer(&self, seen: &SeenScreen<'_>) -> Result<(), Code> {
        let hidden = seen.password.map(|password| hidden(password).ok_or(NOT_OPEN)).transpose()?;
        let path = write_connection(seen.port, &connection(seen, hidden.as_deref())).map_err(|_| NOT_OPEN)?;
        child::launch(crate::spawn::command("remmina").arg("-c").arg(path)).map_err(|_| NOT_OPEN)
    }
}

#[cfg(test)]
mod tests;
