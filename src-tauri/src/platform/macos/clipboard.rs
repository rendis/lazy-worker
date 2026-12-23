//! The macOS adapter of `Clipboard`: the general pasteboard.
//!
//! `NSPasteboard` and `NSBitmapImageRep` take no main thread marker, so each call runs on the
//! caller's thread.

use crate::platform::{Clipboard, Code};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardTypeFileURL, NSPasteboardTypePNG,
    NSPasteboardTypeString, NSPasteboardTypeTIFF,
};
use objc2_foundation::{NSData, NSDictionary, NSString, NSURL};
use std::{path::PathBuf, sync::Arc};

pub fn adapter() -> Arc<dyn Clipboard> {
    Arc::new(Pasteboard)
}

struct Pasteboard;

/// The markers of nspasteboard.org: a clipboard manager skips an item that carries them.
const CONCEALED: [&str; 2] = ["org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType"];

impl Clipboard for Pasteboard {
    fn write(&self, text: &str, concealed: bool) -> Result<(), Code> {
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        // SAFETY: `NSPasteboardTypeString` is a standard AppKit pasteboard type constant.
        if !pasteboard.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString }) {
            return Err("copyFailed");
        }
        if concealed {
            for marker in CONCEALED {
                pasteboard.setString_forType(&NSString::from_str(""), &NSString::from_str(marker));
            }
        }
        Ok(())
    }

    fn pasted_files(&self) -> Vec<PathBuf> {
        let pasteboard = NSPasteboard::generalPasteboard();
        let Some(items) = pasteboard.pasteboardItems() else { return Vec::new() };
        items
            .iter()
            .filter_map(|item| {
                let text = item.stringForType(unsafe { NSPasteboardTypeFileURL })?;
                // Finder writes a file reference (`file:///.file/id=…`), so it becomes a path URL first.
                let url = NSURL::URLWithString(&text)?;
                if !url.isFileURL() {
                    return None;
                }
                let path = PathBuf::from(url.filePathURL()?.path()?.to_string());
                path.is_absolute().then_some(path)
            })
            .collect()
    }

    fn pasted_image_png(&self) -> Option<Vec<u8>> {
        let pasteboard = NSPasteboard::generalPasteboard();
        let types = pasteboard.types()?;
        let has = |kind: &NSString| types.iter().any(|entry| &*entry == kind);
        unsafe {
            if has(NSPasteboardTypeFileURL) || has(NSPasteboardTypeString) {
                return None;
            }
            if has(NSPasteboardTypePNG) {
                return pasteboard.dataForType(NSPasteboardTypePNG).map(|data| data.to_vec());
            }
            // Most apps put a picture there as TIFF; it is written again as PNG.
            let tiff = pasteboard.dataForType(NSPasteboardTypeTIFF)?;
            let image = NSBitmapImageRep::imageRepWithData(&tiff)?;
            image
                .representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
                .map(|data| data.to_vec())
        }
    }

    fn write_image_png(&self, png: &[u8]) -> Result<(), Code> {
        if !png.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
            return Err("badRequest");
        }
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        let data = NSData::with_bytes(png);
        // SAFETY: `NSPasteboardTypePNG` is a standard AppKit pasteboard type constant.
        let ok = unsafe { pasteboard.setData_forType(Some(&data), NSPasteboardTypePNG) };
        if ok {
            Ok(())
        } else {
            Err("clipboardWriteFailed")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes to the real pasteboard of the user, so it runs only on request:
    /// `cargo test the_pasteboard_keeps -- --ignored`. The previous text comes back afterwards.
    #[test]
    #[ignore]
    fn the_pasteboard_keeps_what_was_written() {
        let read = || NSPasteboard::generalPasteboard().stringForType(unsafe { NSPasteboardTypeString }).map(|text| text.to_string());
        let before = read();
        let probe = "lazy-worker pasteboard check \u{e9}\u{4e16}";
        let written = Pasteboard.write(probe, false);
        let found = read();
        if let Some(text) = before {
            Pasteboard.write(&text, false).unwrap();
        }
        assert_eq!(written, Ok(()));
        assert_eq!(found.as_deref(), Some(probe));
    }

    /// Reads the real pasteboard of the user, so it runs only on request, after a copy:
    /// `osascript -e 'set the clipboard to (POSIX file "/etc/hosts")'`, then
    /// `cargo test pasteboard_holds -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_pasteboard_holds_files_or_a_picture() {
        let files = Pasteboard.pasted_files();
        let image = Pasteboard.pasted_image_png();
        println!("files: {files:?}");
        println!("image: {:?} bytes", image.as_ref().map(Vec::len));
        assert!(!files.is_empty() || image.is_some_and(|png| png.starts_with(b"\x89PNG")));
    }
}
