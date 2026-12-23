//! The tile that a call program marks as the one that speaks, by the color of its thin border.

use crate::platform::meeting_screen::{Layout, Rect};

/// The shortest side of a border, in pixels and as a part of the window.
const SHORTEST: usize = 24;
const SHARE: f32 = 0.05;
/// How far the corner of two sides may be open.
const SLACK: usize = 3;
/// The most lines of one direction in a border. A filled shape has more.
const THICK: usize = 24;

/// Whether a pixel has the color of the mark: Zoom green, Meet blue, Teams indigo.
fn is_mark(layout: Layout, [red, green, blue]: [u8; 3]) -> bool {
    let (r, g, b) = (f32::from(red) / 255.0, f32::from(green) / 255.0, f32::from(blue) / 255.0);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let range = high - low;
    if range <= 0.0 {
        return false;
    }
    let sector = if high == r {
        ((g - b) / range).rem_euclid(6.0)
    } else if high == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    let (hue, saturation) = (sector * 60.0, range / high);
    match layout {
        Layout::Zoom => (100.0..=150.0).contains(&hue) && saturation >= 0.55 && high >= 0.45,
        Layout::Meet => (200.0..=232.0).contains(&hue) && saturation >= 0.45 && high >= 0.6,
        Layout::Teams => (234.0..=262.0).contains(&hue) && saturation >= 0.35 && high >= 0.45,
        Layout::Other => false,
    }
}

/// A line of marked pixels: `at` is its row or its column.
#[derive(Clone, Copy)]
struct Line {
    at: usize,
    from: usize,
    to: usize,
}

/// The lines of at least `shortest` pixels, over `lanes` rows or columns of `length` pixels.
fn lines(lanes: usize, length: usize, shortest: usize, marked: impl Fn(usize, usize) -> bool) -> Vec<Line> {
    let mut found = Vec::new();
    for at in 0..lanes {
        let mut start = None;
        for along in 0..=length {
            if along < length && marked(at, along) {
                start.get_or_insert(along);
            } else if let Some(from) = start.take().filter(|from| along - from >= shortest) {
                found.push(Line { at, from, to: along - 1 });
            }
        }
    }
    found
}

/// The largest box that rows and columns of the mark draw, in a picture of red, green, blue and alpha.
pub fn marked_tile(rgba: &[u8], width: usize, height: usize, layout: Layout) -> Option<Rect> {
    let mask: Vec<bool> = rgba.chunks_exact(4).map(|pixel| is_mark(layout, [pixel[0], pixel[1], pixel[2]])).collect();
    if mask.len() != width * height {
        return None;
    }
    let shortest = |side: usize| SHORTEST.max((side as f32 * SHARE) as usize);
    let rows = lines(height, width, shortest(width), |y, x| mask[y * width + x]);
    let columns = lines(width, height, shortest(height), |x, y| mask[y * width + x]);
    // Lines that touch are one shape: a row and a column that meet at a corner, and rows that lie on each other.
    let mut shape: Vec<usize> = (0..rows.len() + columns.len()).collect();
    fn root(shape: &mut [usize], mut at: usize) -> usize {
        while shape[at] != at {
            shape[at] = shape[shape[at]];
            at = shape[at];
        }
        at
    }
    let mut join = |a: usize, b: usize| {
        let (a, b) = (root(&mut shape, a), root(&mut shape, b));
        shape[a] = b;
    };
    let near = |at: usize, line: &Line| at + SLACK >= line.from && at <= line.to + SLACK;
    for (i, row) in rows.iter().enumerate() {
        for (j, column) in columns.iter().enumerate() {
            if near(column.at, row) && near(row.at, column) {
                join(i, rows.len() + j);
            }
        }
        for (j, other) in rows.iter().enumerate().skip(i + 1).take_while(|(_, other)| other.at <= row.at + 2) {
            if row.from <= other.to && other.from <= row.to {
                join(i, j);
            }
        }
    }
    let mut best: Option<(usize, usize, usize, usize)> = None;
    for shape_of in 0..shape.len() {
        if shape[shape_of] != shape_of {
            continue;
        }
        let mut mine = |line: usize| root(&mut shape, line) == shape_of;
        let across: Vec<&Line> = rows.iter().enumerate().filter(|(i, _)| mine(*i)).map(|(_, row)| row).collect();
        let down: Vec<&Line> = columns.iter().enumerate().filter(|(j, _)| mine(rows.len() + j)).map(|(_, column)| column).collect();
        if across.is_empty() || down.is_empty() || across.len() > THICK || down.len() > THICK {
            continue;
        }
        let left = across.iter().map(|row| row.from).chain(down.iter().map(|column| column.at)).min()?;
        let right = across.iter().map(|row| row.to).chain(down.iter().map(|column| column.at)).max()? + 1;
        let top = down.iter().map(|column| column.from).chain(across.iter().map(|row| row.at)).min()?;
        let bottom = down.iter().map(|column| column.to).chain(across.iter().map(|row| row.at)).max()? + 1;
        let (wide, high) = (right - left, bottom - top);
        let (share, aspect) = ((wide * high) as f32 / (width * height) as f32, wide as f32 / high as f32);
        if (0.015..=0.6).contains(&share) && (0.5..=3.2).contains(&aspect) && best.is_none_or(|(_, _, w, h)| wide * high > w * h) {
            best = Some((left, top, wide, high));
        }
    }
    let (width, height) = (width as f32, height as f32);
    best.map(|(x, y, w, h)| Rect::new(x as f32 / width, y as f32 / height, w as f32 / width, h as f32 / height))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GREEN: [u8; 3] = [35, 217, 89];
    const WIDTH: usize = 640;
    const HEIGHT: usize = 360;

    fn window(fills: &[(usize, usize, usize, usize, [u8; 3])]) -> Vec<u8> {
        let mut rgba = [30, 30, 30, 255].repeat(WIDTH * HEIGHT);
        for &(x, y, w, h, [r, g, b]) in fills {
            for at in (y..y + h).flat_map(|row| (x..x + w).map(move |column| (row * WIDTH + column) * 4)) {
                rgba[at..at + 3].copy_from_slice(&[r, g, b]);
            }
        }
        rgba
    }

    fn border(x: usize, y: usize, w: usize, h: usize, color: [u8; 3]) -> [(usize, usize, usize, usize, [u8; 3]); 4] {
        [(x, y, w, 3, color), (x, y + h - 3, w, 3, color), (x, y, 3, h, color), (x + w - 3, y, 3, h, color)]
    }

    #[test]
    fn the_border_of_the_speaker_is_found_and_a_filled_shape_is_not() {
        let mut fills = border(200, 60, 160, 90, GREEN).to_vec();
        // A green button, larger than a line and full.
        fills.push((400, 200, 120, 60, GREEN));
        let found = marked_tile(&window(&fills), WIDTH, HEIGHT, Layout::Zoom).unwrap();
        assert_eq!(found, Rect::new(200.0 / 640.0, 60.0 / 360.0, 160.0 / 640.0, 90.0 / 360.0));
        assert_eq!(marked_tile(&window(&fills[4..]), WIDTH, HEIGHT, Layout::Zoom), None);
    }

    #[test]
    fn each_program_has_its_own_color() {
        let meet = window(&border(200, 60, 160, 90, [26, 115, 232]));
        let teams = window(&border(200, 60, 160, 90, [91, 95, 199]));
        assert!(marked_tile(&meet, WIDTH, HEIGHT, Layout::Meet).is_some());
        assert!(marked_tile(&teams, WIDTH, HEIGHT, Layout::Teams).is_some());
        for (window, layout) in [(&meet, Layout::Zoom), (&meet, Layout::Teams), (&teams, Layout::Meet), (&teams, Layout::Other)] {
            assert_eq!(marked_tile(window, WIDTH, HEIGHT, layout), None, "{layout:?}");
        }
    }

    #[test]
    fn a_line_alone_or_a_small_box_is_no_tile() {
        assert_eq!(marked_tile(&window(&[(100, 50, 300, 3, GREEN)]), WIDTH, HEIGHT, Layout::Zoom), None);
        assert_eq!(marked_tile(&window(&border(100, 50, 40, 30, GREEN)), WIDTH, HEIGHT, Layout::Zoom), None);
        assert_eq!(marked_tile(&[], WIDTH, HEIGHT, Layout::Zoom), None);
    }
}
