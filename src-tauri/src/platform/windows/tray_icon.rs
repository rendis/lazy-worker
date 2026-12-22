//! The icon in the notification area of Windows. Windows has no templates, so the glyph is colored here for the taskbar
//! behind it, with the badge drawn into the picture.

use super::registry;
use crate::platform::tray_icon::{windup, Badges, TERRACOTTA_ON_DARK, TERRACOTTA_ON_LIGHT};
use tauri::{image::Image, tray::TrayIcon};

/// A click opens the panel and a right click the menu, as in the rest of the notification area.
pub const CLICK_OPENS_PANEL: bool = true;

/// The side of the picture. Windows scales it down to what the display asks for.
const SIDE: u32 = 32;

/// Whether the taskbar is light, which the person sets apart from the theme of the apps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    light: bool,
}

pub fn bar() -> Bar {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    Bar { light: registry::read_number(KEY, "SystemUsesLightTheme") == Some(1) }
}

pub fn draw(tray: &TrayIcon, badges: Badges, bar: Bar) -> tauri::Result<()> {
    let (template, width, height) = windup()?;
    let rgba = picture(&template, width, height, badges, bar);
    tray.set_icon(Some(Image::new_owned(rgba, SIDE, SIDE)))
}

pub fn set_visible(tray: &TrayIcon, visible: bool) -> tauri::Result<()> {
    tray.set_visible(visible)
}

/// The part of the template that has ink: left, top, right and bottom, the last two past its edge.
fn ink(template: &[u8], width: u32, height: u32) -> (u32, u32, u32, u32) {
    let mut edges = (width, height, 0, 0);
    for y in 0..height {
        for x in 0..width {
            if template[((y * width + x) * 4 + 3) as usize] > 0 {
                edges = (edges.0.min(x), edges.1.min(y), edges.2.max(x + 1), edges.3.max(y + 1));
            }
        }
    }
    edges
}

/// The glyph as large as the square allows, in one color, and the badge at its top right corner.
fn picture(template: &[u8], width: u32, height: u32, badges: Badges, bar: Bar) -> Vec<u8> {
    let terracotta = if bar.light { TERRACOTTA_ON_LIGHT } else { TERRACOTTA_ON_DARK };
    let plain = if bar.light { [0x1A; 3] } else { [0xFF; 3] };
    let (key, dot) = if badges.running { (terracotta, plain) } else { (plain, terracotta) };
    let (left, top, right, bottom) = ink(template, width, height);
    let (ink_width, ink_height) = (f64::from(right.saturating_sub(left)), f64::from(bottom.saturating_sub(top)));
    let scale = (ink_width.max(ink_height) / f64::from(SIDE)).max(f64::EPSILON);
    let (across, down) = ((f64::from(SIDE) - ink_width / scale) / 2.0, (f64::from(SIDE) - ink_height / scale) / 2.0);
    let alpha = |x: f64, y: f64| -> f64 {
        let (x, y) = (f64::from(left) + (x - across) * scale, f64::from(top) + (y - down) * scale);
        if x < 0.0 || y < 0.0 || x >= f64::from(width) || y >= f64::from(height) {
            return 0.0;
        }
        f64::from(template[((y as u32 * width + x as u32) * 4 + 3) as usize]) / 255.0
    };
    // The badge, and a ring of nothing around it that keeps it apart from the key.
    let (center, radius, ring) = ((f64::from(SIDE) - 6.0, 6.0), 5.5, 7.5);
    const STEPS: u32 = 4;
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (mut of_key, mut of_dot) = (0.0, 0.0);
            for step in 0..STEPS * STEPS {
                let at = |pixel: u32, step: u32| f64::from(pixel) + (f64::from(step) + 0.5) / f64::from(STEPS);
                let (x, y) = (at(x, step % STEPS), at(y, step / STEPS));
                let from_dot = (x - center.0).hypot(y - center.1);
                if badges.unread && from_dot <= radius {
                    of_dot += 1.0;
                } else if !badges.unread || from_dot > ring {
                    of_key += alpha(x, y);
                }
            }
            let ink: f64 = of_key + of_dot;
            for channel in 0..3 {
                let mixed = if ink > 0.0 { (f64::from(key[channel]) * of_key + f64::from(dot[channel]) * of_dot) / ink } else { 0.0 };
                rgba.push(mixed.round() as u8);
            }
            rgba.push((ink / f64::from(STEPS * STEPS) * 255.0).round().min(255.0) as u8);
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(rgba: &[u8], x: u32, y: u32) -> [u8; 4] {
        let at = ((y * SIDE + x) * 4) as usize;
        rgba[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn the_glyph_fills_the_square_and_takes_the_color_of_the_taskbar() {
        let (template, width, height) = windup().unwrap();
        for (light, color) in [(false, 0xFF), (true, 0x1A)] {
            let rgba = picture(&template, width, height, Badges::default(), Bar { light });
            assert_eq!(rgba.len(), (SIDE * SIDE * 4) as usize);
            let inked: Vec<&[u8]> = rgba.chunks(4).filter(|pixel| pixel[3] > 0).collect();
            assert!(inked.len() > (SIDE * SIDE / 8) as usize, "{}", inked.len());
            assert!(inked.iter().all(|pixel| pixel[..3] == [color; 3]));
        }
    }

    #[test]
    fn a_running_tool_colors_the_key_and_the_badge_stays_apart_from_it() {
        let (template, width, height) = windup().unwrap();
        let bar = Bar { light: false };
        let unread = picture(&template, width, height, Badges { running: false, unread: true }, bar);
        assert_eq!(pixel(&unread, SIDE - 6, 6), [0xE4, 0x97, 0x84, 0xFF]);
        let both = picture(&template, width, height, Badges { running: true, unread: true }, bar);
        assert_eq!(pixel(&both, SIDE - 6, 6), [0xFF; 4]);
        assert!(both.chunks(4).any(|pixel| pixel == [0xE4, 0x97, 0x84, 0xFF]));
    }
}
