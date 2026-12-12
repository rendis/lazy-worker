//! The macOS adapter of `FloatingWindow`. All calls run on the main thread.
//!
//! - It takes focus only during deliberate note editing. The builder uses `focusable(false)` and the window is an
//!   `NSPanel` with the non-activating style, so a click on it does not bring Lazy Worker forward. Apple defines that
//!   style for a panel only, and the system reads it when the window is made, so the window changes its class to
//!   `MeetingPanel` (a subclass of `NSPanel`) before the style is set: the way `tauri-nspanel` does it.
//! - It shows on every Space and beside a full-screen call (`CanJoinAllSpaces`, `FullScreenAuxiliary`).
//! - The system never saves it for restoring (`restorable = false`, p7).
//! - Its material is a view behind the web view, which is transparent: `NSGlassEffectView` on macOS 26 (found by name,
//!   so the app still builds and runs on 12) and `NSVisualEffectView` before.

use crate::platform::{
    meeting_window::{FloatingWindow, Frame, Look, Native, RADIUS},
    Code,
};
use objc2::{
    define_class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
    ClassType, MainThreadOnly,
};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSAutoresizingMaskOptions, NSPanel, NSScreen, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowOrderingMode, NSWindowStyleMask,
};
use std::collections::HashMap;
use std::sync::{atomic::AtomicBool, Arc, Mutex};

/// How long a change of shape glides, in seconds. `RESHAPE_MS` in `src/meetings/floating.ts` waits as long.
const RESHAPE_SECONDS: f64 = 0.22;

/// The person asked for less motion (Accessibility > Display > Reduce motion).
fn reduced_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

define_class!(
    // SAFETY: a panel that becomes key only to edit notes and never becomes main; AppKit's main-thread model is kept. Its one field repeats the
    // field of tao's window class, so both have the instance size that `object_setClass` needs.
    #[unsafe(super(NSPanel, NSWindow, objc2_app_kit::NSResponder, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LazyWorkerMeetingPanel"]
    #[ivars = AtomicBool]
    struct MeetingPanel;

    impl MeetingPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            // Only the explicit Notes action clears this flag. Other clicks must leave the call focused.
            !self.becomesKeyOnlyIfNeeded()
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }
    }
);

/// Makes `window` a `MeetingPanel` when that is safe: an object may change its class only to one of the same instance
/// size. It answers the class the window had, or `None` when it did not change: then the window keeps tao's class and
/// only gets the style.
///
/// SAFETY: runs on the main thread with a live window that no other thread uses.
unsafe fn into_panel(window: &NSWindow) -> Option<&'static AnyClass> {
    let panel = MeetingPanel::class();
    let object: &AnyObject = window.as_ref();
    if object.class().instance_size() != panel.instance_size() {
        return None;
    }
    Some(AnyObject::set_class(object, panel))
}

/// Gives `window` the class it had before `into_panel`, as `tauri-nspanel`'s `to_window` does before a close: tao
/// releases the window at its close, and AppKit must not release it a second time.
///
/// SAFETY: as `into_panel`; `original` is the class that `into_panel` answered for this window.
unsafe fn out_of_panel(window: &NSWindow, original: &AnyClass) {
    let object: &AnyObject = window.as_ref();
    if object.class().instance_size() == original.instance_size() {
        AnyObject::set_class(object, original);
    }
    window.setReleasedWhenClosed(false);
}

/// Runs AppKit calls so that an Objective-C exception becomes an error code, never an abort of the app (Rust cannot
/// unwind through the callback that tao runs on the main thread).
fn guarded<T>(run: impl FnOnce() -> Result<T, Code> + std::panic::UnwindSafe) -> Result<T, Code> {
    match objc2::exception::catch(run) {
        Ok(result) => result,
        Err(exception) => {
            eprintln!("An AppKit call of the meeting window raised: {exception:?}");
            Err(FAILED)
        }
    }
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
    Arc::new(Appkit { original: Mutex::default() })
}

/// A recording may still show its farewell while the preview opens. Keep each original class by window.
struct Appkit {
    original: Mutex<HashMap<usize, usize>>,
}

impl FloatingWindow for Appkit {
    fn float(&self, native: Native) -> Result<Look, Code> {
        guarded(std::panic::AssertUnwindSafe(|| self.dress(native)))
    }

    fn present(&self, native: Native, visible: bool) -> Result<(), Code> {
        guarded(std::panic::AssertUnwindSafe(|| {
            // SAFETY: as in `dress`.
            let window = unsafe { native.window.cast::<NSWindow>().as_ref() }.ok_or(FAILED)?;
            if visible {
                // Orders the window to the front without making it key and without activating the app.
                window.orderFrontRegardless();
            } else {
                if let Some(panel) = window.downcast_ref::<MeetingPanel>() {
                    panel.setBecomesKeyOnlyIfNeeded(true);
                }
                window.orderOut(None);
            }
            Ok(())
        }))
    }

    fn edit_notes(&self, native: Native, editing: bool) -> Result<(), Code> {
        guarded(std::panic::AssertUnwindSafe(|| {
            // SAFETY: as in `dress`. A window that could not become a panel must never activate the app.
            let window = unsafe { native.window.cast::<NSWindow>().as_ref() }.ok_or(FAILED)?;
            let panel = window.downcast_ref::<MeetingPanel>().ok_or(FAILED)?;
            if editing {
                if !panel.isVisible() {
                    return Err(FAILED);
                }
                let web = unsafe { native.view.cast::<NSView>().as_ref() }.ok_or(FAILED)?;
                panel.setBecomesKeyOnlyIfNeeded(false);
                panel.makeKeyWindow();
                if panel.isKeyWindow() && panel.makeFirstResponder(Some(web)) {
                    return Ok(());
                }
            }
            panel.setBecomesKeyOnlyIfNeeded(true);
            if panel.isVisible() && panel.isKeyWindow() {
                // Let AppKit return keyboard input to the previous window in one display pass. The
                // resignKeyWindow callback is for AppKit itself to send.
                panel.orderOut(None);
                panel.orderFrontRegardless();
            }
            if editing { Err(FAILED) } else { Ok(()) }
        }))
    }

    fn set_opacity(&self, native: Native, opacity: u8) -> Result<(), Code> {
        guarded(std::panic::AssertUnwindSafe(|| {
            // SAFETY: as in `dress`.
            let window = unsafe { native.window.cast::<NSWindow>().as_ref() }.ok_or(FAILED)?;
            window.setAlphaValue(f64::from(opacity) / 100.0);
            Ok(())
        }))
    }

    fn reshape(&self, native: Native, frame: Frame, done: Box<dyn FnOnce() + Send>) -> Result<(), Code> {
        guarded(std::panic::AssertUnwindSafe(|| {
            // SAFETY: as in `dress`.
            let window = unsafe { native.window.cast::<NSWindow>().as_ref() }.ok_or(FAILED)?;
            let marker = objc2::MainThreadMarker::new().ok_or(FAILED)?;
            // AppKit counts from the bottom left of the main screen (the first one); the frame counts from its top left.
            let screens = NSScreen::screens(marker);
            let main = screens.firstObject().ok_or(FAILED)?;
            let height = main.frame().size.height;
            let rect = objc2_foundation::NSRect::new(
                objc2_foundation::NSPoint::new(frame.x, height - frame.y - frame.height),
                objc2_foundation::NSSize::new(frame.width, frame.height),
            );
            // A glide of a fixed time, so the page knows when it ends (`RESHAPE_SECONDS`, `RESHAPE_MS` of
            // `floating.ts`). `setFrame:display:animate:` takes 0.2 s for every 150 points of change and blocks the
            // main thread meanwhile, so a large change still moved when the page showed its content again.
            let seconds = if reduced_motion() { 0.0 } else { RESHAPE_SECONDS };
            let changes = block2::RcBlock::new(move |context: std::ptr::NonNull<NSAnimationContext>| {
                // SAFETY: AppKit passes the context of this group, alive for the call.
                unsafe { context.as_ref() }.setDuration(seconds);
                window.animator().setFrame_display(rect, true);
            });
            let done = Mutex::new(Some(done));
            let finished = block2::RcBlock::new(move || {
                if let Some(done) = done.lock().unwrap().take() {
                    done();
                }
            });
            NSAnimationContext::runAnimationGroup_completionHandler(&changes, Some(&finished));
            Ok(())
        }))
    }

    fn restore(&self, native: Native) -> Result<(), Code> {
        guarded(std::panic::AssertUnwindSafe(|| {
            // SAFETY: as in `dress`.
            let window = unsafe { native.window.cast::<NSWindow>().as_ref() }.ok_or(FAILED)?;
            let original = self.original.lock().unwrap().remove(&(native.window as usize));
            if let Some(class) = original {
                // SAFETY: `class` came from `into_panel` for this window, which is alive.
                unsafe { out_of_panel(window, &*(class as *const AnyClass)) };
            }
            Ok(())
        }))
    }
}

impl Appkit {
    fn dress(&self, native: Native) -> Result<Look, Code> {
        // SAFETY: the pointers come from a live Tauri window that the caller keeps alive, and this runs on the main
        // thread. Each message goes to a live AppKit object with the types that AppKit declares.
        unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            let web = native.view.cast::<NSView>().as_ref().ok_or(FAILED)?;
            let _: () = msg_send![window, setRestorable: false];
            let original = into_panel(window);
            let panel = original.is_some();
            if let Some(class) = original {
                self.original.lock().unwrap().insert(native.window as usize, class as *const AnyClass as usize);
            }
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

    /// A window that became a panel gets its class back, and the round trip leaves it a plain `NSWindow`.
    #[test]
    fn the_class_swap_round_trips() {
        // SAFETY: a window that this test makes and keeps to itself; it is never shown.
        unsafe {
            // AppKit makes windows on the main thread only; a test thread gets an exception, and the test ends there.
            let made = objc2::exception::catch(|| {
                let alloc: Allocated<NSWindow> = msg_send![NSWindow::class(), alloc];
                let frame = objc2_foundation::NSRect::new(objc2_foundation::NSPoint::new(0.0, 0.0), objc2_foundation::NSSize::new(10.0, 10.0));
                let window: Retained<NSWindow> = msg_send![
                    alloc,
                    initWithContentRect: frame,
                    styleMask: NSWindowStyleMask::Borderless,
                    backing: 2usize,
                    defer: true
                ];
                window
            });
            let Ok(window) = made else { return };
            let original = into_panel(&window).expect("the sizes match");
            assert_eq!(original, NSWindow::class());
            assert_eq!(AnyObject::class(window.as_ref()), MeetingPanel::class());
            let panel = window.downcast_ref::<MeetingPanel>().unwrap();
            panel.setBecomesKeyOnlyIfNeeded(true);
            assert!(!panel.canBecomeKeyWindow());
            panel.setBecomesKeyOnlyIfNeeded(false);
            assert!(panel.canBecomeKeyWindow());
            assert!(!panel.canBecomeMainWindow());
            panel.setBecomesKeyOnlyIfNeeded(true);
            assert!(!panel.canBecomeKeyWindow());
            out_of_panel(&window, original);
            assert_eq!(AnyObject::class(window.as_ref()), NSWindow::class());
            assert!(!window.isReleasedWhenClosed());
        }
    }

    #[test]
    fn an_objective_c_exception_becomes_a_code() {
        let result: Result<(), Code> = guarded(|| {
            // SAFETY: `NSArray` raises for an index out of range; the guard catches it.
            unsafe {
                let array: Retained<AnyObject> = msg_send![AnyClass::get(c"NSArray").unwrap(), array];
                let _: *mut AnyObject = msg_send![&*array, objectAtIndex: 3usize];
            }
            Ok(())
        });
        assert_eq!(result, Err(FAILED));
    }
}
