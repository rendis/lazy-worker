//! The macOS adapter of `LauncherWindow`. All calls run on the main thread.
//!
//! - Uses a subclass of `NSPanel` (`LazyWorkerLauncherPanel`) with `NonactivatingPanel` so it floats over every Space
//!   and full-screen app (`CanJoinAllSpaces | FullScreenAuxiliary`), becomes key for typing, and never becomes main.
//! - Activates only the current accessory app without `ActivateAllWindows` so hidden/background Lazy Worker windows stay
//!   where they are, and restores the previously active app when dismissed without launching another window.

use crate::platform::{
    launcher_window::LauncherWindow,
    meeting_window::{Look, Native, RADIUS},
    Code,
};
use objc2::{
    define_class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
    ClassType, MainThreadOnly,
};
use objc2_app_kit::{
    NSApplicationActivationOptions, NSAutoresizingMaskOptions, NSPanel, NSRunningApplication,
    NSScreen, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowOrderingMode,
    NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::{
    collections::HashMap,
    sync::{atomic::AtomicBool, Arc, Mutex},
};

const FAILED: Code = "launcherWindowFailed";
/// `NSStatusWindowLevel`: floats above normal windows, floating palettes, and full-screen spaces.
const STATUS_LEVEL: isize = 25;
/// `NSVisualEffectMaterialPopover`, `NSVisualEffectBlendingModeBehindWindow`, `NSVisualEffectStateActive`.
const POPOVER: isize = 6;
const BEHIND_WINDOW: isize = 0;
const ACTIVE: isize = 1;
/// Vertical placement from the top of the screen's visible frame (fraction of screen height).
const TOP_FRACTION: f64 = 0.18;
const MARGIN: f64 = 16.0;

define_class!(
    // SAFETY: a panel that always accepts key focus for typing and never becomes the main window.
    // Its ivar matches tao's window class size so `object_setClass` is valid.
    #[unsafe(super(NSPanel, NSWindow, objc2_app_kit::NSResponder, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LazyWorkerLauncherPanel"]
    #[ivars = AtomicBool]
    struct LauncherPanel;

    impl LauncherPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }
    }
);

/// Turns a tao window into `panel` and returns its own class. `whiteboard_host.rs` shares it, and the helpers below.
///
/// SAFETY: runs on the main thread with a live window.
pub(super) unsafe fn into_panel(window: &NSWindow, panel: &'static AnyClass) -> Option<&'static AnyClass> {
    let object: &AnyObject = window.as_ref();
    if object.class().instance_size() != panel.instance_size() {
        return None;
    }
    Some(AnyObject::set_class(object, panel))
}

/// SAFETY: `original` is the class returned by `into_panel` for this window.
pub(super) unsafe fn out_of_panel(window: &NSWindow, original: &AnyClass) {
    let object: &AnyObject = window.as_ref();
    if object.class().instance_size() == original.instance_size() {
        AnyObject::set_class(object, original);
    }
    window.setReleasedWhenClosed(false);
}

pub(super) fn guarded<T>(failed: Code, run: impl FnOnce() -> Result<T, Code> + std::panic::UnwindSafe) -> Result<T, Code> {
    match objc2::exception::catch(run) {
        Ok(result) => result,
        Err(exception) => {
            eprintln!("An AppKit call raised ({failed}): {exception:?}");
            Err(failed)
        }
    }
}

/// The process of the app in front, unless it is Lazy Worker itself.
pub(super) fn frontmost_other_app() -> Option<i32> {
    let own_pid = NSRunningApplication::currentApplication().processIdentifier();
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier())
        .filter(|&pid| pid != own_pid)
}

/// Brings the app of a process forward, if it still runs.
pub(super) fn activate(pid: i32) {
    if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
        #[allow(deprecated)]
        let options = NSApplicationActivationOptions::ActivateIgnoringOtherApps;
        #[allow(deprecated)]
        let _ = app.activateWithOptions(options);
    }
}

/// The screen under the current pointer location, or the main screen as fallback.
fn active_screen(marker: objc2::MainThreadMarker) -> Option<Retained<NSScreen>> {
    // SAFETY: `NSEvent.mouseLocation` is a class property returning screen coordinates in AppKit points.
    let mouse: Option<NSPoint> = unsafe {
        AnyClass::get(c"NSEvent").map(|cls| msg_send![cls, mouseLocation])
    };
    let screens = NSScreen::screens(marker);
    if let Some(point) = mouse {
        for screen in screens.iter() {
            let frame = screen.frame();
            let inside_x = point.x >= frame.origin.x && point.x <= frame.origin.x + frame.size.width;
            let inside_y = point.y >= frame.origin.y && point.y <= frame.origin.y + frame.size.height;
            if inside_x && inside_y {
                return Some(screen);
            }
        }
    }
    NSScreen::mainScreen(marker).or_else(|| screens.firstObject())
}

/// SAFETY: runs on the main thread; classes are looked up by name.
pub(super) unsafe fn material(frame: NSRect) -> Option<(Retained<NSView>, Look)> {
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

struct Appkit {
    original: Mutex<HashMap<usize, usize>>,
    /// PID of the frontmost app before the launcher appeared, to return focus on dismiss.
    previous_pid: Mutex<Option<i32>>,
}

pub fn adapter() -> Arc<dyn LauncherWindow> {
    Arc::new(Appkit {
        original: Mutex::default(),
        previous_pid: Mutex::default(),
    })
}

impl LauncherWindow for Appkit {
    fn dress(&self, native: Native) -> Result<Look, Code> {
        guarded(FAILED, std::panic::AssertUnwindSafe(|| unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            let web = native.view.cast::<NSView>().as_ref().ok_or(FAILED)?;
            let _: () = msg_send![window, setRestorable: false];
            let original = into_panel(window, LauncherPanel::class());
            let is_panel = original.is_some();
            if let Some(class) = original {
                if let Ok(mut map) = self.original.lock() {
                    map.insert(native.window as usize, class as *const AnyClass as usize);
                }
            }
            window.setStyleMask(window.styleMask() | NSWindowStyleMask::NonactivatingPanel);
            if is_panel {
                let _: () = msg_send![window, setFloatingPanel: true];
                let _: () = msg_send![window, setBecomesKeyOnlyIfNeeded: false];
            }
            window.setCollectionBehavior(
                window.collectionBehavior()
                    | NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
            window.setLevel(STATUS_LEVEL);
            window.setHidesOnDeactivate(false);
            window.setHasShadow(true);
            let Some(parent) = web.superview() else {
                return Ok(Look::Plain);
            };
            let (backdrop, look) = material(parent.bounds()).ok_or(FAILED)?;
            backdrop.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            parent.addSubview_positioned_relativeTo(
                &backdrop,
                NSWindowOrderingMode::Below,
                Some(web),
            );
            window.invalidateShadow();
            Ok(look)
        }))
    }

    fn show(&self, native: Native, width: f64, height: f64) -> Result<(), Code> {
        guarded(FAILED, std::panic::AssertUnwindSafe(|| unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            let web = native.view.cast::<NSView>().as_ref().ok_or(FAILED)?;
            let marker = objc2::MainThreadMarker::new().ok_or(FAILED)?;

            // Remember the previously active app when it is not Lazy Worker itself.
            if let Ok(mut slot) = self.previous_pid.lock() {
                *slot = frontmost_other_app();
            }

            // Center horizontally on the screen under the pointer, anchored in its upper third.
            if let Some(screen) = active_screen(marker) {
                let area = screen.visibleFrame();
                let w = width.min((area.size.width - MARGIN * 2.0).max(320.0));
                let h = height.min((area.size.height - MARGIN * 2.0).max(60.0));
                let x = area.origin.x + ((area.size.width - w) / 2.0).round();
                let top = area.origin.y + area.size.height - (area.size.height * TOP_FRACTION).round();
                let y = (top - h).max(area.origin.y + MARGIN);
                let frame = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
                window.setFrame_display(frame, true);
            }

            // Make the non-activating panel key directly so background Lazy Worker windows stay untouched
            // while typing goes straight to the launcher webview (same proven pattern as `meeting_window`).
            if let Some(panel) = window.downcast_ref::<LauncherPanel>() {
                panel.setFloatingPanel(true);
                panel.setBecomesKeyOnlyIfNeeded(false);
                panel.orderFrontRegardless();
                panel.makeKeyWindow();
            } else {
                window.makeKeyAndOrderFront(None);
            }
            if !window.isKeyWindow() {
                #[allow(deprecated)]
                let options = NSApplicationActivationOptions::ActivateIgnoringOtherApps;
                #[allow(deprecated)]
                let _ = NSRunningApplication::currentApplication().activateWithOptions(options);
                window.makeKeyAndOrderFront(None);
            }
            let _ = window.makeFirstResponder(Some(web));
            window.invalidateShadow();
            Ok(())
        }))
    }

    fn resize(&self, native: Native, height: f64) -> Result<(), Code> {
        guarded(FAILED, std::panic::AssertUnwindSafe(|| unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            let current = window.frame();
            let marker = objc2::MainThreadMarker::new().ok_or(FAILED)?;
            let max_height = window
                .screen()
                .or_else(|| NSScreen::mainScreen(marker))
                .map_or(600.0, |screen| (screen.visibleFrame().size.height - MARGIN * 2.0).max(80.0));
            let next_height = height.clamp(60.0, max_height).round();
            if (current.size.height - next_height).abs() < 1.0 {
                return Ok(());
            }
            // Keep the top edge fixed (AppKit origin is bottom-left).
            let top = current.origin.y + current.size.height;
            let next_y = top - next_height;
            let frame = NSRect::new(
                NSPoint::new(current.origin.x, next_y),
                NSSize::new(current.size.width, next_height),
            );
            window.setFrame_display(frame, true);
            window.invalidateShadow();
            Ok(())
        }))
    }

    fn hide(&self, native: Native, restore_previous: bool) -> Result<(), Code> {
        guarded(FAILED, std::panic::AssertUnwindSafe(|| unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            window.orderOut(None);
            let previous = self.previous_pid.lock().ok().and_then(|mut slot| slot.take());
            if restore_previous {
                if let Some(pid) = previous {
                    activate(pid);
                }
            }
            Ok(())
        }))
    }

    fn restore(&self, native: Native) -> Result<(), Code> {
        guarded(FAILED, std::panic::AssertUnwindSafe(|| unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            let original = self
                .original
                .lock()
                .ok()
                .and_then(|mut map| map.remove(&(native.window as usize)));
            if let Some(class) = original {
                out_of_panel(window, &*(class as *const AnyClass));
            }
            Ok(())
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_panel_matches_window_instance_size() {
        assert_eq!(NSPanel::class().instance_size(), NSWindow::class().instance_size());
        assert_eq!(LauncherPanel::class().superclass(), Some(NSPanel::class()));
    }
}
