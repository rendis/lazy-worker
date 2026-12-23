//! The icon of the app in the menu bar or the taskbar: one glyph, and what the person must know at a glance.

use std::io::{self, Cursor};

pub use super::imp::tray_icon::{bar, draw, set_visible, Bar, CLICK_OPENS_PANEL};

/// What the icon says beside being there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Badges {
    /// A tool runs.
    pub running: bool,
    /// Something waits for the person in the bell.
    pub unread: bool,
}

/// The terracotta of the app, on a dark bar and on a light one.
pub const TERRACOTTA_ON_DARK: [u8; 3] = [0xE4, 0x97, 0x84];
pub const TERRACOTTA_ON_LIGHT: [u8; 3] = [0xA3, 0x4F, 0x44];

/// The template of the glyph: a winding key on a 32×18pt canvas at 2×, with room right of it for the badge.
pub const WINDUP: &[u8] = include_bytes!("../../icons/tray@2x.png");

/// The template as RGBA rows, with its width and height.
pub fn windup() -> tauri::Result<(Vec<u8>, u32, u32)> {
    let mut reader = png::Decoder::new(Cursor::new(WINDUP))
        .read_info()
        .map_err(io::Error::other)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| io::Error::other("Invalid status icon dimensions"))?;
    let mut rgba = vec![0; size];
    let frame = reader.next_frame(&mut rgba).map_err(io::Error::other)?;
    if frame.color_type != png::ColorType::Rgba || frame.bit_depth != png::BitDepth::Eight {
        return Err(io::Error::other("The status icon must be an 8-bit RGBA PNG").into());
    }
    Ok((rgba, frame.width, frame.height))
}
