//! The tray icon where the system has no templates: the glyph is colored here for the bar behind it, with the badge drawn
//! into the picture.

use super::tray_icon::{windup, Badges, TERRACOTTA_ON_DARK, TERRACOTTA_ON_LIGHT};
use tauri::image::Image;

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

/// The glyph as large as a square of `side` pixels allows inside its `inset`, in one color, and the badge at its top right
/// corner. `light` is what is behind it.
pub fn picture(badges: Badges, light: bool, side: u32, inset: f64) -> tauri::Result<Image<'static>> {
    let (template, width, height) = windup()?;
    let terracotta = if light { TERRACOTTA_ON_LIGHT } else { TERRACOTTA_ON_DARK };
    let plain = if light { [0x1A; 3] } else { [0xFF; 3] };
    let (key, dot) = if badges.running { (terracotta, plain) } else { (plain, terracotta) };
    let (left, top, right, bottom) = ink(&template, width, height);
    let (ink_width, ink_height) = (f64::from(right.saturating_sub(left)), f64::from(bottom.saturating_sub(top)));
    let full = f64::from(side);
    let scale = (ink_width.max(ink_height) / (full - inset * 2.0)).max(f64::EPSILON);
    let (across, down) = ((full - ink_width / scale) / 2.0, (full - ink_height / scale) / 2.0);
    let alpha = |x: f64, y: f64| -> f64 {
        let (x, y) = (f64::from(left) + (x - across) * scale, f64::from(top) + (y - down) * scale);
        if x < 0.0 || y < 0.0 || x >= f64::from(width) || y >= f64::from(height) {
            return 0.0;
        }
        f64::from(template[((y as u32 * width + x as u32) * 4 + 3) as usize]) / 255.0
    };
    // The badge, and a ring of nothing around it that keeps it apart from the key.
    let unit = (full - inset * 2.0) / 32.0;
    let (center, radius, ring) = ((full - inset - 6.0 * unit, inset + 6.0 * unit), 5.5 * unit, 7.5 * unit);
    const STEPS: u32 = 4;
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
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
    Ok(Image::new_owned(rgba, side, side))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: u32 = 32;

    fn pixel(picture: &Image, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * SIDE + x) * 4) as usize;
        picture.rgba()[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn the_glyph_fills_the_square_and_takes_the_color_of_the_bar() {
        for (light, color) in [(false, 0xFF), (true, 0x1A)] {
            let picture = picture(Badges::default(), light, SIDE, 0.0).unwrap();
            assert_eq!(picture.rgba().len(), (SIDE * SIDE * 4) as usize);
            let inked: Vec<&[u8]> = picture.rgba().chunks(4).filter(|pixel| pixel[3] > 0).collect();
            assert!(inked.len() > (SIDE * SIDE / 8) as usize, "{}", inked.len());
            assert!(inked.iter().all(|pixel| pixel[..3] == [color; 3]));
        }
    }

    #[test]
    fn a_running_tool_colors_the_key_and_the_badge_stays_apart_from_it() {
        let unread = picture(Badges { running: false, unread: true }, false, SIDE, 0.0).unwrap();
        assert_eq!(pixel(&unread, SIDE - 6, 6), [0xE4, 0x97, 0x84, 0xFF]);
        let both = picture(Badges { running: true, unread: true }, false, SIDE, 0.0).unwrap();
        assert_eq!(pixel(&both, SIDE - 6, 6), [0xFF; 4]);
        assert!(both.rgba().chunks(4).any(|pixel| pixel == [0xE4, 0x97, 0x84, 0xFF]));
    }

    #[test]
    fn an_inset_keeps_the_edge_of_the_square_empty() {
        let picture = picture(Badges { running: true, unread: true }, false, SIDE, 4.0).unwrap();
        for at in 0..SIDE {
            for (x, y) in [(at, 0), (at, 3), (at, SIDE - 1), (0, at), (SIDE - 1, at)] {
                assert_eq!(pixel(&picture, x, y)[3], 0, "{x} {y}");
            }
        }
    }
}
