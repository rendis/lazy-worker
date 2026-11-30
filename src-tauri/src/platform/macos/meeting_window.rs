//! The macOS adapter of `FloatingWindow`. All calls run on the main thread.
//!
//! - It never takes focus: the window cannot become key (tao's `focusable(false)` of the builder) and it has the
//!   non-activating style, so a click on it does not bring Lazy Worker forward.
//! - It shows on every Space and beside a full-screen call (`CanJoinAllSpaces`, `FullScreenAuxiliary`).
//! - The system never saves it for restoring (`restorable = false`, p7).
//! - Its material is a view behind the web view, which is transparent: `NSGlassEffectView` on macOS 26 (found by name,
//!   so the app still builds and runs on 12) and `NSVisualEffectView` before.

use crate::platform::{
    meeting_window::{FloatingWindow, Look, Native, RADIUS},
    Code,
};
use objc2::{
    msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowOrderingMode, NSWindowStyleMask};
use std::sync::Arc;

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
            window.setStyleMask(window.styleMask() | NSWindowStyleMask::NonactivatingPanel);
            window.setCollectionBehavior(
                window.collectionBehavior()
                    | NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
            window.setHidesOnDeactivate(false);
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
