//! The Linux adapter of `WhiteboardHost`.
//!
//! The windows that draw over the screen are docks of XWayland: the one type that covers the bars of the desktop and a
//! full-screen application. The desktop gives the keyboard back to the window behind when one of ours hides, so nothing
//! here remembers another application.

use super::{bus, main_thread, portal, window};
use crate::platform::{
    whiteboard_host::{DisplayGeometry, HostEvent, HostWatch, OverlayInputMode, PointerPosition, WhiteboardHost},
    Code, Frame, Look, Native,
};
use gtk::{
    cairo, gdk,
    gio::{prelude::FileExt, DBusConnection, DBusSignalFlags, File, SignalSubscriptionId},
    glib::{self, SignalHandlerId, Variant, VariantDict},
    prelude::*,
};
use std::{cell::RefCell, fs, io::Cursor, sync::Arc, time::Duration};

const CAPTURE_FAILED: Code = "captureFailed";
/// How often the bar follows the pointer.
const DRAG_STEP: Duration = Duration::from_millis(8);
/// How long the desktop has for a picture of the screen, with its one question to the person.
const CAPTURE_WAIT: Duration = Duration::from_secs(60);

pub fn adapter() -> Arc<dyn WhiteboardHost> {
    Arc::new(Host)
}

struct Host;

fn monitors() -> Vec<gdk::Monitor> {
    let Some(display) = gdk::Display::default() else { return Vec::new() };
    (0..display.n_monitors()).filter_map(|at| display.monitor(at)).collect()
}

fn geometry(at: usize, monitor: &gdk::Monitor) -> DisplayGeometry {
    let (whole, work) = (monitor.geometry(), monitor.workarea());
    DisplayGeometry {
        id: format!("display-{}", at + 1),
        name: format!("Display {}", at + 1),
        x: whole.x().into(),
        y: whole.y().into(),
        width: whole.width().into(),
        height: whole.height().into(),
        visible_x: work.x().into(),
        visible_y: work.y().into(),
        visible_width: work.width().into(),
        visible_height: work.height().into(),
        scale: monitor.scale_factor().into(),
        primary: monitor.is_primary(),
    }
}

/// Moves a window without a title bar to its place.
fn place(window: &gtk::Window, frame: &Frame) {
    window.set_resizable(true);
    window.resize((frame.width.round() as i32).max(1), (frame.height.round() as i32).max(1));
    window.move_(frame.x.round() as i32, frame.y.round() as i32);
}

fn float(window: &gtk::Window, kind: gdk::WindowTypeHint) {
    window.set_type_hint(kind);
    window.set_skip_taskbar_hint(true);
    window.set_skip_pager_hint(true);
    window.set_keep_above(true);
    window.stick();
}

/// A window that draws over a screen.
struct Drawn {
    window: gtk::Window,
    frame: Frame,
    /// Whether it takes the pointer, or the marks only show.
    draws: bool,
}

/// The windows on the screen.
#[derive(Default)]
struct Shown {
    drawn: Vec<Drawn>,
    /// The bar and the board.
    tools: Vec<(gtk::Window, Frame)>,
}

thread_local! {
    static SHOWN: RefCell<Shown> = RefCell::default();
}

fn rectangle(frame: &Frame) -> cairo::RectangleInt {
    let whole = |value: f64| value.round() as i32;
    cairo::RectangleInt::new(whole(frame.x), whole(frame.y), whole(frame.width), whole(frame.height))
}

/// Where a window at `frame` takes the pointer: all of it but what the tools cover.
fn reach<'a>(frame: &Frame, tools: impl Iterator<Item = &'a Frame>) -> cairo::Region {
    let region = cairo::Region::create_rectangle(&rectangle(frame));
    for tool in tools {
        let _ = region.subtract_rectangle(&rectangle(tool));
    }
    region.translate(-(frame.x.round() as i32), -(frame.y.round() as i32));
    region
}

impl Shown {
    fn forget(&mut self, window: &gtk::Window) {
        self.drawn.retain(|shown| shown.window != *window);
        self.tools.retain(|(shown, _)| shown != window);
    }

    /// Leaves the pointer to the bar and to the board. The desktop chooses which window is over which, and a window that
    /// draws covers the whole screen, so it lets the pointer through where they are instead of counting on the order.
    fn share_the_pointer(&self) {
        for drawn in &self.drawn {
            let region = if drawn.draws { reach(&drawn.frame, self.tools.iter().map(|(_, frame)| frame)) } else { cairo::Region::create() };
            drawn.window.input_shape_combine_region(Some(&region));
        }
    }
}

fn change(change: impl FnOnce(&mut Shown)) {
    SHOWN.with_borrow_mut(|shown| {
        change(shown);
        shown.share_the_pointer();
    });
}

/// Notes where the bar or the board is, or that it hides.
fn note_tool(window: &gtk::Window, frame: Option<Frame>) {
    change(|shown| {
        shown.forget(window);
        shown.tools.extend(frame.map(|frame| (window.clone(), frame)));
    });
}

/// Follows a tool that the person drags, so the pointer keeps reaching it.
fn follow(window: &gtk::Window) {
    window.connect_configure_event(|window, event| {
        let ((x, y), (width, height)) = (event.position(), event.size());
        let frame = Frame { x: x.into(), y: y.into(), width: width.into(), height: height.into() };
        change(|shown| {
            if let Some((_, place)) = shown.tools.iter_mut().find(|(tool, _)| tool == window) {
                *place = frame;
            }
        });
        false
    });
}

impl WhiteboardHost for Host {
    fn recognize_ink(&self, width: u32, height: u32, pixels: &[u8]) -> Result<String, Code> {
        crate::platform::unix::handwriting::recognize(width, height, pixels)
    }

    fn is_main_thread(&self) -> bool {
        gtk::is_initialized_main_thread()
    }

    fn displays(&self) -> Vec<DisplayGeometry> {
        main_thread::run(|| monitors().iter().enumerate().map(|(at, monitor)| geometry(at, monitor)).collect()).unwrap_or_default()
    }

    /// Where the pointer was last over a window of XWayland, which every window that draws is.
    fn pointer_location(&self) -> Option<PointerPosition> {
        main_thread::run(|| {
            let (_, x, y) = gdk::Display::default()?.default_seat()?.pointer()?.position();
            Some(PointerPosition { x: x.into(), y: y.into() })
        })?
    }

    fn remember_previous_app(&self) {}
    fn restore_previous_app(&self) {}
    fn forget_previous_app(&self) {}

    fn dress_overlay(&self, native: Native) -> Result<(), Code> {
        let window = window::of(native);
        float(&window, gdk::WindowTypeHint::Dock);
        window.set_accept_focus(false);
        Ok(())
    }

    fn configure_overlay(&self, native: Native, frame: Frame, mode: OverlayInputMode) -> Result<(), Code> {
        let window = window::of(native);
        let draws = mode == OverlayInputMode::Interactive;
        // Hiding is what makes the desktop give the keyboard back, also when the marks stay on the screen.
        if mode == OverlayInputMode::Hidden || (!draws && window.accepts_focus()) {
            window.hide();
        }
        change(|shown| shown.forget(&window));
        if mode == OverlayInputMode::Hidden {
            return Ok(());
        }
        window.set_accept_focus(draws);
        place(&window, &frame);
        change(|shown| shown.drawn.push(Drawn { window: window.clone(), frame, draws }));
        if draws {
            window::present(&window);
        } else {
            window.show_all();
        }
        Ok(())
    }

    fn dress_controls(&self, native: Native) -> Result<Look, Code> {
        let window = window::of(native);
        float(&window, gdk::WindowTypeHint::Dock);
        // A click on the bar leaves the keyboard where it is.
        window.set_accept_focus(false);
        follow(&window);
        Ok(Look::Plain)
    }

    fn configure_controls(&self, native: Native, frame: Frame, visible: bool) -> Result<(), Code> {
        let window = window::of(native);
        if visible {
            place(&window, &frame);
            window.show_all();
            note_tool(&window, Some(frame));
        } else {
            window.hide();
            note_tool(&window, None);
        }
        Ok(())
    }

    /// The desktop moves no dock. The pointer is read, since GTK sends what it does over the drawing to that window.
    fn drag_controls(&self, native: Native) -> bool {
        let window = window::of(native);
        let screen = gdk::Screen::default().and_then(|screen| screen.root_window());
        let pointer = gdk::Display::default().and_then(|display| display.default_seat()).and_then(|seat| seat.pointer());
        let (Some(screen), Some(pointer)) = (screen, pointer) else { return false };
        let (_, start_x, start_y, _) = screen.device_position(&pointer);
        let (left, top) = window.position();
        glib::timeout_add_local(DRAG_STEP, move || {
            let (_, x, y, held) = screen.device_position(&pointer);
            window.move_(left + x - start_x, top + y - start_y);
            glib::ControlFlow::from(held.contains(gdk::ModifierType::BUTTON1_MASK) && window.is_visible())
        });
        true
    }

    fn dress_board(&self, native: Native) -> Result<Look, Code> {
        let window = window::of(native);
        float(&window, gdk::WindowTypeHint::Dialog);
        follow(&window);
        Ok(Look::Plain)
    }

    fn configure_board(&self, native: Native, frame: Frame, visible: bool, focus: bool) -> Result<(), Code> {
        let window = window::of(native);
        if !visible {
            window.hide();
            note_tool(&window, None);
            return Ok(());
        }
        place(&window, &frame);
        if focus {
            window::present(&window);
        } else {
            window.show_all();
        }
        note_tool(&window, Some(frame));
        Ok(())
    }

    fn restore(&self, native: Native) -> Result<(), Code> {
        change(|shown| shown.forget(&window::of(native)));
        Ok(())
    }

    fn watch(&self, on_event: Box<dyn Fn(HostEvent) + Send + Sync>) -> Result<Box<dyn HostWatch>, Code> {
        let on_event: Arc<dyn Fn(HostEvent) + Send + Sync> = on_event.into();
        let watched = main_thread::run(move || WATCH.set(Some(Heard::start(&on_event))));
        watched.map(|()| Box::new(Watch) as Box<dyn HostWatch>).ok_or("whiteboardHostFailed")
    }

    /// No desktop of Linux has a window to share with other people, so the interface does not offer it.
    fn share_png(&self, _: &tauri::AppHandle, _: Vec<u8>) -> Result<(), Code> {
        Err("shareUnavailable")
    }

    fn capture_rect_png(&self, frame: Frame) -> Result<Vec<u8>, Code> {
        if !(frame.width > 0.0 && frame.height > 0.0 && frame.x.is_finite() && frame.y.is_finite()) {
            return Err("badRequest");
        }
        let screens = self.displays();
        let picture = whole_screen()?;
        let spot = pixels(&frame, &screens, picture.width(), picture.height()).ok_or(CAPTURE_FAILED)?;
        let mut png = Cursor::new(Vec::new());
        picture.crop_imm(spot.0, spot.1, spot.2, spot.3).write_to(&mut png, image::ImageFormat::Png).map_err(|_| CAPTURE_FAILED)?;
        Ok(png.into_inner())
    }
}

/// A picture of all the screens, from the desktop. It asks the person the first time. The file that it leaves goes away.
fn whole_screen() -> Result<image::DynamicImage, Code> {
    let options = VariantDict::new(None);
    options.insert("interactive", false);
    let answer = portal::request(
        "org.freedesktop.portal.Screenshot",
        "Screenshot",
        options,
        |options| Variant::tuple_from_iter(["".to_variant(), options]),
        CAPTURE_WAIT,
    );
    let uri = answer.map_err(|_| CAPTURE_FAILED)?.lookup::<String>("uri").ok().flatten().ok_or(CAPTURE_FAILED)?;
    let file = File::for_uri(&uri).path().ok_or(CAPTURE_FAILED)?;
    let bytes = fs::read(&file);
    let _ = fs::remove_file(&file);
    image::load_from_memory(&bytes.map_err(|_| CAPTURE_FAILED)?).map_err(|_| CAPTURE_FAILED)
}

/// The place of `frame` in a picture of all the screens of this size: left, top, width and height.
fn pixels(frame: &Frame, screens: &[DisplayGeometry], width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    let (left, top) = (screens.iter().map(|screen| screen.x).reduce(f64::min)?, screens.iter().map(|screen| screen.y).reduce(f64::min)?);
    let right = screens.iter().map(|screen| screen.x + screen.width).reduce(f64::max)?;
    let bottom = screens.iter().map(|screen| screen.y + screen.height).reduce(f64::max)?;
    let (across, down) = (f64::from(width) / (right - left), f64::from(height) / (bottom - top));
    let at = |place: f64, scale: f64, end: u32| ((place * scale).round().max(0.0) as u32).min(end);
    let (x, y) = (at(frame.x - left, across, width), at(frame.y - top, down, height));
    let (end_x, end_y) = (at(frame.x + frame.width - left, across, width), at(frame.y + frame.height - top, down, height));
    (end_x > x && end_y > y).then(|| (x, y, end_x - x, end_y - y))
}

thread_local! {
    /// What the main thread hears for the watch. There is one at a time.
    static WATCH: RefCell<Option<Heard>> = const { RefCell::new(None) };
}

struct Heard {
    screen: Option<(gdk::Screen, Vec<SignalHandlerId>)>,
    login: Option<(DBusConnection, Vec<SignalSubscriptionId>)>,
}

impl Heard {
    fn start(on_event: &Arc<dyn Fn(HostEvent) + Send + Sync>) -> Self {
        let screen = gdk::Screen::default().map(|screen| {
            let (monitors, size) = (on_event.clone(), on_event.clone());
            let heard = vec![
                screen.connect_monitors_changed(move |_| monitors(HostEvent::DisplaysChanged)),
                screen.connect_size_changed(move |_| size(HostEvent::DisplaysChanged)),
            ];
            (screen, heard)
        });
        let login = bus::system().ok().map(|bus| {
            let (sleep, lock) = (on_event.clone(), on_event.clone());
            let heard = vec![
                bus.signal_subscribe(
                    Some(bus::LOGIN.service),
                    Some(bus::LOGIN.interface),
                    Some("PrepareForSleep"),
                    Some(bus::LOGIN.path),
                    None,
                    DBusSignalFlags::NONE,
                    move |_, _, _, _, _, starts| {
                        if starts.child_value(0).get() == Some(true) {
                            sleep(HostEvent::SystemWillSleep);
                        }
                    },
                ),
                bus.signal_subscribe(
                    Some(bus::LOGIN.service),
                    Some("org.freedesktop.DBus.Properties"),
                    Some("PropertiesChanged"),
                    None,
                    Some("org.freedesktop.login1.Session"),
                    DBusSignalFlags::NONE,
                    move |_, _, _, _, _, change| {
                        let changed = VariantDict::new(Some(&change.child_value(1)));
                        if changed.lookup::<bool>("LockedHint").ok().flatten() == Some(true) {
                            lock(HostEvent::ScreenLocked);
                        }
                    },
                ),
            ];
            (bus, heard)
        });
        Self { screen, login }
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        if let Some((screen, heard)) = self.screen.take() {
            heard.into_iter().for_each(|id| screen.disconnect(id));
        }
        if let Some((bus, heard)) = self.login.take() {
            heard.into_iter().for_each(|id| bus.signal_unsubscribe(id));
        }
    }
}

struct Watch;

impl HostWatch for Watch {}

impl Drop for Watch {
    fn drop(&mut self) {
        glib::idle_add_once(|| drop(WATCH.take()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(x: f64, y: f64, width: f64, height: f64) -> DisplayGeometry {
        DisplayGeometry {
            id: String::new(), name: String::new(), x, y, width, height,
            visible_x: x, visible_y: y, visible_width: width, visible_height: height, scale: 1.0, primary: true,
        }
    }

    #[test]
    fn the_pointer_goes_to_the_bar_wherever_the_desktop_puts_it() {
        let frame = |x, y, width, height| Frame { x, y, width, height };
        let region = reach(&frame(1920.0, 0.0, 1280.0, 800.0), [frame(2200.0, 46.0, 754.0, 46.0)].iter());
        assert!(region.contains_point(100, 60) && region.contains_point(1279, 799));
        assert!(!region.contains_point(300, 60) && !region.contains_point(1033, 91));
        assert!(region.contains_point(1034, 60) && region.contains_point(300, 92));
    }

    #[test]
    fn a_place_of_the_screen_is_found_in_a_picture_of_all_of_them() {
        let frame = |x, y, width, height| Frame { x, y, width, height };
        let two = [screen(-1920.0, 0.0, 1920.0, 1080.0), screen(0.0, 0.0, 1280.0, 800.0)];
        assert_eq!(pixels(&frame(0.0, 0.0, 100.0, 50.0), &two, 3200, 1080), Some((1920, 0, 100, 50)));
        // A picture with twice the pixels, and a place that goes past the end.
        assert_eq!(pixels(&frame(-1920.0, 1000.0, 10.0, 500.0), &two, 6400, 2160), Some((0, 2000, 20, 160)));
        assert_eq!(pixels(&frame(5000.0, 0.0, 10.0, 10.0), &two, 3200, 1080), None);
        assert_eq!(pixels(&frame(0.0, 0.0, 10.0, 10.0), &[], 3200, 1080), None);
    }
}
