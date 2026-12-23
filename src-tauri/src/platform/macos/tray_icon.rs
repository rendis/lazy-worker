//! The status item of macOS. The glyph is a template that the menu bar colors, and two views on top of it draw what a
//! template cannot: the terracotta key and the badge.

use crate::platform::tray_icon::{windup, Badges, TERRACOTTA_ON_DARK, TERRACOTTA_ON_LIGHT, WINDUP};
use objc2::{define_class, msg_send, rc::Retained, AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSAutoresizingMaskOptions, NSBezierPath, NSColor, NSCompositingOperation, NSImage, NSRectFillUsingOperation, NSView,
};
use objc2_foundation::{NSArray, NSData, NSPoint, NSRect, NSSize};
use std::io;
use tauri::{image::Image, tray::TrayIcon};

/// A click opens the menu, as every status item does.
pub const CLICK_OPENS_PANEL: bool = false;

/// The menu bar colors the template, and the two views follow its appearance by themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bar;

pub fn bar() -> Bar {
    Bar
}

pub fn draw(tray: &TrayIcon, badges: Badges, _: Bar) -> tauri::Result<()> {
    set_running(tray, badges.running)?;
    set_unread_dot(tray, badges.unread)
}

pub fn set_visible(tray: &TrayIcon, visible: bool) -> tauri::Result<()> {
    tray.with_inner_tray_icon(move |tray| {
        let item = tray
            .ns_status_item()
            .ok_or_else(|| io::Error::other("Missing native status item"))?;
        // Use the existing status item so its activity badge survives hiding.
        item.setVisible(visible);
        Ok(())
    })?
}

/// While a tool runs, the winding key turns terracotta, as if it were wound up. `ActivityKey` draws it, and the
/// template image goes blank meanwhile, so no edge of the plain glyph shows around it.
fn set_running(tray: &TrayIcon, active: bool) -> tauri::Result<()> {
    let (mut rgba, width, height) = windup()?;
    if active {
        rgba.fill(0);
    }
    tray.set_icon(Some(Image::new_owned(rgba, width, height)))?;
    tray.set_icon_as_template(true)?;
    tray.with_inner_tray_icon(move |tray| {
        let mtm = MainThreadMarker::new().expect("Status item update must run on the main thread");
        let button = tray
            .ns_status_item()
            .and_then(|item| item.button(mtm))
            .ok_or_else(|| io::Error::other("Missing status item button"))?;
        let subviews = button.subviews();
        if let Some(key) = subviews.iter().find_map(|view| view.downcast::<ActivityKey>().ok()) {
            key.setHidden(!active);
        } else {
            let key = ActivityKey::new(mtm, button.bounds());
            key.setHidden(!active);
            button.addSubview(&key);
        }
        // The badge takes the color of the menu bar text while the key is terracotta.
        for view in button.subviews().iter() {
            if let Ok(dot) = view.downcast::<UnreadDot>() {
                dot.setNeedsDisplay(true);
            }
        }
        Ok(())
    })?
}

/// The 32×18pt canvas of the glyph, centered in a view of the status item button.
fn glyph_canvas(view: &NSView) -> NSRect {
    let size = view.bounds().size;
    NSRect::new(NSPoint::new(size.width / 2.0 - 16.0, size.height / 2.0 - 9.0), NSSize::new(32.0, 18.0))
}

/// True while the key shows that a tool runs.
fn key_is_terracotta(view: &NSView) -> bool {
    // SAFETY: AppKit calls `drawRect:` on the main thread, and the superview is only read.
    unsafe { view.superview() }.is_some_and(|button| {
        button
            .subviews()
            .iter()
            .any(|sibling| sibling.downcast::<ActivityKey>().is_ok_and(|key| !key.isHidden()))
    })
}

define_class!(
    // SAFETY: The view uses AppKit's main-thread model and draws inside its bounds.
    #[unsafe(super(NSView))]
    #[name = "LazyWorkerActivityKey"]
    struct ActivityKey;

    impl ActivityKey {
        /// A tool runs: the winding key in terracotta, drawn from the same template so it keeps its exact shape.
        #[unsafe(method(drawRect:))]
        fn draw_key(&self, _dirty_rect: NSRect) {
            let Some(image) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(WINDUP)) else {
                return;
            };
            let canvas = glyph_canvas(self);
            image.drawInRect(canvas);
            set_badge_fill(self);
            NSRectFillUsingOperation(canvas, NSCompositingOperation::SourceAtop);
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn appearance_changed(&self) {
            // SAFETY: Forward AppKit's appearance callback to NSView first.
            let _: () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            // The tray's existing mouse target receives clicks across the full status item.
            std::ptr::null_mut()
        }
    }
);

/// Sets the fill of a badge in the menu bar to the terracotta of the current appearance.
fn set_badge_fill(view: &NSView) {
    // SAFETY: These are constant AppKit appearance names.
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    let appearances = NSArray::from_slice(&[light, dark]);
    let uses_dark_palette = view
        .effectiveAppearance()
        .bestMatchFromAppearancesWithNames(&appearances)
        .is_some_and(|name| name.isEqualToString(dark));
    let [red, green, blue] = if uses_dark_palette { TERRACOTTA_ON_DARK } else { TERRACOTTA_ON_LIGHT };
    NSColor::colorWithSRGBRed_green_blue_alpha(
        f64::from(red) / 255.0,
        f64::from(green) / 255.0,
        f64::from(blue) / 255.0,
        1.0,
    )
    .setFill();
}

fn set_unread_dot(tray: &TrayIcon, unread: bool) -> tauri::Result<()> {
    tray.with_inner_tray_icon(move |tray| {
        let mtm = MainThreadMarker::new().expect("Status item update must run on the main thread");
        let button = tray
            .ns_status_item()
            .and_then(|item| item.button(mtm))
            .ok_or_else(|| io::Error::other("Missing status item button"))?;
        if let Some(dot) = button
            .subviews()
            .iter()
            .find_map(|view| view.downcast::<UnreadDot>().ok())
        {
            dot.setHidden(!unread);
        } else {
            let dot = UnreadDot::new(mtm, button.bounds());
            dot.setHidden(!unread);
            button.addSubview(&dot);
        }
        Ok(())
    })?
}

define_class!(
    // SAFETY: The view uses AppKit's main-thread model and draws inside its bounds.
    #[unsafe(super(NSView))]
    #[name = "LazyWorkerUnreadDot"]
    struct UnreadDot;

    impl UnreadDot {
        /// Something waits for the person: one terracotta dot at the top right of the glyph, in the space the
        /// template reserves, as a badge on an app icon.
        #[unsafe(method(drawRect:))]
        fn draw_dot(&self, _dirty_rect: NSRect) {
            // Beside a terracotta key, the badge takes the color of the menu bar text, so the two stay apart.
            if key_is_terracotta(self) {
                NSColor::labelColor().setFill();
            } else {
                set_badge_fill(self);
            }
            let center = self.bounds().size;
            let size = 6.0;
            let origin = NSPoint::new(center.width / 2.0 + 5.0, center.height / 2.0 + 2.0);
            NSBezierPath::bezierPathWithOvalInRect(NSRect::new(origin, NSSize::new(size, size))).fill();
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn appearance_changed(&self) {
            // SAFETY: Forward AppKit's appearance callback to NSView first.
            let _: () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }
    }
);

impl UnreadDot {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        // SAFETY: Initialize the view on the main thread with the status button's bounds.
        let view: Retained<Self> =
            unsafe { msg_send![super(mtm.alloc().set_ivars(())), initWithFrame: frame] };
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        view
    }
}

impl ActivityKey {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        // SAFETY: Initialize the view on the main thread with the status button's bounds.
        let view: Retained<Self> =
            unsafe { msg_send![super(mtm.alloc().set_ivars(())), initWithFrame: frame] };
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        view
    }
}
