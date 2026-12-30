//! Temporary images are scoped to the Screen session, including its undo stacks.
//! No access to the Board library or filesystem.
use super::{
    host::overlay_display_id,
    storage::{
        crypto::random_opaque_id,
        library::{sniff_safe_image_mime, StoredAsset},
        protocol::{asset_response, empty},
    },
};
use std::{collections::HashMap, sync::Mutex};
use tauri::{
    http::{Response, StatusCode, Uri},
    AppHandle, Manager,
};

const MAX_IMAGE: usize = 8 * 1024 * 1024;
const MAX_SESSION: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub struct ScreenAssets(Mutex<HashMap<String, Vec<u8>>>);

impl ScreenAssets {
    pub fn insert(&self, bytes: Vec<u8>) -> Result<StoredAsset, &'static str> {
        let bytes_len = bytes.len();
        if bytes_len > MAX_IMAGE {
            return Err("whiteboardAssetTooLarge");
        }
        let mime = sniff_safe_image_mime(&bytes).ok_or("whiteboardUnsupportedMedia")?;
        let mut images = self.0.lock().map_err(crate::journal::because("workerUnavailable"))?;
        if images.len() >= 1024
            || images.values().map(Vec::len).sum::<usize>() + bytes_len > MAX_SESSION
        {
            return Err("whiteboardScreenFull");
        }
        let id = random_opaque_id();
        images.insert(id.clone(), bytes);
        Ok(StoredAsset {
            uri: format!("board-asset://screen/{id}"),
            id,
            bytes_len,
            mime: mime.into(),
        })
    }

    pub fn respond(&self, label: &str, uri: &Uri) -> Response<Vec<u8>> {
        if overlay_display_id(label).is_none() || uri.host() != Some("screen") {
            return empty(StatusCode::FORBIDDEN);
        }
        let Ok(images) = self.0.lock() else {
            return empty(StatusCode::SERVICE_UNAVAILABLE);
        };
        let Some(bytes) = images.get(uri.path().trim_start_matches('/')) else {
            return empty(StatusCode::NOT_FOUND);
        };
        asset_response(
            uri,
            sniff_safe_image_mime(bytes).unwrap_or_default(),
            bytes.clone(),
        )
    }
}

pub fn clear(app: &AppHandle) {
    app.state::<ScreenAssets>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reduced_motion_keeps_only_the_first_transparent_frame() {
        let gif = include_bytes!("../../../docs/design/whiteboard/demo/fixtures/transparent.gif");
        let images = ScreenAssets::default();
        let asset = images.insert(gif.to_vec()).unwrap();
        let overlay = "whiteboard-overlay-1";
        let still = format!("{}?still=1", asset.uri).parse().unwrap();
        let response = images.respond(overlay, &still);
        // The fixture's second graphic control extension starts at byte 61.
        assert_eq!(response.body(), &[&gif[..61], b";"].concat());
        assert_eq!(
            images.respond(overlay, &asset.uri.parse().unwrap()).body(),
            gif
        );
        let broken = images.insert(gif[..60].to_vec()).unwrap();
        let uri = format!("{}?still=1", broken.uri).parse().unwrap();
        assert_eq!(
            images.respond(overlay, &uri).status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn temporary_gif_is_only_visible_to_overlays_until_finish() {
        let images = ScreenAssets::default();
        let gif = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff!\xf9\x04\x01\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
        let asset = images.insert(gif.to_vec()).unwrap();
        let uri = asset.uri.parse().unwrap();
        for label in [
            "main",
            "whiteboard-board",
            "whiteboard-controls",
            "whiteboard-overlay-../x",
        ] {
            assert_eq!(images.respond(label, &uri).status(), StatusCode::FORBIDDEN);
        }
        let overlay = "whiteboard-overlay-1";
        assert_eq!(images.respond(overlay, &uri).body(), gif);
        assert_eq!(
            images.respond(overlay, &uri).headers()["cache-control"],
            "no-store"
        );
        assert!(images.insert(b"<svg/>".to_vec()).is_err());
        images.0.lock().unwrap().clear();
        assert_eq!(
            images.respond(overlay, &uri).status(),
            StatusCode::NOT_FOUND
        );
    }
}
