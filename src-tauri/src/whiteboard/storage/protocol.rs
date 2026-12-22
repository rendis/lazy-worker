//! Custom URI scheme (`board-asset://`) that serves decrypted Whiteboard media
//! assets and thumbnails directly from `BoardStore` with `Cache-Control: no-store`
//! and `X-Content-Type-Options: nosniff`.

use super::{crypto::is_valid_opaque_id, BoardStore};
use crate::whiteboard::host::LABEL_BOARD;
use std::sync::{mpsc, OnceLock};
use tauri::http::{header, Response, StatusCode, Uri};

pub const SCHEME: &str = "board-asset";

/// Only the main panel (library thumbnails) and the Board window may load encrypted Board assets.
/// Ephemeral Screen overlays and Controls strips never access the encrypted library.
pub fn allowed_window(label: &str) -> bool {
    label == "main" || label == LABEL_BOARD
}

/// Runs decryption work off the webview thread on a single bounded worker channel (matching
/// `meetings::screens::protocol::spawn`) so a board with many images never spawns unbounded OS threads.
pub fn spawn(job: impl FnOnce() + Send + 'static) {
    static WORKER: OnceLock<mpsc::Sender<Box<dyn FnOnce() + Send>>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (sender, jobs) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
        let _ = std::thread::Builder::new()
            .name("whiteboard-assets".into())
            .spawn(move || jobs.into_iter().for_each(|job| job()));
        sender
    });
    let _ = worker.send(Box::new(job));
}

fn safe_mime(mime: &str) -> &'static str {
    match mime {
        "image/png" => "image/png",
        "image/jpeg" => "image/jpeg",
        "image/gif" => "image/gif",
        "image/webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

/// Parses `board-asset://<id>[?still=1]`, `board-asset://preview/<id>`, or path-only `/preview/<id>` / `/<id>`.
enum AssetTarget<'a> {
    Asset(&'a str),
    Preview(&'a str),
}

fn parse_target(uri: &Uri) -> Option<AssetTarget<'_>> {
    let host = uri.host().unwrap_or("");
    let path = uri.path().trim_matches('/');
    if host == "preview" {
        return (!path.is_empty() && !path.contains('/')).then_some(AssetTarget::Preview(path));
    }
    if !host.is_empty() && host != "localhost" {
        if path.is_empty() {
            return Some(AssetTarget::Asset(host));
        }
        return None;
    }
    if let Some(board_id) = path.strip_prefix("preview/") {
        return (!board_id.is_empty() && !board_id.contains('/'))
            .then_some(AssetTarget::Preview(board_id));
    }
    (!path.is_empty() && !path.contains('/')).then_some(AssetTarget::Asset(path))
}

pub fn respond(store: Option<&BoardStore>, window_label: &str, uri: &Uri) -> Response<Vec<u8>> {
    if !allowed_window(window_label) {
        return empty(StatusCode::FORBIDDEN);
    }
    let Some(store) = store else {
        return empty(StatusCode::SERVICE_UNAVAILABLE);
    };
    let Some(target) = parse_target(uri) else {
        return empty(StatusCode::BAD_REQUEST);
    };
    match target {
        AssetTarget::Preview(board_id) => {
            if !is_valid_opaque_id(board_id) {
                return empty(StatusCode::BAD_REQUEST);
            }
            match store.read_preview(board_id, true) {
                Ok(bytes) => ok_response("image/png", bytes),
                Err(_) => empty(StatusCode::NOT_FOUND),
            }
        }
        AssetTarget::Asset(asset_id) => {
            if !is_valid_opaque_id(asset_id) {
                return empty(StatusCode::BAD_REQUEST);
            }
            match store.read_asset(asset_id, true) {
                Ok((mime, bytes)) => asset_response(uri, &mime, bytes),
                Err(_) => empty(StatusCode::NOT_FOUND),
            }
        }
    }
}

// GIF89a sections 15–22. Keep the original palette, transparency and compressed
// pixels without allocating a decoded raster. Block lengths skip embedded markers.
fn first_frame_end(bytes: &[u8]) -> Option<usize> {
    let palette = |packed: u8| {
        if packed & 0x80 == 0 {
            0
        } else {
            6usize << (packed & 7)
        }
    };
    let mut pos = 13 + palette(*bytes.get(10)?);
    loop {
        let marker = *bytes.get(pos)?;
        pos += match marker {
            0x21 => 2,                                      // Extension introducer and label.
            0x2c => 10 + palette(*bytes.get(pos + 9)?) + 1, // Descriptor, local table, LZW code size.
            _ => return None,
        };
        loop {
            let len = *bytes.get(pos)? as usize;
            pos += 1 + len;
            if len == 0 {
                break;
            }
        }
        if marker == 0x2c {
            return Some(pos);
        }
    }
}

pub(in crate::whiteboard) fn asset_response(
    uri: &Uri,
    mime: &str,
    mut bytes: Vec<u8>,
) -> Response<Vec<u8>> {
    if mime == "image/gif"
        && uri
            .query()
            .is_some_and(|q| q.split('&').any(|part| part == "still=1"))
    {
        let Some(end) = first_frame_end(&bytes) else {
            return empty(StatusCode::UNPROCESSABLE_ENTITY);
        };
        bytes.truncate(end);
        bytes.push(0x3b); // GIF trailer.
    }
    ok_response(mime, bytes)
}

pub(in crate::whiteboard) fn ok_response(mime: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::OK)
        // Permit the app's export canvas to read pixels from the custom image scheme.
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "tauri://localhost")
        .header(header::CONTENT_TYPE, safe_mime(mime))
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(body)
        .expect("fixed response headers")
}

pub(in crate::whiteboard) fn empty(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Vec::new())
        .expect("fixed response headers")
}
