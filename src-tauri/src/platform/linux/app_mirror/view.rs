//! The end of a mirror at the device that uses the app: a window with its picture, which sends the pointer and the keys
//! back. The window is one of XWayland, as the ones of the app, where it can say its own name and icon to the dock.

use super::{
    super::{session_activity, window},
    dock::Place,
    keys::{self, Key, Keys, Way},
    pace::LEVELS,
    video::{Decoder, Failed},
    wire::{self, Kind, Wire},
};
use crate::platform::unix::mirror_process::EXIT_FAILED;
use gtk::{gdk, gdk_pixbuf::Pixbuf, glib, prelude::*};
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    thread,
    time::Duration,
};

/// Our own icon, which marks the one of the app.
const OURS: &[u8] = include_bytes!("../../../../icons/linux/256.png");
const ICON: u32 = 256;
/// The largest icon that is read. It comes from another device.
const MOST_ICON: usize = 512 << 10;
/// How long the reason of an end stays on the window.
const LAST_WORDS: Duration = Duration::from_secs(4);
/// How long after the last input the person still looks at the window.
const LOOKING: Duration = Duration::from_secs(300);
/// The distance of one step of a wheel, which each system counts its own way.
const STEP_ON_MAC: f64 = 40.0;
const STEP_ON_LINUX: f64 = 10.0;

struct Words {
    quality: &'static str,
    levels: [&'static str; 3],
    resume: &'static str,
    in_use: &'static str,
    other: &'static str,
    unused: [&'static str; 2],
}

const ENGLISH: Words = Words {
    quality: "Quality",
    levels: ["Sharp", "Balanced", "Light"],
    resume: "Resume",
    in_use: "In use on ",
    other: "the other device",
    unused: ["without use", "out of sight"],
};
const SPANISH: Words = Words {
    quality: "Calidad",
    levels: ["Nítida", "Equilibrada", "Ligera"],
    resume: "Retomar",
    in_use: "En uso en ",
    other: "el otro dispositivo",
    unused: ["sin uso", "fuera de vista"],
};

/// What the threads tell the window.
enum Told {
    Frame(Kind, Vec<u8>),
    /// The first picture came.
    Shown,
    Failed(String),
    Leave,
}

/// Runs until the mirror ends, and gives its exit code. For the main thread.
pub fn run(title: &str, waiting: &str, spanish: bool, close_after: u32) -> i32 {
    let wire = match Wire::open() {
        Ok(wire) => wire,
        Err(error) => {
            eprintln!("mirror: {error}");
            return EXIT_FAILED;
        }
    };
    // The dock knows a window by its class, so it is not the one of the app.
    let dock = Place::new(title);
    glib::set_prgname(Some(&dock.name));
    window::prepare();
    gdk::set_program_class(&dock.name);
    if !gtk::is_initialized() {
        eprintln!("mirror: no desktop");
        return EXIT_FAILED;
    }
    let viewer = match Viewer::new(wire, title, waiting, if spanish { &SPANISH } else { &ENGLISH }, close_after, dock) {
        Ok(viewer) => viewer,
        Err(error) => {
            eprintln!("mirror: {error}");
            return EXIT_FAILED;
        }
    };
    let mut feed = viewer.decoder.feed();
    VIEWER.set(Some(viewer.clone()));
    glib::unix_signal_add(libc::SIGTERM, || {
        tell(Told::Leave);
        glib::ControlFlow::Continue
    });
    thread::spawn(move || {
        let mut shown = false;
        wire::listen(|kind, body| match kind {
            Kind::Format => drop(feed.format(&body)),
            // When it was seen and sent, which only a measure reads, and whether it starts anew.
            Kind::Frame if body.len() > 17 => {
                feed.picture(body[17..].to_vec());
                if !std::mem::replace(&mut shown, true) {
                    tell(Told::Shown);
                }
            }
            Kind::Pulse | Kind::Input | Kind::Frame => {}
            _ => tell(Told::Frame(kind, body)),
        });
        tell(Told::Leave);
    });
    gtk::main();
    viewer.dock.take();
    viewer.code.get()
}

thread_local! {
    /// The window, which only the main thread has.
    static VIEWER: RefCell<Option<Rc<Viewer>>> = const { RefCell::new(None) };
}

/// Tells the window something, from any thread.
fn tell(told: Told) {
    glib::MainContext::default().invoke(move || {
        if let Some(viewer) = VIEWER.with_borrow(Clone::clone) {
            viewer.hear(told);
        }
    });
}

struct Viewer {
    wire: Wire,
    words: &'static Words,
    window: gtk::Window,
    decoder: Decoder,
    waiting: gtk::Box,
    cover: gtk::EventBox,
    cover_words: gtk::Label,
    resume: gtk::Button,
    levels: Vec<gtk::RadioButton>,
    /// The size of the app, in points of the other device.
    size: Cell<(f64, f64)>,
    placed: Cell<bool>,
    keys: RefCell<Keys>,
    /// The button that is down, with where and when, for a drag of the window.
    pressed: Cell<Option<(i32, i32, u32)>>,
    click: Cell<Click>,
    dock: RefCell<Option<Place>>,
    /// The person at the other device uses it, or the mirror ended.
    covered: Cell<bool>,
    ended: Cell<bool>,
    greeted: Cell<bool>,
    close_after: Cell<u32>,
    chosen: Cell<usize>,
    /// The levels change by themselves, and not by the person.
    setting: Cell<bool>,
    /// How this program ends.
    code: Cell<i32>,
}

/// The clicks that count together.
#[derive(Clone, Copy, Default)]
struct Click {
    button: u32,
    time: u32,
    at: (f64, f64),
    count: u32,
}

impl Click {
    fn next(self, button: u32, time: u32, at: (f64, f64), (within, near): (u32, f64)) -> Self {
        let same = self.button == button && time.wrapping_sub(self.time) <= within && (self.at.0 - at.0).abs() <= near && (self.at.1 - at.1).abs() <= near;
        Self { button, time, at, count: if same { self.count + 1 } else { 1 } }
    }
}

/// The part of a widget that a picture takes: its whole shape, with bars at two sides.
fn area(widget: (f64, f64), picture: (f64, f64)) -> (f64, f64, f64, f64) {
    let scale = (widget.0 / picture.0).min(widget.1 / picture.1);
    let (width, height) = (picture.0 * scale, picture.1 * scale);
    ((widget.0 - width) / 2.0, (widget.1 - height) / 2.0, width, height)
}

/// The icon of another device: a PNG of at most `ICON` points a side.
fn read_icon(png: &[u8]) -> Option<image::RgbaImage> {
    if png.len() > MOST_ICON {
        return None;
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(ICON), Some(ICON));
    reader.limits(limits);
    Some(reader.decode().ok()?.to_rgba8())
}

/// The icon of the app with ours at its corner, which says that it runs on another device.
fn marked(icon: &image::RgbaImage) -> Option<Pixbuf> {
    use image::imageops::{overlay, resize, FilterType::Triangle};
    let mut whole = resize(icon, ICON, ICON, Triangle);
    let ours = image::load_from_memory(OURS).ok()?.to_rgba8();
    overlay(&mut whole, &resize(&ours, ICON / 2, ICON / 2, Triangle), i64::from(ICON / 2), i64::from(ICON / 2));
    let side = ICON as i32;
    Some(Pixbuf::from_mut_slice(whole.into_raw(), gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, side, side, side * 4))
}

fn style(widget: &impl IsA<gtk::Widget>, css: &str) {
    let provider = gtk::CssProvider::new();
    if provider.load_from_data(css.as_bytes()).is_ok() {
        widget.style_context().add_provider(&provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}

impl Viewer {
    fn new(wire: Wire, title: &str, waiting: &str, words: &'static Words, close_after: u32, dock: Place) -> Result<Rc<Self>, Failed> {
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title(title);
        window.set_default_size(640, 440);
        window.set_position(gtk::WindowPosition::Center);
        let header = gtk::HeaderBar::builder().title(title).show_close_button(true).decoration_layout("icon:minimize,maximize,close").build();
        window.set_titlebar(Some(&header));
        if let Some(icon) = image::load_from_memory(OURS).ok().and_then(|icon| {
            let (icon, side) = (icon.to_rgba8(), ICON as i32);
            Some(Pixbuf::from_mut_slice(icon.into_raw(), gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, side, side, side * 4))
        }) {
            window.set_icon(Some(&icon));
        }

        let menu = gtk::Popover::new(gtk::Widget::NONE);
        let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).margin(12).build();
        list.add(&gtk::Label::builder().label(words.quality).xalign(0.0).build());
        let first = gtk::RadioButton::with_label(words.levels[0]);
        let mut levels = vec![first.clone()];
        levels.extend(words.levels[1..].iter().map(|name| gtk::RadioButton::with_label_from_widget(&first, name)));
        levels.iter().for_each(|level| list.add(level));
        list.show_all();
        menu.add(&list);
        let button = gtk::MenuButton::builder().popover(&menu).tooltip_text(words.quality).build();
        button.add(&gtk::Image::from_icon_name(Some("open-menu-symbolic"), gtk::IconSize::Button));
        header.pack_end(&button);

        let decoder = Decoder::new(|why| tell(Told::Failed(why)))?;
        let place = gtk::EventBox::new();
        place.set_above_child(true);
        place.add(&decoder.widget);
        style(&place, "* { background: black; }");
        let layers = gtk::Overlay::new();
        layers.add(&place);

        let loading = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        let spinner = gtk::Spinner::builder().active(true).width_request(32).height_request(32).build();
        loading.add(&spinner);
        for (text, css) in [(waiting, "* { color: white; font-size: 15px; }"), (title, "* { color: alpha(white, .6); font-size: 12px; }")] {
            let label = gtk::Label::builder().label(text).ellipsize(gtk::pango::EllipsizeMode::Middle).build();
            style(&label, css);
            loading.add(&label);
        }
        style(&spinner, "* { color: white; }");
        layers.add_overlay(&loading);
        layers.set_overlay_pass_through(&loading, true);

        let cover = gtk::EventBox::new();
        style(&cover, "* { background: rgba(0, 0, 0, .6); }");
        let cover_words = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::Middle).build();
        style(&cover_words, "* { color: white; font-size: 16px; font-weight: 500; }");
        let resume = gtk::Button::builder().label(words.resume).halign(gtk::Align::Center).always_show_image(true).build();
        resume.set_image(Some(&gtk::Image::from_icon_name(Some("media-playback-start-symbolic"), gtk::IconSize::Button)));
        let stack = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(14).margin(20).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        stack.add(&cover_words);
        stack.add(&resume);
        cover.add(&stack);
        layers.add_overlay(&cover);
        window.add(&layers);

        let viewer = Rc::new(Self {
            wire,
            words,
            window,
            decoder,
            waiting: loading,
            cover,
            cover_words,
            resume,
            levels,
            size: Cell::new((1440.0, 900.0)),
            placed: Cell::default(),
            keys: RefCell::default(),
            pressed: Cell::default(),
            click: Cell::default(),
            dock: RefCell::new(Some(dock)),
            covered: Cell::default(),
            ended: Cell::default(),
            greeted: Cell::default(),
            close_after: Cell::new(close_after),
            chosen: Cell::default(),
            setting: Cell::default(),
            code: Cell::default(),
        });
        viewer.hear_window(&place);
        viewer.hear_pointer(&place);
        window::present(&viewer.window);
        viewer.cover.hide();
        // The window comes to the front again later, which shows all that has not said otherwise. What is in the cover is
        // shown from here on.
        viewer.cover.set_no_show_all(true);
        viewer.waiting.set_no_show_all(true);
        viewer.decoder.play()?;
        viewer.beat();
        Ok(viewer)
    }

    fn hear(self: &Rc<Self>, told: Told) {
        match told {
            Told::Frame(kind, body) => self.frame(kind, &body),
            Told::Shown => self.waiting.hide(),
            Told::Failed(why) => {
                eprintln!("mirror: the picture cannot be shown: {why}");
                self.code.set(EXIT_FAILED);
                gtk::main_quit();
            }
            Told::Leave => self.leave(),
        }
    }

    fn say(&self, message: &Value) {
        let input = matches!(message["t"].as_str(), Some("mouse" | "scroll" | "key"));
        if !(input && self.covered.get()) {
            self.wire.json(Kind::Input, message);
        }
    }

    fn keys(&self, keys: Vec<Key>) {
        for key in keys {
            self.say(&json!({ "t": "key", "c": key.code, "d": key.down, "f": key.flags }));
        }
    }

    fn release(&self) {
        let keys = self.keys.borrow_mut().release();
        self.keys(keys);
    }

    /// Someone looks at this window: it is the one in front, and they used the device lately.
    fn present(&self) {
        if self.window.is_active() && session_activity::idle().is_none_or(|idle| idle < LOOKING) {
            self.say(&json!({ "t": "present" }));
        }
    }

    fn beat(self: &Rc<Self>) {
        let wire = self.wire.clone();
        let start = std::time::Instant::now();
        thread::spawn(move || {
            while wire.send(Kind::Pulse, &u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX).to_be_bytes()) {
                thread::sleep(wire::PULSE);
            }
        });
        let own = self.clone();
        glib::timeout_add_seconds_local(60, move || {
            own.present();
            glib::ControlFlow::Continue
        });
    }

    fn hear_window(self: &Rc<Self>, place: &gtk::EventBox) {
        self.window.connect_destroy(|_| gtk::main_quit());
        for down in [true, false] {
            let own = self.clone();
            let key = move |_: &gtk::Window, event: &gdk::EventKey| {
                if own.covered.get() {
                    return glib::Propagation::Proceed;
                }
                // The X server counts from eight.
                let Some(code) = keys::to_mac(event.hardware_keycode().saturating_sub(8)) else { return glib::Propagation::Stop };
                let sent = match code {
                    keys::CAPS_LOCK if down => vec![own.keys.borrow_mut().press_caps()],
                    keys::CAPS_LOCK => Vec::new(),
                    code => own.keys.borrow_mut().key(code, down),
                };
                own.keys(sent);
                glib::Propagation::Stop
            };
            if down { self.window.connect_key_press_event(key) } else { self.window.connect_key_release_event(key) };
        }
        let own = self.clone();
        self.window.connect_focus_in_event(move |window, _| {
            own.keys.borrow_mut().caps = gdk::Keymap::for_display(&WidgetExt::display(window)).is_some_and(|keys| keys.is_caps_locked());
            own.present();
            glib::Propagation::Proceed
        });
        let own = self.clone();
        self.window.connect_focus_out_event(move |_, _| {
            own.release();
            glib::Propagation::Proceed
        });
        let own = self.clone();
        self.window.connect_window_state_event(move |_, event| {
            if event.changed_mask().contains(gdk::WindowState::ICONIFIED) {
                // Nobody sees it: the other device stops sending the picture until it is back.
                let hidden = event.new_window_state().contains(gdk::WindowState::ICONIFIED);
                own.say(&json!({ "t": "shown", "on": !hidden }));
                if hidden { own.release() } else { own.present() }
            }
            glib::Propagation::Proceed
        });
        let own = self.clone();
        self.resume.connect_clicked(move |_| own.say(&json!({ "t": "resume" })));
        for (index, level) in self.levels.iter().enumerate() {
            let own = self.clone();
            level.connect_toggled(move |level| {
                if level.is_active() && !own.setting.get() {
                    own.chosen.set(index);
                    own.say(&json!({ "t": "quality", "level": LEVELS[index] }));
                }
            });
        }
        place.set_can_focus(true);
        place.grab_focus();
    }

    /// Where a point of the picture is, as a part of its sides.
    fn at(&self, place: &gtk::EventBox, (x, y): (f64, f64)) -> (f64, f64) {
        let whole = (f64::from(place.allocated_width()), f64::from(place.allocated_height()));
        let (left, top, width, height) = area(whole, self.size.get());
        ((x - left) / width, (y - top) / height)
    }

    fn mouse(&self, kind: &str, button: u32, (x, y): (f64, f64), count: u32) {
        let flags = self.keys.borrow().flags();
        self.say(&json!({ "t": "mouse", "k": kind, "b": button, "x": x, "y": y, "n": count, "f": flags }));
    }

    fn hear_pointer(self: &Rc<Self>, place: &gtk::EventBox) {
        place.add_events(gdk::EventMask::POINTER_MOTION_MASK | gdk::EventMask::SMOOTH_SCROLL_MASK | gdk::EventMask::SCROLL_MASK);
        // The number of a button here, and on the wire.
        let button = |button: u32| [None, Some(0), Some(2), Some(1)].get(button as usize).copied().flatten();
        let own = self.clone();
        place.connect_button_press_event(move |place, event| {
            place.grab_focus();
            let Some(number) = button(event.button()).filter(|_| event.event_type() == gdk::EventType::ButtonPress) else { return glib::Propagation::Stop };
            let settings = gtk::Settings::default();
            let within = settings.as_ref().map_or(400, |settings| settings.gtk_double_click_time().max(1) as u32);
            let near = settings.as_ref().map_or(5, |settings| settings.gtk_double_click_distance());
            let click = own.click.get().next(event.button(), event.time(), event.position(), (within, f64::from(near)));
            own.click.set(click);
            if number == 0 {
                let (x, y) = event.root();
                own.pressed.set(Some((x as i32, y as i32, event.time())));
            }
            own.mouse("down", number, own.at(place, event.position()), click.count);
            glib::Propagation::Stop
        });
        let own = self.clone();
        place.connect_button_release_event(move |place, event| {
            if let Some(number) = button(event.button()) {
                if number == 0 {
                    own.pressed.set(None);
                }
                own.mouse("up", number, own.at(place, event.position()), own.click.get().count);
            }
            glib::Propagation::Stop
        });
        let own = self.clone();
        place.connect_motion_notify_event(move |place, event| {
            let state = event.state();
            let held = [(gdk::ModifierType::BUTTON1_MASK, 0), (gdk::ModifierType::BUTTON3_MASK, 1), (gdk::ModifierType::BUTTON2_MASK, 2)];
            let (x, y) = own.at(place, event.position());
            match held.into_iter().find(|(mask, _)| state.contains(*mask)) {
                Some((_, number)) => own.mouse("drag", number, (x, y), 1),
                None if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => own.mouse("move", 0, (x, y), 0),
                None => {}
            }
            glib::Propagation::Stop
        });
        let own = self.clone();
        place.connect_scroll_event(move |place, event| {
            let (across, down) = match event.direction() {
                gdk::ScrollDirection::Smooth => event.delta(),
                gdk::ScrollDirection::Up => (0.0, -1.0),
                gdk::ScrollDirection::Down => (0.0, 1.0),
                gdk::ScrollDirection::Left => (-1.0, 0.0),
                gdk::ScrollDirection::Right => (1.0, 0.0),
                _ => return glib::Propagation::Stop,
            };
            let (x, y) = own.at(place, event.position());
            let (step, flags) = {
                let keys = own.keys.borrow();
                (if keys.way == Way::Same { STEP_ON_LINUX } else { STEP_ON_MAC }, keys.flags())
            };
            // A Mac counts how the page moves.
            own.say(&json!({ "t": "scroll", "dx": -across * step, "dy": -down * step, "x": x, "y": y, "p": true, "f": flags }));
            glib::Propagation::Stop
        });
    }

    /// What the other device sends beside the picture, and what the app of this one does.
    fn frame(self: &Rc<Self>, kind: Kind, body: &[u8]) {
        if kind == Kind::CloseAfter {
            if let Some(minutes) = body.first_chunk::<2>().map(|bytes| u16::from_be_bytes(*bytes).min(24 * 60)) {
                self.close_after.set(minutes.into());
                if self.greeted.get() {
                    self.say(&json!({ "t": "closeAfter", "minutes": minutes }));
                }
            }
            return;
        }
        if kind == Kind::Front {
            return window::present(&self.window);
        }
        if !self.greeted.replace(true) {
            // The other device drops what comes before it is ready, so this waits for its first frame.
            self.say(&json!({ "t": "hello", "system": "linux", "badge": true, "state": true, "reason": true, "closeAfter": self.close_after.get() }));
        }
        match kind {
            Kind::Geometry => self.set_size(body),
            Kind::Info => self.set_info(body),
            Kind::Moved => {
                if let Some((x, y, time)) = self.pressed.take() {
                    self.window.begin_move_drag(1, x, y, time);
                }
            }
            Kind::Level => {
                if let Some(level) = body.first().and_then(|step| self.levels.get(usize::from(*step))) {
                    self.setting.set(true);
                    level.set_active(true);
                    self.setting.set(false);
                }
                // On a slow connection it is lower than the one that the person chose, which keeps a dash.
                let used = body.first().map_or(0, |step| usize::from(*step));
                for (index, level) in self.levels.iter().enumerate() {
                    level.set_inconsistent(index == self.chosen.get() && index != used);
                }
            }
            Kind::Badge => self.set_badge(body),
            Kind::State => {
                let on = body.first() == Some(&1);
                if !self.ended.get() {
                    self.set_cover(on);
                }
            }
            Kind::Reason => self.set_ended(body),
            _ => {}
        }
    }

    fn set_cover(&self, on: bool) {
        self.covered.set(on);
        self.cover.set_visible(on);
        if on {
            // The other device let go of the keys itself.
            let _ = self.keys.borrow_mut().release();
            self.resume.grab_focus();
        }
    }

    /// The window takes the size of the app once, whole inside the screen.
    fn set_size(&self, body: &[u8]) {
        let message: Value = serde_json::from_slice(body).unwrap_or_default();
        let side = |name: &str| message[name].as_f64().filter(|side| (1.0..=20_000.0).contains(side));
        let (Some(width), Some(height)) = (side("w"), side("h")) else { return };
        self.size.set((width, height));
        if self.placed.replace(true) {
            return;
        }
        let Some(room) = window::work_area() else { return };
        // The bar of the window is beside its size.
        let bar = self.window.titlebar().map_or(0, |bar| bar.allocated_height());
        let scale = (f64::from(room.width()) / width).min(f64::from(room.height() - bar) / height).min(1.0);
        let (width, height) = ((width * scale) as i32, (height * scale) as i32);
        self.window.resize(width, height);
        self.window.move_(room.x() + (room.width() - width) / 2, room.y() + (room.height() - height - bar) / 2);
    }

    fn set_info(&self, body: &[u8]) {
        let Some((length, rest)) = body.split_first_chunk::<4>() else { return };
        let Some((about, picture)) = rest.split_at_checked(u32::from_be_bytes(*length) as usize) else { return };
        let about: Value = serde_json::from_slice(about).unwrap_or_default();
        let device: String = about["device"].as_str().unwrap_or_default().chars().filter(|letter| !letter.is_control()).take(80).collect();
        self.cover_words.set_text(&format!("{}{}", self.words.in_use, if device.is_empty() { self.words.other } else { &device }));
        self.keys.borrow_mut().way = match (about["system"].as_str(), about["terminal"] == true) {
            (Some("linux"), _) => Way::Same,
            (_, true) => Way::ToMacTerminal,
            _ => Way::ToMac,
        };
        if let Some(icon) = read_icon(picture).as_ref().and_then(marked) {
            self.window.set_icon(Some(&icon));
            if let Some(dock) = &*self.dock.borrow() {
                dock.icon(&icon);
            }
        }
        self.say(&json!({ "t": "quality", "level": LEVELS[self.chosen.get()] }));
    }

    /// The count that waits in the app, on the icon of this window in the dock.
    fn set_badge(&self, body: &[u8]) {
        let count = std::str::from_utf8(body).ok().and_then(crate::platform::app_mirror::clean_badge);
        if let Some(dock) = &*self.dock.borrow() {
            dock.count(count.as_deref());
        }
    }

    /// The other device ended the mirror and says why.
    fn set_ended(&self, body: &[u8]) {
        let Some(why) = body.first().and_then(|reason| self.words.unused.get(usize::from(*reason).wrapping_sub(1))) else { return };
        let minutes = body.get(1..3).map_or(30, |bytes| u16::from_be_bytes([bytes[0], bytes[1]]));
        let time = if minutes == 60 { "1 h".to_owned() } else { format!("{minutes} min") };
        let after = if std::ptr::eq(self.words, &SPANISH) { "Se cerró tras" } else { "Closed after" };
        self.ended.set(true);
        self.set_cover(true);
        self.resume.hide();
        self.cover_words.set_text(&format!("{after} {time} {why}"));
    }

    /// Ends this program, once the person could read why.
    fn leave(&self) {
        if self.ended.get() {
            glib::timeout_add_local_once(LAST_WORDS, gtk::main_quit);
        } else {
            gtk::main_quit();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_shape_inside_the_window() {
        assert_eq!(area((1440.0, 900.0), (1440.0, 900.0)), (0.0, 0.0, 1440.0, 900.0));
        assert_eq!(area((1000.0, 1000.0), (200.0, 100.0)), (0.0, 250.0, 1000.0, 500.0));
    }

    #[test]
    fn clicks_count_together_only_near_and_soon() {
        let one = Click::default().next(1, 1000, (10.0, 10.0), (400, 5.0));
        let two = one.next(1, 1300, (12.0, 10.0), (400, 5.0));
        assert_eq!((one.count, two.count), (1, 2));
        assert_eq!(two.next(1, 1400, (90.0, 10.0), (400, 5.0)).count, 1);
        assert_eq!(two.next(3, 1400, (12.0, 10.0), (400, 5.0)).count, 1);
        assert_eq!(two.next(1, 1701, (12.0, 10.0), (400, 5.0)).count, 1);
    }

    #[test]
    fn an_icon_of_another_device_is_a_small_png_or_nothing() {
        assert_eq!(read_icon(OURS).unwrap().dimensions(), (ICON, ICON));
        assert!(marked(&read_icon(OURS).unwrap()).is_some());
        assert!(read_icon(b"GIF89a").is_none() && read_icon(&OURS[..200]).is_none());
        let mut large = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(ICON + 1, 10).write_to(&mut large, image::ImageFormat::Png).unwrap();
        assert!(read_icon(large.get_ref()).is_none());
    }
}
