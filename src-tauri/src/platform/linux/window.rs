//! The windows of the app in the terms of GTK. All of it runs on the main thread.
//!
//! The app runs on XWayland: a program of Wayland can neither choose where its window goes nor cover the screen, which the
//! launcher and Boards need.

use crate::platform::{Code, Native};
use gtk::{gdk, glib::translate::FromGlibPtrNone, prelude::*};
use std::ptr::null_mut;

const FAILED: Code = "windowUnavailable";

/// Chooses XWayland, before GTK starts. A desktop without it gives plain Wayland windows.
pub fn choose_display() {
    gdk::set_allowed_backends("x11,*");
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

/// The free area of the screen where the pointer is, without the bars of the desktop.
pub fn work_area() -> Option<gdk::Rectangle> {
    let display = gdk::Display::default()?;
    let pointer = display.default_seat().and_then(|seat| seat.pointer()).map(|pointer| pointer.position());
    let screen = pointer.and_then(|(_, x, y)| display.monitor_at_point(x, y));
    screen.or_else(|| display.primary_monitor()).or_else(|| display.monitor(0)).map(|screen| screen.workarea())
}
