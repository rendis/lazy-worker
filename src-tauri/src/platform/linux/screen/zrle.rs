//! The pixels of RFB: the format that a viewer asks for, and ZRLE, which writes a square of few colors in few bits and
//! compresses the result.

use super::rfb::{Area, Picture, TILE};
use flate2::{Compress, Compression, FlushCompress};
use std::io;

/// How a viewer wants a pixel: whole colors, never numbers of a palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// 1, 2 or 4.
    bytes: u8,
    depth: u8,
    big_endian: bool,
    max: [u16; 3],
    shift: [u8; 3],
}

impl Format {
    /// What the screen has: `0x00RRGGBB`, the lowest byte first.
    pub const OURS: Self = Self { bytes: 4, depth: 24, big_endian: false, max: [255; 3], shift: [16, 8, 0] };

    pub fn read(from: [u8; 16]) -> Option<Self> {
        let max = |at: usize| u16::from_be_bytes([from[at], from[at + 1]]);
        let format = Self { bytes: from[0] / 8, depth: from[1], big_endian: from[2] != 0, max: [max(4), max(6), max(8)], shift: [from[10], from[11], from[12]] };
        // Each color must be a run of bits that fits in the pixel.
        let fits = format.max.iter().zip(format.shift).all(|(max, shift)| (u32::from(*max) + 1).is_power_of_two() && u32::from(shift) + max.count_ones() <= u32::from(from[0]));
        (matches!(from[0], 8 | 16 | 32) && from[3] != 0 && fits).then_some(format)
    }

    pub fn bytes(&self) -> [u8; 16] {
        let mut out = [0; 16];
        out[..4].copy_from_slice(&[self.bytes * 8, self.depth, u8::from(self.big_endian), 1]);
        for (at, max) in self.max.iter().enumerate() {
            out[4 + at * 2..6 + at * 2].copy_from_slice(&max.to_be_bytes());
        }
        out[10..13].copy_from_slice(&self.shift);
        out
    }

    fn number(&self, pixel: u32) -> u32 {
        if *self == Self::OURS {
            return pixel & 0x00ff_ffff;
        }
        (0..3).fold(0, |number, color| {
            let value = pixel >> (16 - color * 8) & 0xff;
            number | ((value * u32::from(self.max[color]) + 127) / 255) << self.shift[color]
        })
    }

    pub fn write(&self, pixel: u32, out: &mut Vec<u8>) {
        self.part(pixel, 0, usize::from(self.bytes), out);
    }

    /// Some bytes of a pixel, counted from the lowest one.
    fn part(&self, pixel: u32, from: usize, count: usize, out: &mut Vec<u8>) {
        let bytes = self.number(pixel).to_le_bytes();
        let part = &bytes[from..from + count];
        if self.big_endian {
            out.extend(part.iter().rev());
        } else {
            out.extend(part);
        }
    }

    /// Which bytes ZRLE writes of a pixel: three, when all the colors are in three of its four. The standard leaves out a
    /// format that says a depth of 32, but Screen Sharing of macOS says it and expects three, as the known hosts do.
    pub fn short(&self) -> (usize, usize) {
        let used = (0..3).fold(0u32, |used, color| used | u32::from(self.max[color]) << self.shift[color]);
        match self.bytes {
            4 if used <= 0x00ff_ffff => (0, 3),
            4 if used & 0xff == 0 => (1, 3),
            bytes => (0, bytes.into()),
        }
    }
}

/// The one compressed stream of a connection.
pub struct Zrle {
    stream: Compress,
    plain: Vec<u8>,
}

impl Zrle {
    pub fn new() -> Self {
        Self { stream: Compress::new(Compression::fast(), true), plain: Vec::new() }
    }

    /// Writes an area as its length and its compressed squares.
    pub fn write(&mut self, out: &mut Vec<u8>, picture: &Picture, area: Area, format: &Format) -> io::Result<()> {
        self.plain.clear();
        let mut square = Vec::with_capacity(TILE * TILE);
        for y in (area.y..area.y + area.height).step_by(TILE) {
            for x in (area.x..area.x + area.width).step_by(TILE) {
                let (width, height) = (TILE.min(area.x + area.width - x), TILE.min(area.y + area.height - y));
                square.clear();
                for row in y..y + height {
                    let start = row * picture.width + x;
                    square.extend(picture.pixels[start..start + width].iter().map(|pixel| pixel & 0x00ff_ffff));
                }
                tile(&mut self.plain, &square, width, format);
            }
        }
        let length = out.len();
        out.extend([0; 4]);
        let mut read = 0;
        loop {
            out.reserve(32 * 1024);
            let before = self.stream.total_in();
            self.stream.compress_vec(&self.plain[read..], out, FlushCompress::Sync).map_err(io::Error::other)?;
            read += (self.stream.total_in() - before) as usize;
            // Room left says that nothing waits inside.
            if read == self.plain.len() && out.len() < out.capacity() {
                break;
            }
        }
        let written = u32::try_from(out.len() - length - 4).map_err(io::Error::other)?;
        out[length..length + 4].copy_from_slice(&written.to_be_bytes());
        Ok(())
    }
}

/// One square: a single color, up to 16 colors as numbers of a palette, or every pixel.
fn tile(out: &mut Vec<u8>, square: &[u32], width: usize, format: &Format) {
    let (from, count) = format.short();
    let mut palette: Vec<u32> = Vec::with_capacity(16);
    for pixel in square {
        if !palette.contains(pixel) {
            if palette.len() == 16 {
                palette.clear();
                break;
            }
            palette.push(*pixel);
        }
    }
    out.push(palette.len() as u8);
    if palette.is_empty() {
        return square.iter().for_each(|pixel| format.part(*pixel, from, count, out));
    }
    palette.iter().for_each(|color| format.part(*color, from, count, out));
    let bits = match palette.len() {
        1 => return,
        2 => 1,
        3 | 4 => 2,
        _ => 4,
    };
    for row in square.chunks(width) {
        for some in row.chunks(8 / bits) {
            let number = |pixel: &u32| palette.iter().position(|color| color == pixel).unwrap_or(0) as u8;
            out.push(some.iter().enumerate().fold(0, |byte, (at, pixel)| byte | number(pixel) << (8 - bits * (at + 1))));
        }
    }
}
