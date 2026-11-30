//! The pictures of a meeting reach the page through a scheme of their own, `meeting-picture://localhost/<meeting>/<picture>`,
//! and never as a file or a `data:` address. The bytes are read from the vault (sealed on disk) when the page asks, held
//! in memory for the answer, and sent with `Cache-Control: no-store`, so the web view keeps no copy of them.
//!
//! Only the main window may ask. The floating window, a window that controls another device, and any page that is not ours
//! get a refusal: pictures are content of the person at this device.

use crate::meetings::{model, vault::Vault};
use tauri::http::{header, Response, StatusCode};

pub const SCHEME: &str = "meeting-picture";
/// The only window that shows pictures.
const MAY_ASK: &str = "main";

fn answer(status: StatusCode, body: Vec<u8>, kind: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, kind)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(body)
        .expect("a response with fixed headers")
}

fn refuse(status: StatusCode) -> Response<Vec<u8>> {
    answer(status, Vec::new(), "text/plain")
}

/// The answer for one request of the page. `window` is the label of the window that asked, `path` the path of the address.
pub fn respond(vault: &Vault, window: &str, path: &str) -> Response<Vec<u8>> {
    if window != MAY_ASK {
        return refuse(StatusCode::FORBIDDEN);
    }
    let mut parts = path.trim_start_matches('/').split('/');
    let (Some(meeting), Some(picture), None) = (parts.next(), parts.next(), parts.next()) else { return refuse(StatusCode::BAD_REQUEST) };
    let Ok(picture) = picture.parse::<u64>() else { return refuse(StatusCode::BAD_REQUEST) };
    if !model::valid_id(meeting) {
        return refuse(StatusCode::BAD_REQUEST);
    }
    match vault.picture(meeting, picture) {
        Ok((info, bytes)) => answer(StatusCode::OK, bytes.to_vec(), &info.mime),
        // A locked vault, a deleted meeting, a picture that is gone: the same refusal, so nothing is said about what exists.
        Err(_) => refuse(StatusCode::NOT_FOUND),
    }
}
