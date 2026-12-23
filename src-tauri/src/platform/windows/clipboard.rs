//! The Windows adapter of `Clipboard`.

use super::registry::wide;
use crate::platform::{Clipboard, Code};
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::{null, null_mut}, sync::Arc, thread, time::Duration};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND},
    Graphics::Gdi::{BITMAPV5HEADER, BI_BITFIELDS, BI_RGB, LCS_GM_IMAGES},
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData},
        Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE},
        Ole::{CF_DIBV5, CF_HDROP, CF_UNICODETEXT},
    },
    UI::{
        Shell::DragQueryFileW,
        WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
    },
};

const FAILED: Code = "copyFailed";
const IMAGE_FAILED: Code = "clipboardWriteFailed";
/// Another program holds the clipboard for an instant while it reads or writes it.
const TRIES: u32 = 20;
const WAIT: Duration = Duration::from_millis(25);
/// The names that Microsoft gives for what no history keeps and no other device gets. Zero says no.
const CONCEALED: [&str; 3] = ["ExcludeClipboardContentFromMonitorProcessing", "CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"];
/// The name that browsers and Office give a picture in PNG.
const PNG: &str = "PNG";
const PNG_START: &[u8] = b"\x89PNG\r\n\x1a\n";
/// A picture bigger than this on a side is none that a person copied.
const MAX_SIDE: u32 = 32_768;
/// The color space `sRGB`, from `wingdi.h`.
const SRGB: u32 = 0x7352_4742;

pub fn adapter() -> Arc<dyn Clipboard> {
    Arc::new(System)
}

struct System;

/// The clipboard, open for this thread until it drops. A window owns it: without one, Windows refuses what is written.
struct Open(HWND);

impl Open {
    fn new() -> Option<Self> {
        // SAFETY: a window that only takes messages, of a class that Windows has, with no menu and no data.
        let window = unsafe {
            CreateWindowExW(0, wide("STATIC").as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), null_mut(), null())
        };
        if window.is_null() {
            return None;
        }
        for _ in 0..TRIES {
            // SAFETY: the window is of this thread.
            if unsafe { OpenClipboard(window) } != 0 {
                return Some(Self(window));
            }
            thread::sleep(WAIT);
        }
        // SAFETY: the window is of this thread and nothing else holds it.
        unsafe { DestroyWindow(window) };
        None
    }

    fn clear(&self) -> bool {
        // SAFETY: this thread has the clipboard open.
        unsafe { EmptyClipboard() != 0 }
    }

    fn put(&self, format: u32, bytes: &[u8]) -> bool {
        // SAFETY: the memory is movable, as the clipboard asks, and holds at least one byte. It is locked while it is
        // written, up to its size. Windows owns it once it took it, and it is freed here only when it did not.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1));
            if memory.is_null() {
                return false;
            }
            let target = GlobalLock(memory);
            if !target.is_null() {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast(), bytes.len());
                GlobalUnlock(memory);
                if !SetClipboardData(format, memory).is_null() {
                    return true;
                }
            }
            GlobalFree(memory);
            false
        }
    }

    fn get(&self, format: u32) -> Option<Vec<u8>> {
        // SAFETY: the clipboard is open, so the memory it gives stays while it is locked and copied, up to its size.
        unsafe {
            let memory = GetClipboardData(format);
            if memory.is_null() {
                return None;
            }
            let source = GlobalLock(memory);
            if source.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(source.cast::<u8>(), GlobalSize(memory)).to_vec();
            GlobalUnlock(memory);
            Some(bytes)
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this thread opened the clipboard and made the window.
        unsafe {
            CloseClipboard();
            DestroyWindow(self.0);
        }
    }
}

fn has(format: u32) -> bool {
    // SAFETY: the call takes a plain value.
    unsafe { IsClipboardFormatAvailable(format) != 0 }
}

fn named(name: &str) -> Option<u32> {
    // SAFETY: the name ends with zero.
    let format = unsafe { RegisterClipboardFormatW(wide(name).as_ptr()) };
    (format != 0).then_some(format)
}

/// The text as Windows keeps it: UTF-16 with a zero at its end, and both marks at the end of each line.
fn text_bytes(text: &str) -> Vec<u8> {
    let lines = text.replace("\r\n", "\n").replace('\n', "\r\n");
    wide(&lines).iter().flat_map(|unit| unit.to_le_bytes()).collect()
}

/// The pixels of a PNG as rows of red, green, blue, and alpha from the top, with the width and height.
fn decode(png: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    pixels.truncate(frame.buffer_size());
    let rgba = match frame.color_type {
        png::ColorType::Rgba => pixels,
        png::ColorType::GrayscaleAlpha => pixels.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => return None,
    };
    Some((rgba, frame.width, frame.height))
}

fn encode(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().ok()?.write_image_data(rgba).ok()?;
    Some(data)
}

/// The picture as `CF_DIBV5`: the header, then the rows from the bottom, in blue, green, red, and alpha.
fn bitmap(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    // SAFETY: the struct is plain data, so all zeros is a valid value.
    let mut header: BITMAPV5HEADER = unsafe { std::mem::zeroed() };
    header.bV5Size = size_of::<BITMAPV5HEADER>() as u32;
    header.bV5Width = i32::try_from(width).ok()?;
    header.bV5Height = i32::try_from(height).ok()?;
    header.bV5Planes = 1;
    header.bV5BitCount = 32;
    header.bV5Compression = BI_BITFIELDS;
    header.bV5SizeImage = u32::try_from(rgba.len()).ok()?;
    header.bV5RedMask = 0x00ff_0000;
    header.bV5GreenMask = 0x0000_ff00;
    header.bV5BlueMask = 0x0000_00ff;
    header.bV5AlphaMask = 0xff00_0000;
    header.bV5CSType = SRGB;
    header.bV5Intent = LCS_GM_IMAGES as u32;
    // SAFETY: the struct is plain data with no padding, read as its bytes.
    let mut data = unsafe { std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of::<BITMAPV5HEADER>()) }.to_vec();
    for row in rgba.chunks_exact(width as usize * 4).rev() {
        data.extend(row.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
    }
    Some(data)
}

/// A picture that Windows gives as `CF_DIBV5`, in PNG. It reads the two kinds that a copied picture has, 24 and 32 bits
/// in the usual order, and nothing else.
fn bitmap_png(data: &[u8]) -> Option<Vec<u8>> {
    let long = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let short = |at: usize| Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?));
    let (size, width, height) = (long(0)? as usize, long(4)?, long(8)? as i32);
    let (bits, kind, colors) = (short(14)?, long(16)?, long(32)? as usize);
    let (rows, from_top) = (height.unsigned_abs(), height < 0);
    if size < size_of::<BITMAPV5HEADER>() || !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&rows) {
        return None;
    }
    let usual = [long(40)?, long(44)?, long(48)?] == [0x00ff_0000, 0x0000_ff00, 0x0000_00ff];
    let step = match (bits, kind) {
        (32, BI_RGB) => 4,
        (32, BI_BITFIELDS) if usual => 4,
        (24, BI_RGB) => 3,
        _ => return None,
    };
    // Each row fills whole groups of four bytes.
    let stride = (width as usize * step).next_multiple_of(4);
    // Windows puts the three masks after the header again when it made this form from an older one.
    let mut start = size.checked_add(colors.checked_mul(4)?)?;
    let length = stride.checked_mul(rows as usize)?;
    if kind == BI_BITFIELDS && data.len() >= start.checked_add(12)?.checked_add(length)? {
        start += 12;
    }
    let pixels = data.get(start..start.checked_add(length)?)?;
    let mut rgba = Vec::with_capacity(width as usize * rows as usize * 4);
    for row in 0..rows as usize {
        let row = if from_top { row } else { rows as usize - 1 - row };
        for pixel in pixels[row * stride..][..width as usize * step].chunks_exact(step) {
            rgba.extend([pixel[2], pixel[1], pixel[0], if step == 4 { pixel[3] } else { 255 }]);
        }
    }
    // A program that knows no alpha leaves it all zero, and its picture is not an empty one.
    if rgba.chunks_exact(4).all(|pixel| pixel[3] == 0) {
        rgba.chunks_exact_mut(4).for_each(|pixel| pixel[3] = 255);
    }
    encode(&rgba, width, rows)
}

impl Clipboard for System {
    fn write(&self, text: &str, concealed: bool) -> Result<(), Code> {
        // Every name is known before anything changes, so a secret is never there without its marks.
        let marks: Vec<u32> = if concealed { CONCEALED.iter().map(|name| named(name)).collect::<Option<_>>().ok_or(FAILED)? } else { Vec::new() };
        let clipboard = Open::new().ok_or(FAILED)?;
        let written = clipboard.clear()
            && marks.iter().all(|mark| clipboard.put(*mark, &0u32.to_le_bytes()))
            && clipboard.put(u32::from(CF_UNICODETEXT), &text_bytes(text));
        written.then_some(()).ok_or(FAILED)
    }

    fn pasted_files(&self) -> Vec<PathBuf> {
        if !has(u32::from(CF_HDROP)) {
            return Vec::new();
        }
        let Some(_clipboard) = Open::new() else { return Vec::new() };
        // SAFETY: the clipboard is open, so the list that it gives stays through the calls. A null buffer asks for the
        // length, and each buffer has room for the text and its zero.
        unsafe {
            let list = GetClipboardData(u32::from(CF_HDROP));
            if list.is_null() {
                return Vec::new();
            }
            (0..DragQueryFileW(list, u32::MAX, null_mut(), 0))
                .filter_map(|at| {
                    let length = DragQueryFileW(list, at, null_mut(), 0);
                    let mut text = vec![0u16; length as usize + 1];
                    let read = DragQueryFileW(list, at, text.as_mut_ptr(), length + 1);
                    let path = PathBuf::from(OsString::from_wide(&text[..read as usize]));
                    path.is_absolute().then_some(path)
                })
                .collect()
        }
    }

    fn pasted_image_png(&self) -> Option<Vec<u8>> {
        if has(u32::from(CF_HDROP)) || has(u32::from(CF_UNICODETEXT)) {
            return None;
        }
        let clipboard = Open::new()?;
        // The memory may be longer than what was put in it. A PNG says where it ends, so the rest does no harm.
        let png = named(PNG).filter(|format| has(*format)).and_then(|format| clipboard.get(format)).filter(|data| data.starts_with(PNG_START));
        png.or_else(|| bitmap_png(&clipboard.get(u32::from(CF_DIBV5))?))
    }

    /// The picture as PNG, which keeps it exact, and as the bitmap that every program reads.
    fn write_image_png(&self, png: &[u8]) -> Result<(), Code> {
        if !png.starts_with(PNG_START) {
            return Err("badRequest");
        }
        let (rgba, width, height) = decode(png).ok_or("badRequest")?;
        let bitmap = bitmap(&rgba, width, height).ok_or("badRequest")?;
        let format = named(PNG).ok_or(IMAGE_FAILED)?;
        let clipboard = Open::new().ok_or(IMAGE_FAILED)?;
        let written = clipboard.clear() && clipboard.put(format, png) && clipboard.put(u32::from(CF_DIBV5), &bitmap);
        written.then_some(()).ok_or(IMAGE_FAILED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIXELS: [u8; 24] = [255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 255, 1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 10];

    #[test]
    fn a_text_ends_with_zero_and_its_lines_with_both_marks() {
        let units: Vec<u16> = text_bytes("a\nb\r\né").chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        assert_eq!(String::from_utf16(&units).unwrap(), "a\r\nb\r\né\0");
    }

    #[test]
    fn a_picture_comes_back_from_its_bitmap_and_a_broken_one_gives_nothing() {
        let bitmap = bitmap(&PIXELS, 2, 3).unwrap();
        assert_eq!(decode(&bitmap_png(&bitmap).unwrap()), Some((PIXELS.to_vec(), 2, 3)));
        // The masks again after the header, as Windows writes when it converts.
        let mut again = bitmap.clone();
        again.splice(124..124, [0u8; 12]);
        assert_eq!(decode(&bitmap_png(&again).unwrap()), Some((PIXELS.to_vec(), 2, 3)));
        for cut in [0, 20, 60, 124, bitmap.len() - 1] {
            assert_eq!(bitmap_png(&bitmap[..cut]), None, "{cut}");
        }
        let mut huge = bitmap;
        huge[4..8].copy_from_slice(&i32::MAX.to_le_bytes());
        assert_eq!(bitmap_png(&huge), None);
    }

    /// It replaces what the person copied, so it runs only on request: `cargo test the_clipboard_keeps -- --ignored`.
    #[test]
    #[ignore = "it writes to the clipboard of the person"]
    fn the_clipboard_keeps_a_text_a_secret_and_a_picture() {
        System.write("plain é", false).unwrap();
        let read = |format: u32| Open::new().unwrap().get(format);
        assert!(read(u32::from(CF_UNICODETEXT)).unwrap().starts_with(&text_bytes("plain é")));
        assert!(!has(named(CONCEALED[1]).unwrap()));
        System.write("secret", true).unwrap();
        for name in CONCEALED {
            assert_eq!(read(named(name).unwrap()).unwrap()[..4], [0; 4], "{name}");
        }
        assert_eq!(System.pasted_image_png(), None);
        let png = encode(&PIXELS, 2, 3).unwrap();
        System.write_image_png(&png).unwrap();
        assert_eq!(decode(&System.pasted_image_png().unwrap()), Some((PIXELS.to_vec(), 2, 3)));
        assert!(System.pasted_files().is_empty());
        System.write("", false).unwrap();
    }
}
