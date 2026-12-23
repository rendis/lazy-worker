//! The Linux adapter of `Clipboard`, through GTK, which lives on the main thread.

use super::main_thread;
use crate::platform::{Clipboard, Code};
use gtk::{
    gdk::{Atom, SELECTION_CLIPBOARD},
    gdk_pixbuf::PixbufLoader,
    glib,
    prelude::*,
    TargetEntry, TargetFlags,
};
use std::{
    path::PathBuf,
    sync::{mpsc::sync_channel, Arc},
    time::Duration,
};

/// What KDE and the managers that follow it skip.
const CONCEALED: &str = "x-kde-passwordManagerHint";

pub fn adapter() -> Arc<dyn Clipboard> {
    Arc::new(Selection)
}

struct Selection;

fn clipboard() -> gtk::Clipboard {
    gtk::Clipboard::get(&SELECTION_CLIPBOARD)
}

/// The names that apps ask text by.
const TEXT: [&str; 4] = ["UTF8_STRING", "text/plain;charset=utf-8", "text/plain", "STRING"];

fn write_concealed(text: String) -> bool {
    let targets: Vec<TargetEntry> =
        TEXT.iter().chain([&CONCEALED]).enumerate().map(|(at, name)| TargetEntry::new(name, TargetFlags::empty(), at as u32)).collect();
    clipboard().set_with_data(&targets, move |_, selection, asked| {
        if asked as usize == TEXT.len() {
            selection.set(&Atom::intern(CONCEALED), 8, b"secret");
        } else {
            selection.set_text(&text);
        }
    })
}

/// The text in the clipboard, for a viewer of this screen, or nothing when the app that copied it calls it a secret. For
/// any thread but the main one, which goes on meanwhile.
pub fn shared_text() -> Option<String> {
    let (found, answer) = sync_channel(1);
    glib::idle_add_once(move || {
        clipboard().request_contents(&Atom::intern("TARGETS"), move |clipboard, targets| {
            let targets = targets.targets().unwrap_or_default();
            let text = targets.iter().any(|target| TEXT.contains(&target.name().as_str()));
            if text && !targets.iter().any(|target| target.name() == CONCEALED) {
                clipboard.request_text(move |_, text| drop(found.try_send(text.map(str::to_owned))));
            }
        });
    });
    answer.recv_timeout(Duration::from_secs(1)).ok().flatten()
}

impl Clipboard for Selection {
    fn write(&self, text: &str, concealed: bool) -> Result<(), Code> {
        let text = text.to_owned();
        let written = main_thread::run(move || {
            if concealed {
                return write_concealed(text);
            }
            clipboard().set_text(&text);
            true
        });
        (written == Some(true)).then_some(()).ok_or("copyFailed")
    }

    fn pasted_files(&self) -> Vec<PathBuf> {
        let uris = main_thread::run(|| clipboard().wait_for_uris().iter().map(ToString::to_string).collect::<Vec<_>>());
        uris.unwrap_or_default().iter().filter_map(|uri| glib::filename_from_uri(uri).ok()).map(|(path, _)| path).filter(|path| path.is_absolute()).collect()
    }

    fn pasted_image_png(&self) -> Option<Vec<u8>> {
        main_thread::run(|| {
            let clipboard = clipboard();
            if clipboard.wait_is_uris_available() || clipboard.wait_is_text_available() {
                return None;
            }
            clipboard.wait_for_image()?.save_to_bufferv("png", &[]).ok()
        })?
    }

    fn write_image_png(&self, png: &[u8]) -> Result<(), Code> {
        if !png.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
            return Err("badRequest");
        }
        let png = png.to_vec();
        let written = main_thread::run(move || {
            let loader = PixbufLoader::with_type("png").ok()?;
            loader.write(&png).ok()?;
            loader.close().ok()?;
            clipboard().set_image(&loader.pixbuf()?);
            Some(())
        });
        written.flatten().ok_or("clipboardWriteFailed")
    }
}
