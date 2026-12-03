//! When the window of a meeting changed enough to be looked at, and when a picture of its shared content is new.
//! The perceptual hash is `image_hasher` (https://crates.io/crates/image_hasher, a maintained fork of img_hash): the
//! gradient hash (dHash, after Dr. Krawetz's outline) at 32 by 32. Two hashes are compared by their Hamming distance,
//! divided by the bits (`0.0` the same, about `0.5` unrelated). The thresholds were measured on the fixtures of the
//! tests below (a Teams-like window: a strip of tiles, a ring, a cursor, noise, slides of text): a ring, a cursor or
//! noise moved the hash of the shared area by at most 0.02 and of the whole window by 0.04, another slide by 0.29 to
//! 0.38 and 0.29 to 0.31. The mean hash of the DCT (pHash) did not tell slides of text apart (0.01) and was left out.
//! The capture hides the cursor (`showsCursor = false`). Pictures are small (the adapter sends at most 512 pixels wide).
//!
//! Two questions, two hashes:
//! - the whole window against the last window that was analyzed: is it worth asking the model? (`TRIGGER`)
//! - the cut of the shared area against the pictures kept before: is it a new picture? (`NEW_PICTURE`), with the rule
//!   for a slide that comes back (A, B, A within a few seconds keeps A once).

use crate::platform::meeting_screen::{Rect, Thumb};
use image::{imageops, RgbaImage};
use image_hasher::{HashAlg, Hasher, HasherConfig, ImageHash};
use std::time::{Duration, Instant};

/// The share of bits from which the window is a different window and the model is asked.
pub const TRIGGER: f32 = 0.10;
/// The share of bits from which a cut is not the picture that was kept.
pub const NEW_PICTURE: f32 = 0.15;
/// A slide that came back is kept again only after this long.
pub const RETURN_AFTER: Duration = Duration::from_secs(20);
/// How many kept pictures are remembered.
pub const MEMORY: usize = 4;
const SIDE: u32 = 32;

pub struct Fingerprinter(Hasher);

#[derive(Clone, Debug, PartialEq)]
pub struct Fingerprint(ImageHash);

impl Default for Fingerprinter {
    fn default() -> Self {
        Self(HasherConfig::new().hash_alg(HashAlg::Gradient).hash_size(SIDE, SIDE).to_hasher())
    }
}

impl Fingerprinter {
    /// The hash of a thumb, or of the part `area` of it. `None` for pixels that do not fill the size, or an empty area.
    pub fn of(&self, thumb: &Thumb, area: Option<Rect>) -> Option<Fingerprint> {
        let full = RgbaImage::from_raw(thumb.width, thumb.height, thumb.rgba.clone())?;
        let image = match area {
            None => full,
            Some(area) => {
                let (w, h) = (f64::from(thumb.width), f64::from(thumb.height));
                let x = (f64::from(area.x) * w).floor().clamp(0.0, w - 1.0) as u32;
                let y = (f64::from(area.y) * h).floor().clamp(0.0, h - 1.0) as u32;
                let width = ((f64::from(area.w) * w).ceil() as u32).min(thumb.width - x);
                let height = ((f64::from(area.h) * h).ceil() as u32).min(thumb.height - y);
                if width < 4 || height < 4 {
                    return None;
                }
                imageops::crop_imm(&full, x, y, width, height).to_image()
            }
        };
        Some(Fingerprint(self.0.hash_image(&image)))
    }
}

impl Fingerprint {
    /// How different two hashes are: the share of bits that differ.
    pub fn distance(&self, other: &Fingerprint) -> f32 {
        let bits = (self.0.as_bytes().len() * 8).max(1) as f32;
        self.0.dist(&other.0) as f32 / bits
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// Looks like the last picture that was kept.
    Same,
    /// Looks like an older picture that was kept less than `RETURN_AFTER` ago.
    Soon,
    /// A picture to keep. `similar` are the places of the older pictures it replaces in the memory (a slide that came back).
    New { similar: Vec<usize> },
}

/// The pictures kept lately: their hashes and when they were kept, oldest first.
#[derive(Default)]
pub struct Kept {
    pictures: Vec<(Fingerprint, Instant)>,
}

impl Kept {
    pub fn judge(&self, cut: &Fingerprint, now: Instant) -> Verdict {
        let near = |picture: &Fingerprint| cut.distance(picture) < NEW_PICTURE;
        let Some((last, _)) = self.pictures.last() else { return Verdict::New { similar: Vec::new() } };
        if near(last) {
            return Verdict::Same;
        }
        let older = &self.pictures[..self.pictures.len() - 1];
        if older.iter().any(|(picture, at)| near(picture) && now.saturating_duration_since(*at) < RETURN_AFTER) {
            return Verdict::Soon;
        }
        Verdict::New { similar: older.iter().enumerate().filter(|(_, (picture, _))| near(picture)).map(|(place, _)| place).collect() }
    }

    /// The picture with this hash was kept, in place of the ones at `similar`.
    pub fn record(&mut self, cut: Fingerprint, similar: &[usize], now: Instant) {
        let mut place = 0;
        self.pictures.retain(|_| {
            place += 1;
            !similar.contains(&(place - 1))
        });
        self.pictures.push((cut, now));
        if self.pictures.len() > MEMORY {
            self.pictures.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 256;
    const H: u32 = 144;

    /// A Teams-like window: dark background, a strip of tiles at the top, the slide below it, a ring around one tile.
    fn window(slide: usize, ring: bool, cursor: bool, noise: u8) -> Thumb {
        let mut rgba = vec![0u8; (W * H * 4) as usize];
        let mut seed = 12345u32;
        for y in 0..H {
            for x in 0..W {
                let (mut r, mut g, mut b) = (32u8, 32u8, 36u8);
                // The strip: five tiles of different color between y 6 and y 30.
                if (6..30).contains(&y) && x % 48 > 6 && x % 48 < 44 && x > 10 && x < 250 {
                    let tile = (x / 48) as u8;
                    (r, g, b) = (60 + tile * 30, 90, 150 - tile * 20);
                }
                if ring && (6..30).contains(&y) && ((100..=103).contains(&x) || (138..=141).contains(&x) || y == 6 || y == 29) && (100..=141).contains(&x) {
                    (r, g, b) = (98, 100, 199);
                }
                // The slide: white, with lines of text that differ for each slide.
                if (36..140).contains(&y) && (10..246).contains(&x) {
                    (r, g, b) = (245, 245, 245);
                    let line = (y - 36) / 10;
                    let dark = (y - 36) % 10 < 3 && ((x as usize * (slide + 3) + line as usize * 17 * (slide + 1)) % 61) < 40 + (line as usize * slide % 7);
                    if dark {
                        (r, g, b) = (30, 30, 40);
                    }
                }
                if cursor && (120..126).contains(&x) && (70..80).contains(&y) {
                    (r, g, b) = (0, 0, 0);
                }
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let jitter = if noise > 0 { ((seed >> 24) % (u32::from(noise) * 2 + 1)) as i32 - i32::from(noise) } else { 0 };
                let at = ((y * W + x) * 4) as usize;
                rgba[at] = (i32::from(r) + jitter).clamp(0, 255) as u8;
                rgba[at + 1] = (i32::from(g) + jitter).clamp(0, 255) as u8;
                rgba[at + 2] = (i32::from(b) + jitter).clamp(0, 255) as u8;
                rgba[at + 3] = 255;
            }
        }
        Thumb { frame: 1, width: W, height: H, rgba }
    }

    /// The shared area of the fixture, as the model would box it.
    const SLIDE: Rect = Rect { x: 0.04, y: 0.25, w: 0.92, h: 0.72 };

    #[test]
    fn a_ring_a_cursor_or_noise_never_moves_the_hash_of_the_shared_area_and_another_slide_does() {
        let hasher = Fingerprinter::default();
        let base = hasher.of(&window(1, false, false, 0), Some(SLIDE)).unwrap();
        for (label, thumb) in [
            ("ring", window(1, true, false, 0)),
            ("cursor", window(1, false, true, 0)),
            ("noise", window(1, false, false, 6)),
            ("all", window(1, true, true, 6)),
        ] {
            let distance = base.distance(&hasher.of(&thumb, Some(SLIDE)).unwrap());
            assert!(distance < NEW_PICTURE, "{label}: {distance}");
        }
        for other in [2, 3, 4] {
            let distance = base.distance(&hasher.of(&window(other, false, false, 0), Some(SLIDE)).unwrap());
            assert!(distance >= NEW_PICTURE, "slide {other}: {distance}");
        }
    }

    #[test]
    fn the_whole_window_trigger_sees_a_new_slide_and_not_a_ring() {
        let hasher = Fingerprinter::default();
        let base = hasher.of(&window(1, false, false, 0), None).unwrap();
        assert!(base.distance(&hasher.of(&window(1, true, true, 6), None).unwrap()) < TRIGGER);
        assert!(base.distance(&hasher.of(&window(3, false, false, 0), None).unwrap()) >= TRIGGER);
    }

    #[test]
    fn a_thumb_that_does_not_fill_its_size_or_an_empty_area_has_no_hash() {
        let hasher = Fingerprinter::default();
        let mut thumb = window(1, false, false, 0);
        assert!(hasher.of(&thumb, Some(Rect::new(0.5, 0.5, 0.001, 0.001))).is_none());
        thumb.rgba.pop();
        assert!(hasher.of(&thumb, None).is_none());
    }

    #[test]
    fn the_same_slide_is_not_kept_again_and_a_slide_that_comes_back_is_kept_once_in_a_while() {
        let hasher = Fingerprinter::default();
        let [a, b] = [1, 2].map(|slide| hasher.of(&window(slide, false, false, 0), Some(SLIDE)).unwrap());
        let a_noisy = hasher.of(&window(1, true, true, 6), Some(SLIDE)).unwrap();
        let start = Instant::now();
        let mut kept = Kept::default();
        assert_eq!(kept.judge(&a, start), Verdict::New { similar: Vec::new() });
        kept.record(a.clone(), &[], start);
        assert_eq!(kept.judge(&a_noisy, start + Duration::from_secs(1)), Verdict::Same);
        assert_eq!(kept.judge(&b, start + Duration::from_secs(2)), Verdict::New { similar: Vec::new() });
        kept.record(b.clone(), &[], start + Duration::from_secs(2));
        assert_eq!(kept.judge(&a, start + Duration::from_secs(5)), Verdict::Soon, "A, B, A within seconds keeps A once");
        let later = start + RETURN_AFTER + Duration::from_secs(1);
        assert_eq!(kept.judge(&a, later), Verdict::New { similar: vec![0] });
        kept.record(a.clone(), &[0], later);
        // B is gone from the front, A is the last again.
        assert_eq!(kept.judge(&a_noisy, later), Verdict::Same);
    }

    #[test]
    fn the_memory_holds_the_latest_pictures() {
        let hasher = Fingerprinter::default();
        let mut kept = Kept::default();
        let now = Instant::now();
        for slide in 1..=6 {
            kept.record(hasher.of(&window(slide, false, false, 0), Some(SLIDE)).unwrap(), &[], now);
        }
        assert_eq!(kept.pictures.len(), MEMORY);
    }
}
