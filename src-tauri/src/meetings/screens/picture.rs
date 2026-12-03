//! A picture of shared content as WebP, the format that every platform and webview reads. It is encoded lossless
//! (`image-webp`, the pure Rust encoder of the image-rs project), so text on a slide stays sharp. The bytes go to the
//! vault sealed, and nowhere else.

use image_webp::{ColorType, WebPEncoder};
#[cfg(test)]
use image_webp::WebPDecoder;
#[cfg(test)]
use std::io::Cursor;

pub const MIME: &str = "image/webp";
/// The most pixels of one picture: a window of 4096 by 2304.
pub const MAX_PIXELS: u64 = 4096 * 2304;

/// The pixels (red, green, blue, alpha) as a WebP file. `None` for a size that the pixels do not fill, or too big.
pub fn encode(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let pixels = u64::from(width) * u64::from(height);
    if width == 0 || height == 0 || pixels > MAX_PIXELS || rgba.len() as u64 != pixels * 4 {
        return None;
    }
    let mut bytes = Vec::new();
    WebPEncoder::new(&mut bytes).encode(rgba, width, height, ColorType::Rgba8).ok()?;
    Some(bytes)
}

/// The pixels of a WebP file made by `encode`, with its size. Only the tests and the checks read pictures back.
#[cfg(test)]
pub fn decode(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = WebPDecoder::new(Cursor::new(bytes)).ok()?;
    let (width, height) = decoder.dimensions();
    let mut pixels = vec![0u8; decoder.output_buffer_size()?];
    decoder.read_image(&mut pixels).ok()?;
    let rgba = if decoder.has_alpha() {
        pixels
    } else {
        pixels.chunks_exact(3).flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255]).collect()
    };
    Some((width, height, rgba))
}

/// The size of a WebP file, read from its header. Anything else is no picture.
#[cfg(test)]
pub fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    WebPDecoder::new(Cursor::new(bytes)).ok().map(|decoder| decoder.dimensions())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slide-like picture: a white page, dark lines, a colored block.
    fn slide(width: u32, height: u32) -> Vec<u8> {
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let line = y % 12 < 2 && x > 8 && x < width - 8;
                let block = x > width / 2 && y > height / 2;
                rgba.extend(match (line, block) {
                    (true, _) => [20, 20, 30, 255],
                    (_, true) => [200, 90, 40, 255],
                    _ => [250, 250, 250, 255],
                });
            }
        }
        rgba
    }

    #[test]
    fn a_picture_comes_back_from_webp_as_it_went_in() {
        let (width, height) = (96, 54);
        let rgba = slide(width, height);
        let bytes = encode(&rgba, width, height).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WEBP");
        assert!(bytes.len() < rgba.len() / 4, "a slide compresses: {} of {}", bytes.len(), rgba.len());
        assert_eq!(size(&bytes), Some((width, height)));
        let (w, h, back) = decode(&bytes).unwrap();
        assert_eq!((w, h), (width, height));
        assert_eq!(back, rgba, "lossless");
    }

    #[test]
    fn pixels_that_do_not_fill_the_size_or_a_size_that_is_too_big_make_no_picture() {
        assert!(encode(&[0; 12], 2, 2).is_none());
        assert!(encode(&[], 0, 0).is_none());
        assert!(encode(&[0; 4], 100_000, 1).is_none());
        assert!(size(b"not a picture").is_none());
    }
}
