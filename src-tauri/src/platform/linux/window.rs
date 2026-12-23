//! The windows of the app in the terms of GTK. All of it runs on the main thread.
//!
//! The app runs on XWayland: a program of Wayland can neither choose where its window goes nor cover the screen, which the
//! launcher and Boards need.

use crate::platform::{Code, Native};
use gtk::{
    gdk,
    glib::{self, translate::FromGlibPtrNone},
    prelude::*,
};
use std::{path::PathBuf, ptr::null_mut};

const FAILED: Code = "windowUnavailable";

/// Chooses XWayland, before GTK starts. A desktop without it gives plain Wayland windows. The pages ask for files with
/// the picker of the desktop, and not with the one of GTK 3.
///
/// The portal takes the name of the app only before GTK speaks with it, so it hears it first.
///
/// The words are smoothed in greys, as in the rest of the desktop. GNOME 50 tells the programs of XWayland to use the
/// colors of the pixels all the same, and with some graphics (virtio) the lists and menus then show no words at all.
pub fn prepare() {
    std::env::set_var("GTK_USE_PORTAL", "1");
    gdk::set_allowed_backends("x11,*");
    let _ = super::portal::bus();
    if gtk::init().is_ok() {
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_xft_rgba(Some("none"));
        }
    }
}

/// The dialogs for files are windows of the desktop and not of the app.
pub const DIALOGS_STAY_BEHIND: bool = true;

/// The profile that all private pages share. Tauri gives the address of the app's own pages to each profile once, and
/// WebKit forgets it with an incognito page, so the second one never loads. This folder is in memory, only its person can
/// read it, and it goes when they sign out.
pub fn memory_profile() -> Option<PathBuf> {
    Some(glib::user_runtime_dir().join("lazy-worker-pages"))
}

pub fn with_native(window: &tauri::WebviewWindow, run: impl FnOnce(Native) + Send + 'static) -> Result<(), Code> {
    let own = window.clone();
    window
        .run_on_main_thread(move || {
            if let Ok(window) = own.gtk_window() {
                run(Native { window: window.as_ptr().cast(), view: null_mut() });
            }
        })
        .map_err(|_| FAILED)
}

pub fn of(native: Native) -> gtk::Window {
    // SAFETY: `with_native` made it from a live window of GTK, on this thread. This takes a reference of its own.
    unsafe { gtk::Window::from_glib_none(native.window.cast()) }
}

/// Brings a window to the front with the keyboard. The desktop gives it only to a request that says when the person asked.
pub fn present(window: &gtk::Window) {
    window.show_all();
    let now = window.window().and_then(|window| {
        // The clock comes back as a change of a property, which the window must hear.
        window.set_events(window.events() | gdk::EventMask::PROPERTY_CHANGE_MASK);
        window.downcast::<gdkx11::X11Window>().ok().map(|window| gdkx11::functions::x11_get_server_time(&window))
    });
    window.present_with_time(now.unwrap_or(gdk::ffi::GDK_CURRENT_TIME as u32));
}

/// The free area of the screen where the pointer is, without the bars of the desktop.
pub fn work_area() -> Option<gdk::Rectangle> {
    let display = gdk::Display::default()?;
    let pointer = display.default_seat().and_then(|seat| seat.pointer()).map(|pointer| pointer.position());
    let screen = pointer.and_then(|(_, x, y)| display.monitor_at_point(x, y));
    screen.or_else(|| display.primary_monitor()).or_else(|| display.monitor(0)).map(|screen| screen.workarea())
}
