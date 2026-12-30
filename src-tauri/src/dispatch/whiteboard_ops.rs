//! Local-only dispatch handlers for Whiteboard host and transparently encrypted library operations.

use super::{json, Request};
use crate::{platform, whiteboard::{self, storage::StorageError}};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};

fn store(app: &AppHandle) -> Result<std::sync::Arc<whiteboard::storage::BoardStore>, &'static str> {
    whiteboard::host::store(app).ok_or_else(crate::journal::missing("workerUnavailable"))
}

fn map_err(err: StorageError) -> &'static str {
    err.code()
}

const MAX_BASE64_ASSET_LEN: usize = 24 * 1024 * 1024;
const MAX_BASE64_IMPORT_LEN: usize = whiteboard::storage::library::MAX_IMPORT_BYTES.div_ceil(3) * 4;
const MAX_BASE64_PREVIEW_LEN: usize = 3 * 1024 * 1024;
const MAX_MARKS_JSON_BYTES: usize = 32 * 1024 * 1024;

fn decode_bounded_base64(input: &str, max_len: usize, err: &'static str) -> Result<Vec<u8>, &'static str> {
    if input.is_empty() || input.len() > max_len {
        return Err(err);
    }
    BASE64.decode(input).map_err(|_| err)
}

pub(super) fn reassign(request: Request, app: &AppHandle, label: &str) -> Result<Value, &'static str> {
    let Request::ReassignWhiteboardDisplay { from_display, to_display, transfer, marks } = request else {
        return Err("badRequest");
    };
    if marks.as_ref().is_some_and(|data| data.is_empty() || data.len() > MAX_MARKS_JSON_BYTES) {
        return Err("badRequest");
    }
    whiteboard::host::reassign_disconnected_display(app, label, from_display, to_display, transfer, marks)?;
    Ok(Value::Null)
}

pub(super) fn run(request: Request, app: &AppHandle) -> Result<Value, &'static str> {
    match request {
        Request::GetWhiteboardState => json(whiteboard::host::snapshot(app)?),
        Request::StartWhiteboardScreen => json(whiteboard::host::start_screen(app)?),
        Request::OpenWhiteboardBoard { floating, board_id } => {
            json(whiteboard::host::open_board(app, floating, board_id)?)
        }
        Request::SwitchWhiteboardSurface { surface } => json(whiteboard::host::switch_surface(app, surface)?),
        Request::ToggleWhiteboardBoardExpanded => json(whiteboard::host::toggle_board_expanded(app)?),
        Request::SetWhiteboardScreenMode { mode } => json(whiteboard::host::set_screen_mode(app, mode)?),
        Request::ToggleWhiteboardContentHidden => json(whiteboard::host::toggle_content_hidden(app)?),
        Request::ToggleWhiteboardToolbarHidden => json(whiteboard::host::toggle_toolbar_hidden(app)?),
        Request::BeginWhiteboardRegion => json(whiteboard::host::begin_region_selection(app)?),
        Request::ConfirmWhiteboardRegion { rect } => json(whiteboard::host::confirm_region(app, rect)?),
        Request::CancelWhiteboardRegion => json(whiteboard::host::cancel_region_selection(app)?),
        Request::SetWhiteboardScopeFull => json(whiteboard::host::set_scope_full(app)?),
        Request::SetWhiteboardStrokeActive { owner } => json(whiteboard::host::set_stroke_active(app, owner)?),
        Request::SetWhiteboardDisplayMarks { display_id, has_marks } => {
            json(whiteboard::host::set_display_marks(app, display_id, has_marks)?)
        }
        Request::FinishWhiteboardScreen => json(whiteboard::host::finish_screen(app)?),
        Request::FinishWhiteboardAll => json(whiteboard::host::finish_all(app)?),
        Request::ReplyWhiteboardQuit { serial, saved } => {
            whiteboard::exit::reply(app, serial, saved);
            Ok(Value::Null)
        }

        Request::ListWhiteboardLibrary { automatic } => {
            json(store(app)?.snapshot(automatic).map_err(map_err)?)
        }
        Request::SearchWhiteboardTitles { query } => {
            json(store(app)?.search_by_title(&query, true).map_err(map_err)?)
        }
        Request::CreateWhiteboardFolder { name, color, parent_id } => {
            json(store(app)?.create_folder(&name, color, parent_id).map_err(map_err)?)
        }
        Request::MoveWhiteboardFolder { id, parent_id } => {
            json(store(app)?.move_folder(&id, parent_id).map_err(map_err)?)
        }
        Request::RenameWhiteboardFolder { id, name, color } => {
            json(store(app)?.rename_folder(&id, &name, color).map_err(map_err)?)
        }
        Request::DeleteWhiteboardFolder { id } => {
            json(store(app)?.delete_folder(&id).map_err(map_err)?)
        }
        Request::CreateWhiteboardBoard { title, folder_id, paper } => {
            json(store(app)?.create_board(&title, folder_id, paper).map_err(map_err)?)
        }
        Request::OpenWhiteboardBoardRecord { id } => {
            json(store(app)?.open_board(&id).map_err(map_err)?)
        }
        Request::SaveWhiteboardBoard { id, expected_revision, document } => {
            json(store(app)?.save_board(&id, expected_revision, document).map_err(map_err)?)
        }
        Request::UpdateWhiteboardBoardMeta { id, title, folder_id, favorite } => {
            let renamed = title.is_some();
            let board = store(app)?.update_board_meta(&id, title, folder_id, favorite).map_err(map_err)?;
            if renamed {
                let _ = app.emit_to(
                    whiteboard::host::LABEL_BOARD,
                    "whiteboard-board-renamed",
                    serde_json::json!({ "id": board.id, "title": board.title }),
                );
                let _ = app.emit_to("main", "whiteboard-library-changed", ());
            }
            json(board)
        }
        Request::DeleteWhiteboardBoard { id } => {
            let next = store(app)?.delete_board(&id).map_err(map_err)?;
            whiteboard::host::clear_active_board_if(app, &id);
            json(next)
        }
        Request::StoreWhiteboardAsset { data_base64 } => {
            let bytes = decode_bounded_base64(&data_base64, MAX_BASE64_ASSET_LEN, StorageError::AssetTooLarge.code())?;
            json(store(app)?.put_asset(&bytes).map_err(map_err)?)
        }
        Request::ImportWhiteboardFile { data_base64, folder_id } => {
            let bytes = decode_bounded_base64(&data_base64, MAX_BASE64_IMPORT_LEN, StorageError::InvalidImport.code())?;
            json(store(app)?.import_lwboard(&bytes, folder_id).map_err(map_err)?)
        }
        Request::StoreWhiteboardScreenAsset { data_base64 } => {
            let bytes = decode_bounded_base64(&data_base64, 11_184_812, StorageError::AssetTooLarge.code())?;
            json(app.state::<whiteboard::screen_assets::ScreenAssets>().insert(bytes)?)
        }
        Request::RecognizeWhiteboardInk { width, height, pixels_base64 } => {
            let pixels = decode_bounded_base64(&pixels_base64, 5_592_408, "badRequest")?;
            json(app.state::<platform::System>().whiteboard_host.recognize_ink(width, height, &pixels)?)
        }
        Request::ShareWhiteboardImage { png_base64 } => {
            let bytes = decode_bounded_base64(&png_base64, MAX_BASE64_ASSET_LEN, "badRequest")?;
            if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR") {
                return Err("badRequest");
            }
            app.state::<platform::System>().whiteboard_host.share_png(app, bytes)?;
            Ok(Value::Null)
        }
        Request::CopyWhiteboardImage { png_base64 } => {
            let bytes = decode_bounded_base64(&png_base64, MAX_BASE64_ASSET_LEN, "badRequest")?;
            app.state::<platform::System>().clipboard.write_image_png(&bytes)?;
            json(serde_json::json!({ "ok": true }))
        }
        Request::CaptureWhiteboardScreen { rect } => {
            let (png, captured_rect) = whiteboard::host::capture_screen_rect(app, rect)?;
            json(serde_json::json!({
                "pngBase64": BASE64.encode(png),
                "rect": captured_rect,
            }))
        }
        Request::SaveWhiteboardPng { png_base64, suggested_name } => {
            let bytes = decode_bounded_base64(&png_base64, MAX_BASE64_ASSET_LEN, "badRequest")?;
            if !bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, b'\n', 0x1a, b'\n']) {
                return Err("badRequest");
            }
            let saved = whiteboard::host::save_bytes_with_dialog(app, &suggested_name, "PNG Image", "png", &bytes)?;
            json(serde_json::json!({ "saved": saved }))
        }
        Request::SaveWhiteboardExportFile { id, suggested_name } => {
            let bytes = store(app)?.export_lwboard(&id).map_err(map_err)?;
            let saved = whiteboard::host::save_bytes_with_dialog(app, &suggested_name, "Lazy Worker Board", "lwboard", &bytes)?;
            json(serde_json::json!({ "saved": saved }))
        }
        Request::RequestWhiteboardScreenCapture { scope } => {
            whiteboard::host::request_screen_capture(app, &scope)?;
            json(serde_json::json!({ "ok": true }))
        }
        Request::RequestWhiteboardScreenAction { action } => {
            whiteboard::host::request_screen_action(app, &action)?;
            json(serde_json::json!({ "ok": true }))
        }
        Request::SetWhiteboardOverlayUi {
            can_undo,
            can_redo,
            narration_active,
            active_tool,
            last_ink,
        } => {
            whiteboard::host::set_overlay_ui_state(
                app,
                can_undo,
                can_redo,
                narration_active,
                active_tool,
                last_ink,
            )?;
            json(serde_json::json!({ "ok": true }))
        }
        Request::ResizeWhiteboardControls { width, height, direction, anchors } => {
            whiteboard::host::resize_controls(app, width, height, direction, anchors)?;
            json(serde_json::json!({ "ok": true }))
        }
        Request::SetWhiteboardCtrlHints { active } => {
            whiteboard::host::set_ctrl_hints(app, active)?;
            json(serde_json::json!({ "ok": true }))
        }
        Request::ReadWhiteboardGallery => json(store(app)?.read_gallery().map_err(map_err)?),
        Request::WriteWhiteboardGallery { json } => {
            store(app)?.write_gallery(&json).map_err(map_err)?;
            Ok(Value::Null)
        }
        Request::SaveWhiteboardPreview { id, png_base64 } => {
            let bytes = decode_bounded_base64(&png_base64, MAX_BASE64_PREVIEW_LEN, StorageError::AssetTooLarge.code())?;
            store(app)?.save_preview(&id, &bytes).map_err(map_err)?;
            json(serde_json::json!({ "ok": true }))
        }
        _ => Err("badRequest"),
    }
}
