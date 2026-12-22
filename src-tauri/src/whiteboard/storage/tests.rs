use super::{
    crypto::{self, is_valid_opaque_id, random_opaque_id, SecretKey},
    library::{BoardStore, StorageError, KEY_NAME},
    protocol,
};
use crate::{
    keychain_gate,
    platform::{self, Code, Secret, SecretName, SecretStore},
};
use serde_json::json;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

struct FakeSecretStore {
    items: Mutex<HashMap<(String, String), Vec<u8>>>,
    reads: Mutex<Vec<(String, String)>>,
    deny_reads: Mutex<bool>,
}

impl FakeSecretStore {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            items: Mutex::new(HashMap::new()),
            reads: Mutex::new(Vec::new()),
            deny_reads: Mutex::new(false),
        })
    }

    fn set_deny(&self, deny: bool) {
        *self.deny_reads.lock().unwrap() = deny;
    }

    fn remove_key(&self) {
        self.items
            .lock()
            .unwrap()
            .remove(&(KEY_NAME.service.into(), KEY_NAME.account.into()));
    }

    fn replace_key(&self, bytes: Vec<u8>) {
        self.items
            .lock()
            .unwrap()
            .insert((KEY_NAME.service.into(), KEY_NAME.account.into()), bytes);
    }

    /// Seals `plain` as the library does, to put a file of another version in place.
    fn seal(&self, aad: &str, plain: &[u8]) -> Vec<u8> {
        let raw = self.get(KEY_NAME).unwrap().unwrap();
        crypto::seal(&SecretKey::from_slice(&raw).unwrap(), aad.as_bytes(), plain)
    }

    fn services_read(&self) -> Vec<String> {
        self.reads.lock().unwrap().iter().map(|(s, _)| s.clone()).collect()
    }
}

impl SecretStore for FakeSecretStore {
    fn get(&self, name: SecretName) -> Result<Option<Secret>, Code> {
        self.reads
            .lock()
            .unwrap()
            .push((name.service.into(), name.account.into()));
        if *self.deny_reads.lock().unwrap() {
            return Err("secretStoreFailed");
        }
        Ok(self
            .items
            .lock()
            .unwrap()
            .get(&(name.service.into(), name.account.into()))
            .cloned()
            .map(Secret::new))
    }

    fn set(&self, name: SecretName, value: &[u8]) -> Result<(), Code> {
        if *self.deny_reads.lock().unwrap() {
            return Err("secretStoreFailed");
        }
        self.items
            .lock()
            .unwrap()
            .insert((name.service.into(), name.account.into()), value.to_vec());
        Ok(())
    }

    fn has(&self, name: SecretName) -> Result<bool, Code> {
        Ok(self
            .items
            .lock()
            .unwrap()
            .contains_key(&(name.service.into(), name.account.into())))
    }

    fn delete(&self, name: SecretName) -> Result<(), Code> {
        self.items
            .lock()
            .unwrap()
            .remove(&(name.service.into(), name.account.into()));
        Ok(())
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = crate::test_support::temp_root().join(format!("lw-wb-stage3-{tag}-{}", random_opaque_id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn minimal_png() -> Vec<u8> {
    vec![
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a,
        0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D', b'R',
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
        0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89,
    ]
}

fn collect_all_bytes(dir: &Path, out: &mut Vec<u8>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_all_bytes(&path, out);
            } else if let Ok(bytes) = fs::read(&path) {
                out.extend_from_slice(&bytes);
            }
        }
    }
}

/// The sweep runs on a thread of its own.
fn wait_gone(path: &Path) {
    let until = std::time::Instant::now() + crate::test_support::WAIT_BOUND;
    while path.exists() {
        assert!(std::time::Instant::now() < until, "{} stays", path.display());
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn autosave_reopen_permissions_zero_plaintext_and_title_only_search() {
    let dir = temp_dir("roundtrip");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());

    let folder = store.create_folder("Arquitectura", Some("purple".into()), None).unwrap();
    let created = store
        .create_board("Roadmap Q4 único", Some(folder.id.clone()), None)
        .unwrap();
    assert!(is_valid_opaque_id(&created.summary.id));
    assert_eq!(created.summary.revision, 1);

    let secret_note = "SECRET_NOTE_MARKER_99182";
    let secret_code = "SECRET_CODE_MARKER_44219";
    let updated_doc = json!({
        "name": "Roadmap Q4 único",
        "objects": [
            {"id": "n1", "createdSeq": 1, "type": "note", "text": secret_note, "x": 10, "y": 20, "w": 200, "h": 150, "angle": 0, "fill": "#ffea83", "size": 18, "textColor": "#272923"},
            {"id": "c1", "createdSeq": 2, "type": "text", "language": "auto", "text": secret_code, "x": 240, "y": 20, "w": 240, "h": 120, "angle": 0, "size": 16, "textColor": "#edf4fa", "fill": "none"}
        ],
        "paper": {"color": "#f9f8ed", "pattern": "dots"},
        "viewport": {"x": -12000, "y": 8500, "zoom": 0.5},
        "nextCreatedSeq": 3
    });
    let saved = store
        .save_board(&created.summary.id, Some(1), updated_doc.clone())
        .unwrap();
    assert_eq!(saved.revision, 2);

    // Revision conflict is rejected cleanly.
    assert_eq!(
        store.save_board(&created.summary.id, Some(1), updated_doc.clone()).unwrap_err(),
        StorageError::RevisionConflict
    );

    // Permissions on macOS/Unix: 0700 dirs, 0600 files.
    assert_eq!(platform::file_mode(&dir).unwrap(), 0o700);
    assert_eq!(platform::file_mode(&dir.join("docs")).unwrap(), 0o700);
    assert_eq!(platform::file_mode(&dir.join("index.enc")).unwrap(), 0o600);
    assert_eq!(
        platform::file_mode(&dir.join("docs").join(format!("{}.enc", created.summary.id))).unwrap(),
        0o600
    );

    // Zero plaintext leakage on disk (neither title, folder name, note text, nor code text).
    let mut raw_disk = Vec::new();
    collect_all_bytes(&dir, &mut raw_disk);
    let raw_str = String::from_utf8_lossy(&raw_disk);
    for marker in ["Roadmap Q4", "Arquitectura", secret_note, secret_code] {
        assert!(!raw_str.contains(marker), "found plaintext marker on disk: {marker}");
    }

    // Reopen in a fresh store process instance without touching Meetings.
    drop(store);
    let reopened_store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let loaded = reopened_store.open_board(&created.summary.id).unwrap();
    assert_eq!(loaded.summary.revision, 2);
    assert_eq!(loaded.document["objects"][0]["text"], secret_note);

    // Title-only search matches title (accent-folded) and NEVER matches note or code bodies.
    assert_eq!(reopened_store.search_by_title("unico", false).unwrap().len(), 1);
    assert!(reopened_store.search_by_title(secret_note, false).unwrap().is_empty());
    assert!(reopened_store.search_by_title(secret_code, false).unwrap().is_empty());

    // Strict Meetings isolation: only the Whiteboard service was ever accessed.
    for svc in secrets.services_read() {
        assert_eq!(svc, KEY_NAME.service);
        assert!(!svc.contains("meetings"));
    }

    // Deleting a folder preserves its boards at root.
    let after_del = reopened_store.delete_folder(&folder.id).unwrap();
    assert!(after_del.folders.is_empty());
    assert_eq!(after_del.boards.len(), 1);
    assert_eq!(after_del.boards[0].folder_id, None);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn denied_missing_wrong_key_and_tampered_ciphertext_never_overwrite_or_fallback_to_plaintext() {
    let dir = temp_dir("key-failures");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let board = store.create_board("Important board", None, None).unwrap();
    let original_index = fs::read(dir.join("index.enc")).unwrap();
    let original_doc = fs::read(dir.join("docs").join(format!("{}.enc", board.summary.id))).unwrap();
    drop(store);

    // 1. Key access denied -> fails cleanly, preserves files, retry succeeds once access returns.
    secrets.set_deny(true);
    let denied = BoardStore::new_ungated(dir.clone(), secrets.clone());
    assert_eq!(denied.snapshot(false).unwrap_err(), StorageError::KeyAccessDenied);
    assert_eq!(fs::read(dir.join("index.enc")).unwrap(), original_index);
    secrets.set_deny(false);
    assert_eq!(denied.snapshot(false).unwrap().boards.len(), 1);
    drop(denied);

    // 2. Copied library / missing key -> returns KeyMissing and NEVER generates a replacement key.
    secrets.remove_key();
    let missing = BoardStore::new_ungated(dir.clone(), secrets.clone());
    assert_eq!(missing.snapshot(false).unwrap_err(), StorageError::KeyMissing);
    assert!(!secrets.has(KEY_NAME).unwrap(), "must never regenerate key over existing data");
    assert_eq!(fs::read(dir.join("index.enc")).unwrap(), original_index);
    assert_eq!(
        fs::read(dir.join("docs").join(format!("{}.enc", board.summary.id))).unwrap(),
        original_doc
    );
    drop(missing);

    // 3. Wrong key -> returns DecryptFailed and preserves existing files.
    secrets.replace_key(vec![0x42; 32]);
    let wrong = BoardStore::new_ungated(dir.clone(), secrets.clone());
    assert_eq!(wrong.snapshot(false).unwrap_err(), StorageError::DecryptFailed);
    assert_eq!(fs::read(dir.join("index.enc")).unwrap(), original_index);
    drop(wrong);

    // 4. Tampered ciphertext, with no intact previous copy -> returns DecryptFailed.
    let dir2 = temp_dir("tampered");
    let secrets2 = FakeSecretStore::new();
    let store2 = BoardStore::new_ungated(dir2.clone(), secrets2.clone());
    let _ = store2.create_board("Untampered", None, None).unwrap();
    drop(store2);
    let mut corrupted = fs::read(dir2.join("index.enc")).unwrap();
    *corrupted.last_mut().unwrap() ^= 0xff;
    fs::write(dir2.join("index.enc"), &corrupted).unwrap();
    fs::write(dir2.join("index.prev.enc"), &corrupted).unwrap();
    let check2 = BoardStore::new_ungated(dir2.clone(), secrets2.clone());
    assert_eq!(check2.snapshot(false).unwrap_err(), StorageError::DecryptFailed);
    assert_eq!(fs::read(dir2.join("index.enc")).unwrap(), corrupted);

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&dir2);
}

#[test]
fn assets_protocol_and_lwboard_import_export_validate_and_round_trip() {
    let dir = temp_dir("assets-lwboard");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());

    // Unsafe SVG payload rejected.
    assert_eq!(
        store.put_asset(b"<svg><script>alert(1)</script></svg>").unwrap_err(),
        StorageError::UnsupportedMedia
    );

    // Valid PNG stored encrypted and served only to main & whiteboard-board via real `board-asset://` URIs.
    let png = minimal_png();
    let asset = store.put_asset(&png).unwrap();
    assert!(asset.uri.starts_with("board-asset://"));
    let asset_uri: tauri::http::Uri = asset.uri.parse().unwrap();
    let ok = protocol::respond(Some(&store), "whiteboard-board", &asset_uri);
    assert_eq!(ok.status(), 200);
    assert_eq!(ok.body(), &png);
    assert_eq!(ok.headers().get("x-content-type-options").unwrap(), "nosniff");
    // Query parameters like `?still=1` are accepted cleanly.
    let still_uri: tauri::http::Uri = format!("{}?still=1", asset.uri).parse().unwrap();
    assert_eq!(protocol::respond(Some(&store), "whiteboard-board", &still_uri).status(), 200);
    // Ephemeral Screen overlays and remote windows are denied access to library assets.
    assert_eq!(protocol::respond(Some(&store), "whiteboard-overlay-display-1", &asset_uri).status(), 403);
    assert_eq!(protocol::respond(Some(&store), "remote-device-1", &asset_uri).status(), 403);
    let bad_uri: tauri::http::Uri = "board-asset://localhost/../index.enc".parse().unwrap();
    assert_eq!(protocol::respond(Some(&store), "whiteboard-board", &bad_uri).status(), 400);

    // Create a board referencing the asset, export unencrypted `.lwboard`, then re-import cleanly.
    let board = store.create_board("Diagrama", None, None).unwrap();
    let doc = json!({
        "name": "Diagrama",
        "objects": [
            {"id": "img1", "createdSeq": 1, "type": "image", "x": 0, "y": 0, "w": 100, "h": 100, "angle": 0, "src": asset.uri, "assetId": asset.id}
        ],
        "paper": {"color": "#ffffff", "pattern": "plain"},
        "viewport": {"x": 0, "y": 0, "zoom": 1},
        "nextCreatedSeq": 2
    });
    store.save_board(&board.summary.id, Some(1), doc).unwrap();
    let exported = store.export_lwboard(&board.summary.id).unwrap();

    // Malformed, foreign-asset-referencing, and unsafe-URL imports are rejected.
    assert_eq!(store.import_lwboard(b"{not-json", None).unwrap_err(), StorageError::InvalidImport);
    assert_eq!(
        store.import_lwboard(br#"{"schema":"wrong","title":"x","document":{"objects":[]}}"#, None).unwrap_err(),
        StorageError::InvalidImport
    );
    let foreign_ref = serde_json::to_vec(&json!({
        "schema": "lazy-worker.board.v1",
        "title": "Evil",
        "document": {
            "objects": [{"id": "i1", "type": "image", "x": 0, "y": 0, "w": 50, "h": 50, "src": asset.uri}]
        },
        "assets": []
    })).unwrap();
    assert_eq!(store.import_lwboard(&foreign_ref, None).unwrap_err(), StorageError::InvalidImport);

    // Valid `.lwboard` re-imports with remapped encrypted asset ID.
    let imported = store.import_lwboard(&exported, None).unwrap();
    assert_eq!(imported.summary.title, "Diagrama");
    let imported_src = imported.document["objects"][0]["src"].as_str().unwrap();
    let imported_asset_id = imported_src.strip_prefix("board-asset://").unwrap();
    assert_ne!(imported_asset_id, asset.id);
    assert_eq!(store.read_asset(imported_asset_id, false).unwrap().1, png);

    // The media of a deleted board goes with the next launch, and what another board uses stays.
    store.delete_board(&board.summary.id).unwrap();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    store.snapshot(false).unwrap();
    wait_gone(&dir.join("assets").join(format!("{}.enc", asset.id)));
    assert!(dir.join("assets").join(format!("{imported_asset_id}.enc")).exists());

    // Encrypted preview round-trip via real `board-asset://preview/<id>` URI.
    store.save_preview(&imported.summary.id, &png).unwrap();
    let preview_uri: tauri::http::Uri = format!("board-asset://preview/{}", imported.summary.id).parse().unwrap();
    let preview_ok = protocol::respond(Some(&store), "main", &preview_uri);
    assert_eq!(preview_ok.status(), 200);
    assert_eq!(preview_ok.body(), &png);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn automatic_open_respects_keychain_gate() {
    let dir = temp_dir("gate");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new(dir.clone(), secrets.clone());
    keychain_gate::close_until_allowed();
    assert_eq!(store.snapshot(true).unwrap_err(), StorageError::KeychainWaiting);
    assert!(secrets.services_read().is_empty(), "must not touch Keychain while gate is closed");
    keychain_gate::allow();
    assert!(store.snapshot(true).is_ok());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn nested_folders_enforce_depth_five_reject_cycles_and_reparent_on_delete() {
    let dir = temp_dir("nested-folders");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets);

    let l1 = store.create_folder("L1", Some("blue".into()), None).unwrap();
    let l2 = store.create_folder("L2", Some("green".into()), Some(l1.id.clone())).unwrap();
    let l3 = store.create_folder("L3", Some("purple".into()), Some(l2.id.clone())).unwrap();
    let l4 = store.create_folder("L4", Some("teal".into()), Some(l3.id.clone())).unwrap();
    let l5 = store.create_folder("L5", Some("amber".into()), Some(l4.id.clone())).unwrap();
    assert_eq!(l5.parent_id.as_deref(), Some(l4.id.as_str()));

    // Depth 6 is rejected cleanly.
    assert_eq!(
        store.create_folder("L6", None, Some(l5.id.clone())).unwrap_err(),
        StorageError::FolderDepthLimit
    );

    // Self-move and cycle moves are rejected.
    assert_eq!(store.move_folder(&l1.id, Some(l1.id.clone())).unwrap_err(), StorageError::InvalidFolderMove);
    assert_eq!(store.move_folder(&l1.id, Some(l3.id.clone())).unwrap_err(), StorageError::InvalidFolderMove);

    // Moving a 2-level subtree under L4 would reach depth 6 -> rejected.
    let s1 = store.create_folder("S1", None, None).unwrap();
    let s2 = store.create_folder("S2", None, Some(s1.id.clone())).unwrap();
    assert_eq!(store.move_folder(&s1.id, Some(l4.id.clone())).unwrap_err(), StorageError::FolderDepthLimit);
    // Moving S1 under L3 reaches depth 5 -> allowed.
    let moved = store.move_folder(&s1.id, Some(l3.id.clone())).unwrap();
    assert_eq!(moved.parent_id.as_deref(), Some(l3.id.as_str()));

    // Board inside L2 + deleting L2 reparents L3 and the board up to L1.
    let board = store.create_board("Nested board", Some(l2.id.clone()), None).unwrap();
    let after = store.delete_folder(&l2.id).unwrap();
    assert_eq!(
        after.folders.iter().find(|f| f.id == l3.id).and_then(|f| f.parent_id.as_deref()),
        Some(l1.id.as_str())
    );
    assert_eq!(
        after.boards.iter().find(|b| b.id == board.summary.id).and_then(|b| b.folder_id.as_deref()),
        Some(l1.id.as_str())
    );
    assert!(after.folders.iter().any(|f| f.id == s2.id));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn metadata_rename_survives_stale_autosave_reopen_and_export() {
    let dir = temp_dir("rename");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let board = store.create_board("Original", None, None).unwrap();
    let id = &board.summary.id;
    store.update_board_meta(id, Some("Renamed".into()), None, None).unwrap();
    assert_eq!(store.open_board(id).unwrap().document["name"], "Renamed");
    assert_eq!(store.save_board(id, Some(1), board.document).unwrap().title, "Renamed");
    drop(store);
    let store = BoardStore::new_ungated(dir.clone(), secrets);
    assert_eq!(store.open_board(id).unwrap().document["name"], "Renamed");
    let exported = store.export_lwboard(id).unwrap();
    assert_eq!(store.import_lwboard(&exported, None).unwrap().document["name"], "Renamed");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn interrupted_save_reopens_only_the_revision_committed_in_the_index() {
    let dir = temp_dir("interrupted");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let board = store.create_board("Plan", None, None).unwrap();
    let id = &board.summary.id;
    let index = dir.join("index.enc");
    let path = dir.join("docs").join(format!("{id}.enc"));
    let staged = dir.join("docs").join(format!("{id}.2.enc"));
    let before_index = fs::read(&index).unwrap();
    let before_doc = fs::read(&path).unwrap();
    let mut edited = board.document.clone();
    edited["viewport"]["x"] = json!(123);
    store.save_board(id, Some(1), edited.clone()).unwrap();
    drop(store);

    // Reconstruct both crash boundaries with actual encrypted files from the two saves.
    let after_index = fs::read(&index).unwrap();
    fs::rename(&path, &staged).unwrap();
    fs::write(&path, before_doc).unwrap();
    fs::write(&index, before_index).unwrap();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let old = store.open_board(id).unwrap();
    assert_eq!(old.summary.revision, 1);
    assert_eq!(old.document, board.document);
    drop(store);

    fs::write(index, after_index).unwrap();
    let store = BoardStore::new_ungated(dir.clone(), secrets);
    let new = store.open_board(id).unwrap();
    assert_eq!(new.summary.revision, 2);
    assert_eq!(new.document, edited);
    store.save_board(id, Some(2), edited).unwrap();
    assert!(!staged.exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn demo_v1_import_preserves_labels_and_moves_inline_media_into_encrypted_assets() {
    let dir = temp_dir("demo");
    let store = BoardStore::new_ungated(dir.clone(), FakeSecretStore::new());
    // The image and viewport come from docs/design/whiteboard/demo/files.test.js.
    let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAObaIXsAAAAASUVORK5CYII=";
    let mut demo = json!({
        "format": "lwboard", "version": 1,
        "document": {
            "name": "Una idea",
            "paper": {"pattern": "dots", "color": "#faf9f5"},
            "viewport": {"x": -20000000, "y": 20, "zoom": 0.00001},
            "objects": [
                {"id": "label", "type": "equation", "text": "x=y", "x": 0, "y": 0, "w": 120, "h": 80},
                {"id": "picture", "type": "image", "x": 10, "y": 10, "w": 10, "h": 10, "src": png}
            ]
        }
    });
    let board = store.import_lwboard(&serde_json::to_vec(&demo).unwrap(), None).unwrap();
    assert_eq!(board.summary.title, "Una idea");
    assert_eq!(board.document["objects"][0]["type"], "text");
    assert_eq!(board.document["objects"][0]["text"], "x=y");
    let source = board.document["objects"][1]["src"].as_str().unwrap();
    assert!(source.starts_with("board-asset://"));
    let bytes = store.export_lwboard(&board.summary.id).unwrap();
    let bundle: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(bundle["assets"][0]["dataBase64"], png.split_once(',').unwrap().1);
    store.import_lwboard(&bytes, None).unwrap();

    for bad in ["https://example.org/pic.png", "data:image/png;base64,AAAA", "data:image/svg+xml;base64,AAAA"] {
        demo["document"]["objects"][1]["src"] = json!(bad);
        assert!(store.import_lwboard(&serde_json::to_vec(&demo).unwrap(), None).is_err());
    }
    assert_eq!(store.snapshot(false).unwrap().boards.len(), 2);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn whiteboard_gallery_is_encrypted_bounded_and_preserved_on_invalid_writes() {
    let dir = temp_dir("gallery");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    assert_eq!(store.read_gallery().unwrap(), None);
    let saved = r#"{"version":1,"saved":[{"label":"GALLERY_PRIVATE_9836"}],"recent":[]}"#;
    store.write_gallery(saved).unwrap();
    let path = dir.join("gallery.enc");
    assert_eq!(platform::file_mode(&path).unwrap(), 0o600);
    let mut encrypted = fs::read(&path).unwrap();
    assert!(!String::from_utf8_lossy(&encrypted).contains("GALLERY_PRIVATE_9836"));
    for bad in ["{", "[1,[],[]]", r#"{"version":2,"saved":[],"recent":[]}"#, r#"{"version":1,"saved":{}}"#] {
        assert_eq!(store.write_gallery(bad), Err(StorageError::InvalidImport));
    }
    let oversized = "é".repeat(8 * 1024 * 1024 + 1);
    assert_eq!(store.write_gallery(&oversized), Err(StorageError::AssetTooLarge));
    assert_eq!(fs::read(&path).unwrap(), encrypted);
    drop(store);
    let reopened = BoardStore::new_ungated(dir.clone(), secrets);
    assert_eq!(reopened.read_gallery().unwrap().as_deref(), Some(saved));
    *encrypted.last_mut().unwrap() ^= 1;
    fs::write(&path, &encrypted).unwrap();
    assert_eq!(reopened.read_gallery(), Err(StorageError::DecryptFailed));
    assert_eq!(fs::read(&path).unwrap(), encrypted);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn whiteboard_gallery_retains_saved_and_recent_images_after_board_deletion() {
    let dir = temp_dir("gallery-media");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let board = store.create_board("Pictures", None, None).unwrap();
    let png = minimal_png();
    let saved = store.put_asset(&png).unwrap();
    let recent = store.put_asset(&png).unwrap();
    let unused = store.put_asset(&png).unwrap();
    let gallery = json!({
        "version": 1,
        "saved": [{"name": "Group", "objects": [{"type": "image", "src": saved.uri}]}],
        "recent": [{"name": "Image", "src": recent.uri}]
    });
    store.write_gallery(&gallery.to_string()).unwrap();
    store.delete_board(&board.summary.id).unwrap();
    let store = BoardStore::new_ungated(dir.clone(), secrets);
    store.snapshot(false).unwrap();
    wait_gone(&dir.join("assets").join(format!("{}.enc", unused.id)));
    assert_eq!(store.read_asset(&saved.id, false).unwrap().1, png);
    assert_eq!(store.read_asset(&recent.id, false).unwrap().1, png);
    assert_eq!(store.read_asset(&unused.id, false), Err(StorageError::NotFound));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn undo_and_a_fresh_paste_keep_their_images_when_another_board_is_deleted() {
    let dir = temp_dir("undo");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let image = |id: &str, src: &str| json!({"id": id, "type": "image", "x": 0, "y": 0, "w": 10, "h": 10, "src": src});
    let a = store.create_board("A", None, None).unwrap();
    let png = minimal_png();
    let first = store.put_asset(&png).unwrap();
    store.save_board(&a.summary.id, Some(1), json!({"objects": [image("one", &first.uri)]})).unwrap();
    drop(store);

    // The next launch sweeps once, at its first unlock.
    let path = |id: &str| dir.join("assets").join(format!("{id}.enc"));
    let orphan = random_opaque_id();
    fs::write(path(&orphan), b"left by an earlier run").unwrap();
    let temporary = dir.join("docs").join(format!(".{}.tmp", random_opaque_id()));
    fs::write(&temporary, b"left by a crash").unwrap();
    let foreign = dir.join(".DS_Store.tmp");
    fs::write(&foreign, b"not ours").unwrap();
    let store = BoardStore::new_ungated(dir.clone(), secrets);
    store.snapshot(false).unwrap();
    wait_gone(&path(&orphan));
    assert!(!temporary.exists());
    assert!(foreign.exists());

    // Sleep or lock drops the key. Unlocking again never sweeps: a paste may still wait for its first save.
    let waiting = store.put_asset(&png).unwrap();
    store.lock_in_memory();
    store.snapshot(false).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert!(path(&waiting.id).exists());

    // The person deletes the image and pastes another. Autosave wrote only the first of the two.
    store.save_board(&a.summary.id, Some(2), json!({"objects": []})).unwrap();
    let pasted = store.put_asset(&png).unwrap();
    let b = store.create_board("B", None, None).unwrap();
    store.delete_board(&b.summary.id).unwrap();
    // A sweep under way gives up after an edit, whatever it was about to remove.
    assert_eq!(store.sweep(&[first.id.clone(), pasted.id.clone()]), None);

    let undone = json!({"objects": [image("one", &first.uri), image("two", &pasted.uri)]});
    store.save_board(&a.summary.id, Some(3), undone).unwrap();
    assert_eq!(store.read_asset(&first.id, false).unwrap().1, png);
    assert_eq!(store.read_asset(&pasted.id, false).unwrap().1, png);
    store.export_lwboard(&a.summary.id).unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_unreadable_board_stops_the_sweep() {
    let dir = temp_dir("sweep-unreadable");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let board = store.create_board("A", None, None).unwrap();
    let asset = store.put_asset(&minimal_png()).unwrap();
    fs::write(dir.join("docs").join(format!("{}.enc", board.summary.id)), b"damaged").unwrap();
    assert_eq!(store.sweep(std::slice::from_ref(&asset.id)), None);
    assert!(store.read_asset(&asset.id, false).is_ok());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn assets_are_raw_bytes_and_the_json_of_development_builds_still_opens() {
    let dir = temp_dir("asset-format");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let mut png = minimal_png();
    png.resize(100_000, 0xfe);
    let asset = store.put_asset(&png).unwrap();
    let path = |id: &str| dir.join("assets").join(format!("{id}.enc"));
    assert!(fs::metadata(path(&asset.id)).unwrap().len() < 100_100);
    assert_eq!(store.read_asset(&asset.id, false).unwrap(), ("image/png".into(), png));

    let id = random_opaque_id();
    let write = |plain: &[u8]| fs::write(path(&id), secrets.seal(&format!("lw-wb-asset:v1:{id}"), plain)).unwrap();
    write(br#"{"mime":"image/gif","bytes":[71,73,70,56,57,97]}"#);
    assert_eq!(store.read_asset(&id, false).unwrap(), ("image/gif".into(), b"GIF89a".to_vec()));
    write(b"LWBA\x02whatever comes next");
    assert_eq!(store.read_asset(&id, false), Err(StorageError::NewerVersion));
    for damaged in [&b"LWBA"[..], b"LWBA\x01", b"LWBA\x01\x09image", b"neither"] {
        write(damaged);
        assert_eq!(store.read_asset(&id, false), Err(StorageError::DecryptFailed));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn files_of_a_newer_version_are_refused_and_left_as_they_are() {
    let dir = temp_dir("newer");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    store.create_board("A", None, None).unwrap();
    let gallery = secrets.seal("lw-wb-gallery:v1", br#"{"version":2,"shelves":[]}"#);
    fs::write(dir.join("gallery.enc"), &gallery).unwrap();
    assert_eq!(store.read_gallery(), Err(StorageError::NewerVersion));
    assert_eq!(fs::read(dir.join("gallery.enc")).unwrap(), gallery);
    drop(store);

    let previous = fs::read(dir.join("index.prev.enc")).unwrap();
    let index = secrets.seal("lw-wb-index:v1", br#"{"version":2,"shelves":[],"boards":"another shape"}"#);
    fs::write(dir.join("index.enc"), &index).unwrap();
    let newer = BoardStore::new_ungated(dir.clone(), secrets.clone());
    assert_eq!(newer.snapshot(false).unwrap_err(), StorageError::NewerVersion);
    assert_eq!(newer.create_board("B", None, None).unwrap_err(), StorageError::NewerVersion);
    assert_eq!(fs::read(dir.join("index.enc")).unwrap(), index);
    assert_eq!(fs::read(dir.join("index.prev.enc")).unwrap(), previous);

    // The marker alone is enough, before the Keychain is asked for anything.
    let meta = br#"{"version":2,"state":"ready"}"#;
    fs::write(dir.join("library.meta"), meta).unwrap();
    let reads = secrets.services_read().len();
    assert_eq!(newer.snapshot(false).unwrap_err(), StorageError::NewerVersion);
    assert_eq!(secrets.services_read().len(), reads);
    assert_eq!(fs::read(dir.join("library.meta")).unwrap(), meta);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_damaged_index_is_set_aside_and_the_library_comes_back() {
    let dir = temp_dir("recovery");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let folder = store.create_folder("Work", None, None).unwrap();
    let kept = store.create_board("Kept", Some(folder.id.clone()), None).unwrap();
    let gone = store.create_board("Gone", None, None).unwrap();
    store.delete_board(&gone.summary.id).unwrap();
    drop(store);
    let damage = || {
        let mut bytes = fs::read(dir.join("index.enc")).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(dir.join("index.enc"), &bytes).unwrap();
        bytes
    };
    let set_aside = || -> Vec<Vec<u8>> {
        fs::read_dir(&dir).unwrap().flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("index.damaged-"))
            .map(|entry| fs::read(entry.path()).unwrap())
            .collect()
    };

    // The previous index still names the deleted board, whose document is gone.
    let damaged = damage();
    let previous = fs::read(dir.join("index.prev.enc")).unwrap();
    let key = secrets.get(KEY_NAME).unwrap().unwrap().to_vec();
    secrets.replace_key(vec![0x42; 32]);
    let wrong = BoardStore::new_ungated(dir.clone(), secrets.clone());
    assert_eq!(wrong.snapshot(false).unwrap_err(), StorageError::DecryptFailed);
    assert_eq!(fs::read(dir.join("index.enc")).unwrap(), damaged, "a wrong key changes nothing");
    assert_eq!(fs::read(dir.join("index.prev.enc")).unwrap(), previous);
    assert!(set_aside().is_empty());
    secrets.replace_key(key);

    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let library = store.snapshot(false).unwrap();
    assert_eq!(library.boards, std::slice::from_ref(&kept.summary));
    assert_eq!(library.folders, [folder]);
    assert_eq!(set_aside(), [damaged]);
    store.open_board(&kept.summary.id).unwrap();

    // The board of the last commit is only in the damaged index. It returns from its document.
    let newest = store.create_board("Newest", None, None).unwrap();
    drop(store);
    std::thread::sleep(std::time::Duration::from_millis(2));
    damage();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    assert_eq!(store.snapshot(false).unwrap().boards.len(), 2);
    let opened = store.open_board(&newest.summary.id).unwrap();
    assert_eq!((opened.summary.title.as_str(), &opened.document), ("Newest", &newest.document));
    store.save_board(&newest.summary.id, Some(opened.summary.revision), opened.document).unwrap();
    assert_eq!(set_aside().len(), 2);
    drop(store);
    assert_eq!(BoardStore::new_ungated(dir.clone(), secrets).snapshot(false).unwrap().boards.len(), 2);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_board_opens_when_its_last_opened_time_cannot_be_written() {
    let dir = temp_dir("read-only");
    let store = BoardStore::new_ungated(dir.clone(), FakeSecretStore::new());
    let board = store.create_board("A", None, None).unwrap();
    // A folder that is not empty takes the place of the index, so no write of it can succeed.
    fs::remove_file(dir.join("index.enc")).unwrap();
    fs::create_dir_all(dir.join("index.enc").join("in the way")).unwrap();
    assert_eq!(store.open_board(&board.summary.id).unwrap().document, board.document);
    assert_eq!(store.save_board(&board.summary.id, Some(1), board.document), Err(StorageError::IoFailed));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_edits_and_renames_count_as_modified() {
    let dir = temp_dir("modified");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let folder = store.create_folder("Work", None, None).unwrap();
    let board = store.create_board("A", None, None).unwrap();
    let id = &board.summary.id;
    let pause = || std::thread::sleep(std::time::Duration::from_millis(3));
    let mut document = board.document;

    pause();
    document["objects"] = json!([{"id": "s", "type": "pen", "points": [[0.123_456_789_101_112, 7.123_456_789_123_457, 0.3]]}]);
    let edited = store.save_board(id, Some(1), document.clone()).unwrap();
    assert!(edited.updated_at > board.summary.updated_at);

    pause();
    document["viewport"] = json!({"x": 40, "y": -3, "zoom": 2});
    document["viewportSize"] = json!([800, 600]);
    let moved = store.save_board(id, Some(2), document.clone()).unwrap();
    assert_eq!((moved.revision, moved.updated_at), (3, edited.updated_at));
    // After a lock or a new launch the comparison is with the document on disk.
    drop(store);
    let store = BoardStore::new_ungated(dir.clone(), secrets);
    document["viewport"] = json!({"x": 41, "y": -3, "zoom": 2});
    assert_eq!(store.save_board(id, Some(3), document.clone()).unwrap().updated_at, edited.updated_at);
    assert_eq!(store.open_board(id).unwrap().document["viewport"]["x"], 41);
    assert_eq!(store.update_board_meta(id, None, None, Some(true)).unwrap().updated_at, edited.updated_at);
    assert_eq!(store.update_board_meta(id, Some("A".into()), Some(Some(folder.id)), None).unwrap().updated_at, edited.updated_at);

    let renamed = store.update_board_meta(id, Some("B".into()), None, None).unwrap();
    assert!(renamed.updated_at > edited.updated_at);
    pause();
    assert_eq!(store.save_board(id, Some(4), document.clone()).unwrap().updated_at, renamed.updated_at);
    document["objects"] = json!([]);
    assert!(store.save_board(id, Some(5), document).unwrap().updated_at > renamed.updated_at);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_board_that_exports_imports_again_and_one_past_the_limits_says_so() {
    let dir = temp_dir("limits");
    let store = BoardStore::new_ungated(dir.clone(), FakeSecretStore::new());
    let board = store.create_board("Big", None, None).unwrap();
    let id = &board.summary.id;
    let objects: Vec<_> = (0..2)
        .map(|at| json!({"id": format!("i{at}"), "type": "image", "x": 0, "y": 0, "w": 9, "h": 9, "src": store.put_asset(&minimal_png()).unwrap().uri}))
        .collect();
    store.save_board(id, None, json!({"objects": objects})).unwrap();
    let mut file = store.export_lwboard(id).unwrap();
    assert!(!file.contains(&b'\n'), "points on a line each made files twice as large");
    // Past the 32 MiB that import took before.
    file.resize(33 * 1024 * 1024, b' ');
    let copy = store.import_lwboard(&file, None).unwrap();
    assert_eq!(copy.document["objects"].as_array().unwrap().len(), 2);

    let many: Vec<_> = (0..100_001).map(|at| json!({"id": at.to_string()})).collect();
    store.save_board(id, None, json!({"objects": many})).unwrap();
    assert_eq!(store.export_lwboard(id), Err(StorageError::BoardTooLarge));
    let text = "a".repeat(33 * 1024 * 1024);
    let huge = json!({"objects": [{"id": "t", "type": "text", "x": 0, "y": 0, "w": 9, "h": 9, "text": text}]});
    assert_eq!(store.save_board(id, None, huge), Err(StorageError::BoardTooLarge));
    assert_eq!(store.open_board(id).unwrap().document["objects"].as_array().unwrap().len(), 100_001);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn new_paper_is_committed_with_the_initial_revision_only() {
    let dir = temp_dir("paper");
    let secrets = FakeSecretStore::new();
    let store = BoardStore::new_ungated(dir.clone(), secrets.clone());
    let paper = serde_json::json!({"pattern":"grid", "color":"#112233"});
    let original = store.create_board("Original", None, Some(paper.clone())).unwrap();
    let default = store.create_board("Default", None, None).unwrap();
    assert_eq!(default.document["paper"]["pattern"], "dots");
    let invalid = serde_json::json!({"pattern":"plain", "color":"red"});
    assert!(store.create_board("Invalid", None, Some(invalid)).is_err());
    drop(store);
    let reopened = BoardStore::new_ungated(dir.clone(), secrets);
    assert_eq!(reopened.snapshot(false).unwrap().boards.len(), 2);
    let loaded = reopened.open_board(&original.summary.id).unwrap();
    assert_eq!(loaded.document["paper"], paper);
    assert_eq!(loaded.summary.revision, 1);
    let _ = fs::remove_dir_all(&dir);
}
