//! The panel window of macOS: Liquid Glass, the traffic lights, and a full screen of its own.

use crate::platform::panel_window::WindowButtons;
use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask};
use objc2_foundation::NSRect;
use tauri::WebviewWindow;

/// From the frames of the close and zoom buttons in a view of `height` points, whose origin is at its top when
/// it is `flipped` and at its bottom otherwise.
fn from_frames(close: NSRect, zoom: NSRect, height: f64, flipped: bool) -> WindowButtons {
    let top = |frame: NSRect| if flipped { frame.origin.y } else { height - frame.origin.y - frame.size.height };
    let upper = top(close).min(top(zoom));
    let lower = (top(close) + close.size.height).max(top(zoom) + zoom.size.height);
    let end = (close.origin.x + close.size.width).max(zoom.origin.x + zoom.size.width);
    WindowButtons { center: (upper + lower) / 2.0, end }
}

/// Where the buttons of this window are now, or `None` while they are not in it, as in full screen, where
/// macOS moves them to a bar of its own. Runs on the main thread.
pub fn measure_buttons(window: &WebviewWindow) -> Option<WindowButtons> {
    const CLOSE_BUTTON: usize = 0;
    const ZOOM_BUTTON: usize = 2;
    // SAFETY: The window is kept alive by the WebviewWindow, this runs on the main thread, and each message goes
    // to a live AppKit object with the types AppKit declares. A window button is an NSView.
    unsafe {
        let native = &*window.ns_window().ok()?.cast::<NSWindow>();
        if native.styleMask().contains(NSWindowStyleMask::FullScreen) {
            return None;
        }
        let content = native.contentView()?;
        let button = |kind: usize| -> Option<Retained<NSView>> {
            let button: Option<Retained<NSView>> = objc2::msg_send![native, standardWindowButton: kind];
            button.filter(|button| button.window().is_some_and(|owner| std::ptr::eq(&*owner, native)))
        };
        let (close, zoom) = (button(CLOSE_BUTTON)?, button(ZOOM_BUTTON)?);
        let frame = |button: &NSView| content.convertRect_fromView(button.bounds(), Some(button));
        Some(from_frames(frame(&close), frame(&zoom), content.bounds().size.height, content.isFlipped()))
    }
}

/// The material behind a panel window: Liquid Glass from macOS 26, and the window background material of
/// `NSVisualEffectView` before it, which Tauri takes when the system has no Liquid Glass. It follows the
/// appearance of the window, which the theme chosen in the app sets.
pub fn material() -> tauri::utils::config::WindowEffectsConfig {
    use tauri::window::{Effect, EffectState, EffectsBuilder};
    EffectsBuilder::new()
        .effects([Effect::LiquidGlassRegular, Effect::UnderWindowBackground])
        .state(EffectState::FollowsWindowActiveState)
        .build()
}

/// Asks for a full-screen space and makes the yellow button hide the window. Runs on the main thread.
pub fn prepare(window: &WebviewWindow) {
    // The app lives in the menu bar, and macOS gives such a window no full screen of its own: the green
    // button would only zoom. The window asks for one.
    // SAFETY: The window is kept alive by the WebviewWindow and this runs on the main thread.
    let Ok(pointer) = window.ns_window() else { return };
    let native = unsafe { &*pointer.cast::<NSWindow>() };
    native.setCollectionBehavior(native.collectionBehavior() | NSWindowCollectionBehavior::FullScreenPrimary);
    // The yellow button hides the window as the red one does. The app lives in the menu bar, and a minimized
    // window would leave a tile in the Dock. `orderOut:` is the window's own action, so it needs no object of ours.
    // SAFETY: both messages go to live AppKit objects on the main thread, with the types AppKit declares.
    unsafe {
        const MINIATURIZE_BUTTON: usize = 1;
        let button: *mut objc2::runtime::AnyObject = objc2::msg_send![native, standardWindowButton: MINIATURIZE_BUTTON];
        if !button.is_null() {
            let _: () = objc2::msg_send![button, setTarget: native];
            let _: () = objc2::msg_send![button, setAction: objc2::sel!(orderOut:)];
        }
    }
}

/// Whether the size of the window now is the one the person gave it. A zoomed window of macOS has a size like any other.
pub fn keeps_size(_: &WebviewWindow) -> bool {
    true
}

/// Shows the window in front of the rest, with the keyboard.
pub fn show_with_focus(window: &WebviewWindow) -> tauri::Result<()> {
    window.show()?;
    window.set_focus()
}

/// Shows the window where it was, with the focus left as it is. Runs on the main thread.
pub fn show_without_focus(window: &WebviewWindow) -> tauri::Result<()> {
    // SAFETY: The window is kept alive by the WebviewWindow and this runs on the main thread.
    let native = unsafe { &*window.ns_window()?.cast::<NSWindow>() };
    native.orderFront(None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_buttons_measure_from_the_top_in_either_coordinate_system() {
        use objc2_foundation::{NSPoint, NSSize};
        let rect = |x, y| NSRect::new(NSPoint::new(x, y), NSSize::new(14.0, 16.0));
        // A view of 640 points with its origin at the bottom: a button 15 points from the top has y = 640 - 15 - 16.
        let bottom = from_frames(rect(14.0, 609.0), rect(54.0, 609.0), 640.0, false);
        assert_eq!(bottom, WindowButtons { center: 23.0, end: 68.0 });
        // The same buttons in a flipped view.
        let flipped = from_frames(rect(14.0, 15.0), rect(54.0, 15.0), 640.0, true);
        assert_eq!(flipped, bottom);
        // Buttons that are not level give the center of the band that holds them both.
        let uneven = from_frames(rect(14.0, 14.0), rect(54.0, 16.0), 640.0, true);
        assert_eq!(uneven, WindowButtons { center: 23.0, end: 68.0 });
    }
}
