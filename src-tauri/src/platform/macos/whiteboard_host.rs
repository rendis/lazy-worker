//! The macOS adapter of `WhiteboardHost`.
//!
//! Uses non-activating `NSPanel` subclasses (`object_setClass` + `restore` before close, same proven pattern as
//! `launcher_window.rs` and `meeting_window.rs`), AppKit `NSScreen` coordinate conversions (supporting negative
//! origins and mixed Retina scales), native `ignoresMouseEvents` pass-through + regional window framing, and
//! `NSNotificationCenter` / `NSWorkspace` / `NSDistributedNotificationCenter` observers (no Accessibility required).

mod share;

use crate::platform::{
    meeting_window::{Frame, Look, Native, RADIUS},
    whiteboard_host::{DisplayGeometry, HostEvent, HostWatch, OverlayInputMode, PointerPosition, WhiteboardHost},
    Code,
};
use block2::RcBlock;
use objc2::{
    define_class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
    ClassType, MainThreadOnly,
};
use objc2_app_kit::{
    NSApplicationActivationOptions, NSAutoresizingMaskOptions, NSColor, NSPanel,
    NSRunningApplication, NSScreen, NSView, NSWindow, NSWindowCollectionBehavior,
    NSWindowOrderingMode, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::{
    collections::HashMap,
    ptr::NonNull,
    sync::{atomic::AtomicBool, Arc, Mutex},
};

const FAILED: Code = "whiteboardHostFailed";
/// Overlay and floating Board sit one tier below `NSStatusWindowLevel` (25) so Controls always stay above them.
const SURFACE_LEVEL: isize = 24;
/// Controls strip sits at `NSStatusWindowLevel` (25), floating over overlays, boards, and full-screen spaces.
const CONTROLS_LEVEL: isize = 25;
/// `NSVisualEffectMaterialPopover`, `NSVisualEffectBlendingModeBehindWindow`, `NSVisualEffectStateActive`.
const POPOVER: isize = 6;
const BEHIND_WINDOW: isize = 0;
const ACTIVE: isize = 1;

define_class!(
    // SAFETY: borderless transparent panel that can accept keyboard shortcuts while drawing and never becomes main.
    #[unsafe(super(NSPanel, NSWindow, objc2_app_kit::NSResponder, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LazyWorkerWhiteboardOverlayPanel"]
    #[ivars = AtomicBool]
    struct OverlayPanel;

    impl OverlayPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            !self.ignoresMouseEvents()
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }
    }
);

define_class!(
    // SAFETY: floating controls strip that stays above overlays without stealing app activation.
    #[unsafe(super(NSPanel, NSWindow, objc2_app_kit::NSResponder, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LazyWorkerWhiteboardControlsPanel"]
    #[ivars = AtomicBool]
    struct ControlsPanel;

    impl ControlsPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            !self.becomesKeyOnlyIfNeeded()
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }
    }
);

define_class!(
    // SAFETY: movable, resizable Board panel that accepts keyboard/pointer input while floating over other apps.
    #[unsafe(super(NSPanel, NSWindow, objc2_app_kit::NSResponder, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LazyWorkerWhiteboardBoardPanel"]
    #[ivars = AtomicBool]
    struct BoardPanel;

    impl BoardPanel {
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

/// Converts an AppKit bottom-left `NSRect` into top-left global logical coordinates relative to `primary_height`.
fn appkit_rect_to_top_left(rect: NSRect, primary_height: f64) -> (f64, f64, f64, f64) {
    (
        rect.origin.x,
        primary_height - (rect.origin.y + rect.size.height),
        rect.size.width,
        rect.size.height,
    )
}

/// Converts a top-left logical `Frame` into an AppKit bottom-left `NSRect` relative to `primary_height`.
fn top_left_to_appkit_rect(frame: Frame, primary_height: f64) -> NSRect {
    NSRect::new(
        NSPoint::new(frame.x, primary_height - frame.y - frame.height),
        NSSize::new(frame.width.max(1.0), frame.height.max(1.0)),
    )
}

/// Converts an AppKit bottom-left mouse point into top-left global logical coordinates.
fn appkit_point_to_top_left(point: NSPoint, primary_height: f64) -> PointerPosition {
    PointerPosition {
        x: point.x,
        y: primary_height - point.y,
    }
}

/// SAFETY: runs on the main thread with a live window.
unsafe fn swap_class(window: &NSWindow, target: &'static AnyClass) -> Option<&'static AnyClass> {
    let object: &AnyObject = window.as_ref();
    if object.class().instance_size() != target.instance_size() {
        return None;
    }
    Some(AnyObject::set_class(object, target))
}

/// SAFETY: `original` was returned by `swap_class` for this window.
unsafe fn restore_class(window: &NSWindow, original: &AnyClass) {
    let object: &AnyObject = window.as_ref();
    if object.class().instance_size() == original.instance_size() {
        AnyObject::set_class(object, original);
    }
    window.setReleasedWhenClosed(false);
}

fn guarded<T>(run: impl FnOnce() -> Result<T, Code> + std::panic::UnwindSafe) -> Result<T, Code> {
    match objc2::exception::catch(run) {
        Ok(result) => result,
        Err(exception) => {
            eprintln!("An AppKit call of WhiteboardHost raised: {exception:?}");
            Err(FAILED)
        }
    }
}

fn primary_screen_height(marker: objc2::MainThreadMarker) -> Option<f64> {
    NSScreen::screens(marker)
        .firstObject()
        .map(|screen| screen.frame().size.height)
}

/// SAFETY: runs on the main thread; classes are looked up by name for macOS 12–26 compatibility.
unsafe fn material(frame: NSRect) -> Option<(Retained<NSView>, Look)> {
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

struct ObserverEntry {
    center: usize,
    token: usize,
}

struct MacHostWatch {
    entries: Vec<ObserverEntry>,
}

// SAFETY: Objective-C notification center and observer pointers are only unsubscribed via `removeObserver:` on drop.
unsafe impl Send for MacHostWatch {}

impl Drop for MacHostWatch {
    fn drop(&mut self) {
        for entry in self.entries.drain(..) {
            // SAFETY: both pointers were retained when registered and balanced here with a release on `token`.
            unsafe {
                let center = entry.center as *mut AnyObject;
                let token = entry.token as *mut AnyObject;
                if !center.is_null() && !token.is_null() {
                    let _: () = msg_send![center, removeObserver: token];
                    let _: () = msg_send![token, release];
                }
            }
        }
    }
}

impl HostWatch for MacHostWatch {}

/// Registers a block observer on `center` for `name` and returns a retained token pair.
/// SAFETY: `center` must be a valid `NSNotificationCenter` or `NSDistributedNotificationCenter` pointer.
unsafe fn subscribe(
    center: *mut AnyObject,
    name: &str,
    handler: Arc<dyn Fn(HostEvent) + Send + Sync>,
    event: HostEvent,
) -> Option<ObserverEntry> {
    if center.is_null() {
        return None;
    }
    let ns_name = NSString::from_str(name);
    let block = RcBlock::new(move |_notification: NonNull<AnyObject>| {
        handler(event);
    });
    let token: *mut AnyObject = msg_send![
        center,
        addObserverForName: &*ns_name,
        object: std::ptr::null::<AnyObject>(),
        queue: std::ptr::null::<AnyObject>(),
        usingBlock: &*block
    ];
    if token.is_null() {
        return None;
    }
    let _: *mut AnyObject = msg_send![token, retain];
    Some(ObserverEntry {
        center: center as usize,
        token: token as usize,
    })
}

struct Appkit {
    original: Mutex<HashMap<usize, usize>>,
    previous_pid: Mutex<Option<i32>>,
}

pub fn adapter() -> Arc<dyn WhiteboardHost> {
    Arc::new(Appkit {
        original: Mutex::default(),
        previous_pid: Mutex::default(),
    })
}

impl Appkit {
    fn remember_original(&self, window: Native, original: Option<&'static AnyClass>) {
        if let Some(class) = original {
            if let Ok(mut map) = self.original.lock() {
                map.entry(window.window as usize)
                    .or_insert(class as *const AnyClass as usize);
            }
        }
    }
}

mod handwriting;

impl WhiteboardHost for Appkit {
    fn recognize_ink(&self, width: u32, height: u32, pixels: &[u8]) -> Result<String, Code> {
        handwriting::recognize(width, height, pixels)
    }

    fn is_main_thread(&self) -> bool {
        objc2::MainThreadMarker::new().is_some()
    }

    fn displays(&self) -> Vec<DisplayGeometry> {
        let Some(marker) = objc2::MainThreadMarker::new() else {
            return Vec::new();
        };
        let screens = NSScreen::screens(marker);
        let Some(primary) = screens.firstObject() else {
            return Vec::new();
        };
        let primary_height = primary.frame().size.height;
        let key = NSString::from_str("NSScreenNumber");
        let mut out = Vec::with_capacity(screens.count());
        for (index, screen) in screens.iter().enumerate() {
            let (x, y, width, height) = appkit_rect_to_top_left(screen.frame(), primary_height);
            let (visible_x, visible_y, visible_width, visible_height) =
                appkit_rect_to_top_left(screen.visibleFrame(), primary_height);
            let scale = screen.backingScaleFactor();
            // SAFETY: `deviceDescription` and `localizedName` are standard macOS 12+ `NSScreen` properties.
            let (display_id, name) = unsafe {
                let desc = screen.deviceDescription();
                let number: *mut AnyObject = msg_send![&*desc, objectForKey: &*key];
                let raw_id: u32 = if number.is_null() {
                    (index + 1) as u32
                } else {
                    msg_send![number, unsignedIntValue]
                };
                let localized: Option<Retained<NSString>> = msg_send![&*screen, localizedName];
                let name = localized
                    .map(|s| s.to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("Display {}", index + 1));
                (format!("display-{raw_id}"), name)
            };
            out.push(DisplayGeometry {
                id: display_id,
                name,
                x,
                y,
                width,
                height,
                visible_x,
                visible_y,
                visible_width,
                visible_height,
                scale: if scale.is_finite() && scale > 0.0 { scale } else { 1.0 },
                primary: index == 0,
            });
        }
        out
    }

    fn pointer_location(&self) -> Option<PointerPosition> {
        let marker = objc2::MainThreadMarker::new()?;
        let primary_height = primary_screen_height(marker)?;
        // SAFETY: `NSEvent.mouseLocation` is a class property returning screen coordinates in AppKit points.
        let point: NSPoint = unsafe {
            let cls = AnyClass::get(c"NSEvent")?;
            msg_send![cls, mouseLocation]
        };
        Some(appkit_point_to_top_left(point, primary_height))
    }

    fn remember_previous_app(&self) {
        let own_pid = NSRunningApplication::currentApplication().processIdentifier();
        let previous = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .map(|app| app.processIdentifier())
            .filter(|&pid| pid != own_pid);
        if let Ok(mut slot) = self.previous_pid.lock() {
            *slot = previous;
        }
    }

    fn restore_previous_app(&self) {
        let previous = self.previous_pid.lock().ok().and_then(|mut slot| slot.take());
        if let Some(pid) = previous {
            if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
                #[allow(deprecated)]
                let options = NSApplicationActivationOptions::ActivateIgnoringOtherApps;
                #[allow(deprecated)]
                let _ = app.activateWithOptions(options);
            }
        }
    }

    fn dress_overlay(&self, native: Native) -> Result<(), Code> {
        guarded(std::panic::AssertUnwindSafe(|| unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            let _: () = msg_send![window, setRestorable: false];
            let original = swap_class(window, OverlayPanel::class());
            self.remember_original(native, original);
            window.setStyleMask(NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel);
            if original.is_some() {
                let _: () = msg_send![window, setFloatingPanel: true];
                let _: () = msg_send![window, setBecomesKeyOnlyIfNeeded: false];
            }
            window.setOpaque(false);
            window.setHasShadow(false);
            window.setBackgroundColor(Some(&NSColor::clearColor()));
            window.setIgnoresMouseEvents(true);
            window.setHidesOnDeactivate(false);
            window.setLevel(SURFACE_LEVEL);
            window.setCollectionBehavior(
                window.collectionBehavior()
                    | NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
            Ok(())
        }))
    }

    fn configure_overlay(&self, native: Native, frame: Frame, mode: OverlayInputMode) -> Result<(), Code> {
        guarded(std::panic::AssertUnwindSafe(|| unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            let web = native.view.cast::<NSView>().as_ref().ok_or(FAILED)?;
            let marker = objc2::MainThreadMarker::new().ok_or(FAILED)?;
            let primary_height = primary_screen_height(marker).ok_or(FAILED)?;
            match mode {
                OverlayInputMode::Hidden => {
                    window.setIgnoresMouseEvents(true);
                    window.setBackgroundColor(Some(&NSColor::clearColor()));
                    window.orderOut(None);
                }
                OverlayInputMode::PassThrough => {
                    let rect = top_left_to_appkit_rect(frame, primary_height);
                    window.setFrame_display(rect, true);
                    window.setBackgroundColor(Some(&NSColor::clearColor()));
                    window.setIgnoresMouseEvents(true);
                    window.orderFrontRegardless();
                }
                OverlayInputMode::Interactive => {
                    let rect = top_left_to_appkit_rect(frame, primary_height);
                    window.setFrame_display(rect, true);
                    // A 1% black tint provides a continuous Window Server mouse hit region across unmarked pixels
                    // (verified in `docs/design/whiteboard/native/main.swift`).
                    let hit_tint = NSColor::blackColor().colorWithAlphaComponent(0.01);
                    window.setBackgroundColor(Some(&hit_tint));
                    window.setIgnoresMouseEvents(false);
                    window.orderFrontRegardless();
                    window.makeKeyWindow();
                    if !window.isKeyWindow() {
                        #[allow(deprecated)]
                        let options = NSApplicationActivationOptions::ActivateIgnoringOtherApps;
                        #[allow(deprecated)]
                        let _ = NSRunningApplication::currentApplication().activateWithOptions(options);
                        window.makeKeyAndOrderFront(None);
                    }
                    let _ = window.makeFirstResponder(Some(web));
                }
            }
            Ok(())
        }))
    }

    fn dress_controls(&self, native: Native) -> Result<Look, Code> {
        guarded(std::panic::AssertUnwindSafe(|| unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            let web = native.view.cast::<NSView>().as_ref().ok_or(FAILED)?;
            let _: () = msg_send![window, setRestorable: false];
            let original = swap_class(window, ControlsPanel::class());
            self.remember_original(native, original);
            window.setStyleMask(window.styleMask() | NSWindowStyleMask::NonactivatingPanel);
            if original.is_some() {
                let _: () = msg_send![window, setFloatingPanel: true];
                let _: () = msg_send![window, setBecomesKeyOnlyIfNeeded: true];
            }
            window.setLevel(CONTROLS_LEVEL);
            window.setHidesOnDeactivate(false);
            window.setOpaque(false);
            window.setBackgroundColor(Some(&NSColor::clearColor()));
            // Leave drop shadows to the CSS pills/submenus so expanding height for a dropdown never creates a rectangular window shadow.
            window.setHasShadow(false);
            window.setCollectionBehavior(
                window.collectionBehavior()
                    | NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
            let Some(parent) = web.superview() else {
                return Ok(Look::Plain);
            };
            // Pin the native Liquid Glass / Visual Effect view strictly to the top 46pt pill so dropdown submenus
            // below it float freely over transparent pixels without a rectangular glass box around them.
            let bounds = parent.bounds();
            let pill_h = 46.0_f64.min(bounds.size.height);
            let pill_rect = NSRect::new(
                NSPoint::new(0.0, (bounds.size.height - pill_h).max(0.0)),
                NSSize::new(bounds.size.width, pill_h),
            );
            let (backdrop, look) = material(pill_rect).ok_or(FAILED)?;
            backdrop.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
            );
            parent.addSubview_positioned_relativeTo(&backdrop, NSWindowOrderingMode::Below, Some(web));
            Ok(look)
        }))
    }

    fn configure_controls(&self, native: Native, frame: Frame, visible: bool) -> Result<(), Code> {
        guarded(std::panic::AssertUnwindSafe(|| unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            if !visible {
                window.orderOut(None);
                return Ok(());
            }
            let marker = objc2::MainThreadMarker::new().ok_or(FAILED)?;
            let primary_height = primary_screen_height(marker).ok_or(FAILED)?;
            let rect = top_left_to_appkit_rect(frame, primary_height);
            window.setFrame_display(rect, true);
            window.orderFrontRegardless();
            window.invalidateShadow();
            Ok(())
        }))
    }

    fn dress_board(&self, native: Native) -> Result<Look, Code> {
        guarded(std::panic::AssertUnwindSafe(|| unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            let web = native.view.cast::<NSView>().as_ref().ok_or(FAILED)?;
            let _: () = msg_send![window, setRestorable: false];
            let original = swap_class(window, BoardPanel::class());
            self.remember_original(native, original);
            window.setStyleMask(window.styleMask() | NSWindowStyleMask::NonactivatingPanel);
            if original.is_some() {
                let _: () = msg_send![window, setFloatingPanel: true];
                let _: () = msg_send![window, setBecomesKeyOnlyIfNeeded: false];
            }
            window.setLevel(SURFACE_LEVEL);
            window.setHidesOnDeactivate(false);
            window.setHasShadow(true);
            window.setCollectionBehavior(
                window.collectionBehavior()
                    | NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
            let Some(parent) = web.superview() else {
                return Ok(Look::Plain);
            };
            let (backdrop, look) = material(parent.bounds()).ok_or(FAILED)?;
            backdrop.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            parent.addSubview_positioned_relativeTo(&backdrop, NSWindowOrderingMode::Below, Some(web));
            window.invalidateShadow();
            Ok(look)
        }))
    }

    fn configure_board(&self, native: Native, frame: Frame, visible: bool, focus: bool) -> Result<(), Code> {
        guarded(std::panic::AssertUnwindSafe(|| unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            let web = native.view.cast::<NSView>().as_ref().ok_or(FAILED)?;
            if !visible {
                window.orderOut(None);
                return Ok(());
            }
            let marker = objc2::MainThreadMarker::new().ok_or(FAILED)?;
            let primary_height = primary_screen_height(marker).ok_or(FAILED)?;
            let rect = top_left_to_appkit_rect(frame, primary_height);
            window.setFrame_display(rect, true);
            window.orderFrontRegardless();
            if focus {
                window.makeKeyWindow();
                if !window.isKeyWindow() {
                    #[allow(deprecated)]
                    let options = NSApplicationActivationOptions::ActivateIgnoringOtherApps;
                    #[allow(deprecated)]
                    let _ = NSRunningApplication::currentApplication().activateWithOptions(options);
                    window.makeKeyAndOrderFront(None);
                }
                let _ = window.makeFirstResponder(Some(web));
            }
            window.invalidateShadow();
            Ok(())
        }))
    }

    fn restore(&self, native: Native) -> Result<(), Code> {
        guarded(std::panic::AssertUnwindSafe(|| unsafe {
            let window = native.window.cast::<NSWindow>().as_ref().ok_or(FAILED)?;
            let original = self
                .original
                .lock()
                .ok()
                .and_then(|mut map| map.remove(&(native.window as usize)));
            if let Some(class) = original {
                restore_class(window, &*(class as *const AnyClass));
            }
            Ok(())
        }))
    }

    fn watch(&self, on_event: Box<dyn Fn(HostEvent) + Send + Sync>) -> Result<Box<dyn HostWatch>, Code> {
        let handler: Arc<dyn Fn(HostEvent) + Send + Sync> = Arc::from(on_event);
        let mut entries = Vec::new();
        // SAFETY: system notification centers live for the lifetime of the process; each token is removed on Drop.
        unsafe {
            if let Some(default_cls) = AnyClass::get(c"NSNotificationCenter") {
                let default_center: *mut AnyObject = msg_send![default_cls, defaultCenter];
                if let Some(entry) = subscribe(
                    default_center,
                    "NSApplicationDidChangeScreenParametersNotification",
                    handler.clone(),
                    HostEvent::DisplaysChanged,
                ) {
                    entries.push(entry);
                }
            }
            let ws_center: *mut AnyObject = msg_send![&NSWorkspace::sharedWorkspace(), notificationCenter];
            for name in ["NSWorkspaceWillSleepNotification", "NSWorkspaceScreensDidSleepNotification"] {
                if let Some(entry) = subscribe(ws_center, name, handler.clone(), HostEvent::SystemWillSleep) {
                    entries.push(entry);
                }
            }
            if let Some(dist_cls) = AnyClass::get(c"NSDistributedNotificationCenter") {
                let dist_center: *mut AnyObject = msg_send![dist_cls, defaultCenter];
                if let Some(entry) = subscribe(
                    dist_center,
                    "com.apple.screenIsLocked",
                    handler,
                    HostEvent::ScreenLocked,
                ) {
                    entries.push(entry);
                }
            }
        }
        Ok(Box::new(MacHostWatch { entries }))
    }

    fn share_png(&self, app: &tauri::AppHandle, bytes: Vec<u8>) -> Result<(), Code> {
        share::open(app, bytes)
    }

    fn capture_rect_png(&self, frame: Frame) -> Result<Vec<u8>, Code> {
        if !(frame.width > 0.0 && frame.height > 0.0 && frame.x.is_finite() && frame.y.is_finite()) {
            return Err("badRequest");
        }
        let rect_arg = format!(
            "{},{},{},{}",
            frame.x.round() as i64,
            frame.y.round() as i64,
            frame.width.round().max(1.0) as i64,
            frame.height.round().max(1.0) as i64
        );
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        // Isolate the temporary capture file inside a dedicated `0700` directory so even if
        // `/usr/sbin/screencapture` recreates the output under default umask, pixels stay private.
        let cap_dir = std::env::temp_dir().join(format!(
            "lw-wb-cap-{}-{stamp}-{seq}",
            std::process::id()
        ));
        crate::platform::create_private_dir(&cap_dir).map_err(|_| "captureFailed")?;
        struct DirGuard(std::path::PathBuf);
        impl Drop for DirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _guard = DirGuard(cap_dir.clone());
        let tmp = cap_dir.join("shot.png");
        let output = crate::spawn::command("/usr/sbin/screencapture")
            .args(["-x", "-t", "png", "-R", &rect_arg])
            .arg(&tmp)
            .output()
            .map_err(|_| "captureFailed")?;
        let bytes = std::fs::read(&tmp);
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
            if stderr.contains("permission") || stderr.contains("not permitted") || stderr.contains("could not create image") {
                return Err("screenRecordingDenied");
            }
            return Err("captureFailed");
        }
        let data = bytes.map_err(|_| "screenRecordingDenied")?;
        if !data.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
            return Err("screenRecordingDenied");
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_subclasses_match_nswindow_instance_size() {
        let expected = NSWindow::class().instance_size();
        assert_eq!(NSPanel::class().instance_size(), expected);
        assert_eq!(OverlayPanel::class().instance_size(), expected);
        assert_eq!(ControlsPanel::class().instance_size(), expected);
        assert_eq!(BoardPanel::class().instance_size(), expected);
        assert_eq!(OverlayPanel::class().superclass(), Some(NSPanel::class()));
        assert_eq!(ControlsPanel::class().superclass(), Some(NSPanel::class()));
        assert_eq!(BoardPanel::class().superclass(), Some(NSPanel::class()));
    }

    #[test]
    fn appkit_and_top_left_coordinates_round_trip_with_negative_origins() {
        let primary_h = 982.0;
        // Monitor placed to the left and slightly above the primary display in AppKit coords.
        let appkit = NSRect::new(NSPoint::new(-1920.0, 20.0), NSSize::new(1920.0, 1080.0));
        let (x, y, w, h) = appkit_rect_to_top_left(appkit, primary_h);
        assert_eq!((x, y, w, h), (-1920.0, -118.0, 1920.0, 1080.0));

        let back = top_left_to_appkit_rect(Frame { x, y, width: w, height: h }, primary_h);
        assert_eq!(back, appkit);

        // Pointer at AppKit (100, 982) is top-left (100, 0) on the primary screen.
        let top_edge = appkit_point_to_top_left(NSPoint::new(100.0, 982.0), primary_h);
        assert_eq!(top_edge, PointerPosition { x: 100.0, y: 0.0 });
    }
}
