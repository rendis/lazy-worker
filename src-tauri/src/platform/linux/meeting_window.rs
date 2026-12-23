//! The Linux adapter of `FloatingWindow`. The window stands above the others on every desktop and takes the keyboard only
//! while the person writes in it. GNOME gives a window no material, so the page draws its own background.

use super::window;
use crate::platform::{Code, FloatingWindow, Frame, Look, Native};
use gtk::{gdk, glib, prelude::*};
use std::sync::Arc;

pub use window::with_native;

pub fn adapter() -> Arc<dyn FloatingWindow> {
    Arc::new(Floating)
}

struct Floating;

impl FloatingWindow for Floating {
    fn float(&self, native: Native) -> Result<Look, Code> {
        let window = window::of(native);
        window.set_type_hint(gdk::WindowTypeHint::Utility);
        window.set_skip_pager_hint(true);
        window.set_focus_on_map(false);
        window.set_accept_focus(false);
        window.set_keep_above(true);
        window.stick();
        Ok(Look::Plain)
    }

    fn present(&self, native: Native, visible: bool) -> Result<(), Code> {
        let window = window::of(native);
        if visible {
            window.show_all();
        } else {
            window.hide();
        }
        Ok(())
    }

    fn edit_notes(&self, native: Native, editing: bool) -> Result<(), Code> {
        let window = window::of(native);
        window.set_accept_focus(editing);
        if editing {
            window::present(&window);
        }
        Ok(())
    }

    fn reshape(&self, native: Native, frame: Frame, done: Box<dyn FnOnce() + Send>) -> Result<(), Code> {
        let window = window::of(native);
        window.move_(frame.x.round() as i32, frame.y.round() as i32);
        window.resize(frame.width.round() as i32, frame.height.round() as i32);
        glib::idle_add_local_once(done);
        Ok(())
    }

    fn restore(&self, _: Native) -> Result<(), Code> {
        Ok(())
    }

    /// Not read yet, so a window that stands still counts as let go.
    fn dragging(&self) -> bool {
        false
    }
}
