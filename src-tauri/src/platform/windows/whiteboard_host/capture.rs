//! A picture of a part of the screen, as GDI copies it. The windows that ask to stay out of a capture are not in it.

use crate::platform::Code;
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, HDC, SRCCOPY,
    },
};

const FAILED: Code = "captureFailed";

/// The surface of the whole desktop.
struct Desktop(HDC);

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: it came from `GetDC` with no window.
        unsafe { ReleaseDC(null_mut(), self.0) };
    }
}

struct Memory(HDC);

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: this owns the surface.
        unsafe { DeleteDC(self.0) };
    }
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: this owns the bitmap, and no surface holds it any more.
        unsafe { DeleteObject(self.0) };
    }
}

/// The pixels of `area` as red, green and blue, from the top left.
fn pixels(area: &RECT) -> Result<(u32, u32, Vec<u8>), Code> {
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    if width <= 0 || height <= 0 {
        return Err(FAILED);
    }
    // SAFETY: each handle is checked and lives in its guard. The buffer holds four bytes per pixel, as the header says.
    unsafe {
        let desktop = Some(GetDC(null_mut())).filter(|surface| !surface.is_null()).map(Desktop).ok_or(FAILED)?;
        let bitmap = Some(CreateCompatibleBitmap(desktop.0, width, height)).filter(|bitmap| !bitmap.is_null()).map(Bitmap).ok_or(FAILED)?;
        let memory = Some(CreateCompatibleDC(desktop.0)).filter(|surface| !surface.is_null()).map(Memory).ok_or(FAILED)?;
        let before = SelectObject(memory.0, bitmap.0);
        let copied = BitBlt(memory.0, 0, 0, width, height, desktop.0, area.left, area.top, SRCCOPY | CAPTUREBLT);
        SelectObject(memory.0, before);
        if copied == 0 {
            return Err(FAILED);
        }
        let mut format: BITMAPINFO = std::mem::zeroed();
        format.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: the first row is the top one.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut raw = vec![0u8; width as usize * height as usize * 4];
        if GetDIBits(memory.0, bitmap.0, 0, height as u32, raw.as_mut_ptr().cast(), &mut format, DIB_RGB_COLORS) != height {
            return Err(FAILED);
        }
        let colors = raw.chunks_exact(4).flat_map(|pixel| [pixel[2], pixel[1], pixel[0]]).collect();
        Ok((width as u32, height as u32, colors))
    }
}

pub fn png(area: &RECT) -> Result<Vec<u8>, Code> {
    let (width, height, colors) = pixels(area)?;
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(|_| FAILED)?;
    writer.write_image_data(&colors).map_err(|_| FAILED)?;
    writer.finish().map_err(|_| FAILED)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_of_the_screen_has_the_size_that_was_asked() {
        // A session with no desktop, as one over SSH, has nothing to copy.
        let Ok(bytes) = png(&RECT { left: 10, top: 20, right: 73, bottom: 51 }) else {
            println!("skipped: no desktop");
            return;
        };
        let picture = image::load_from_memory(&bytes).unwrap();
        assert_eq!((picture.width(), picture.height()), (63, 31));
        assert_eq!(png(&RECT { left: 10, top: 20, right: 10, bottom: 51 }), Err(FAILED));
    }
}
