//! The macOS adapter of `FloatingWindow`. All calls run on the main thread.
//!
//! - It never takes focus: the window cannot become key (tao's `focusable(false)` of the builder) and it is an
//!   `NSPanel` with the non-activating style, so a click on it does not bring Lazy Worker forward. Apple defines that
//!   style for a panel only, and the system reads it when the window is made, so the window changes its class to
//!   `MeetingPanel` (a subclass of `NSPanel`) before the style is set: the way `tauri-nspanel` does it.
//! - It shows on every Space and beside a full-screen call (`CanJoinAllSpaces`, `FullScreenAuxiliary`).
//! - The system never saves it for restoring (`restorable = false`, p7).
//! - Its material is a view behind the web view, which is transparent: `NSGlassEffectView` on macOS 26 (found by name,
//!   so the app still builds and runs on 12) and `NSVisualEffectView` before.

use crate::platform::{
    meeting_window::{FloatingWindow, Look, Native, RADIUS},
    Code,
};
use objc2::{
    define_class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
    ClassType, MainThreadOnly,
};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSPanel, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowOrderingMode, NSWindowStyleMask,
};
use std::sync::{atomic::AtomicBool, Arc};

define_class!(
    // SAFETY: a panel that never becomes key or main; AppKit's main-thread model is kept. Its one field repeats the
    // field of tao's window class, so both have the instance size that `object_setClass` needs.
    #[unsafe(super(NSPanel, NSWindow, objc2_app_kit::NSResponder, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LazyWorkerMeetingPanel"]
    #[ivars = AtomicBool]
    struct MeetingPanel;

    impl MeetingPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            false
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }
    }
);

/// Makes `window` a `MeetingPanel` when that is safe: an object may change its class only to one of the same instance
/// size. It answers whether it did; otherwise the window keeps tao's class and only gets the style.
///
/// SAFETY: runs on the main thread with a live window that no other thread uses.
unsafe fn into_panel(window: &NSWindow) -> bool {
    let panel = MeetingPanel::class();
    let object: &AnyObject = window.as_ref();
    if object.class().instance_size() != panel.instance_size() {
        return false;
    }
    AnyObject::set_class(object, panel);
    true
}

const FAILED: Code = "floatingWindowFailed";
/// `NSVisualEffectMaterialPopover`, which follows the light or dark appearance of the window.
const POPOVER: isize = 6;
/// `NSVisualEffectBlendingModeBehindWindow` and `NSVisualEffectStateActive`.
const BEHIND_WINDOW: isize = 0;
const ACTIVE: isize = 1;

/// Runs `run` with the native window and the web view of `window`, on the main thread.
pub fn with_native(window: &tauri::WebviewWindow, run: impl FnOnce(Native) + Send + 'static) -> Result<(), Code> {
    window.with_webview(move |webview| run(Native { window: webview.ns_window(), view: webview.inner() })).map_err(|_| FAILED)
}

pub fn adapter() -> Arc<dyn FloatingWindow> {
    Arc::new(Appkit)
}

struct Appkit;

impl FloatingWindow for Appkit {
    fn float(&self, native: Native) -> Result<Look, Code> {
        // SAFETY: the pointers come from a live Tauri window that the caller keeps alive, and this runs on the main
        // thread. Each message goes to a live AppKit object with the types that AppKit declares.
        unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            let web = native.view.cast::<NSView>().as_ref().ok_or(FAILED)?;
            let _: () = msg_send![window, setRestorable: false];
            let panel = into_panel(window);
            window.setStyleMask(window.styleMask() | NSWindowStyleMask::NonactivatingPanel);
            window.setCollectionBehavior(
                window.collectionBehavior()
                    | NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
            window.setHidesOnDeactivate(false);
            if panel {
                let _: () = msg_send![window, setBecomesKeyOnlyIfNeeded: true];
            }
            window.setHasShadow(true);
            let Some(parent) = web.superview() else { return Ok(Look::Plain) };
            let (backdrop, look) = material(parent.bounds()).ok_or(FAILED)?;
            backdrop.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
            parent.addSubview_positioned_relativeTo(&backdrop, NSWindowOrderingMode::Below, Some(web));
            window.invalidateShadow();
            Ok(look)
        }
    }

    fn present(&self, native: Native, visible: bool) -> Result<(), Code> {
        // SAFETY: as in `float`.
        let window = unsafe { native.window.cast::<NSWindow>().as_ref() }.ok_or(FAILED)?;
        if visible {
            // Orders the window to the front without making it key and without activating the app.
            window.orderFrontRegardless();
        } else {
            window.orderOut(None);
        }
        Ok(())
    }
}

/// The view that draws the material, and which one it is.
///
/// SAFETY: runs on the main thread; the classes are looked up by name and sent the messages their documentation lists.
unsafe fn material(frame: objc2_foundation::NSRect) -> Option<(Retained<NSView>, Look)> {
    if let Some(class) = AnyClass::get(c"NSGlassEffectView") {
        let alloc: Allocated<NSView> = msg_send![class, alloc];
        let view: Retained<NSView> = msg_send![alloc, initWithFrame: frame];
        let _: () = msg_send![&*view, setCornerRadius: RADIUS];
        return Some((view, Look::Glass));
    }
    let class = AnyClass::get(c"NSVisualEffectView")?;
    let alloc: Allocated<NSView> = msg_send![class, alloc];
    let view: Retained<NSView> = msg_send![alloc, initWithFrame: frame];
    let _: () = msg_send![&*view, setMaterial: POPOVER];
    let _: () = msg_send![&*view, setBlendingMode: BEHIND_WINDOW];
    let _: () = msg_send![&*view, setState: ACTIVE];
    view.setWantsLayer(true);
    let layer: *mut AnyObject = msg_send![&*view, layer];
    if let Some(layer) = layer.as_ref() {
        let _: () = msg_send![layer, setCornerRadius: RADIUS];
        let _: () = msg_send![layer, setMasksToBounds: true];
    }
    Some((view, Look::Blur))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `object_setClass` needs equal sizes. A panel adds no field to a window, so tao's window class (its own field
    /// after `NSWindow`) and `MeetingPanel` (the same field after `NSPanel`) match.
    #[test]
    fn the_panel_class_has_the_size_of_the_window_class() {
        assert_eq!(NSPanel::class().instance_size(), NSWindow::class().instance_size());
        assert_eq!(MeetingPanel::class().superclass(), Some(NSPanel::class()));
    }
}
