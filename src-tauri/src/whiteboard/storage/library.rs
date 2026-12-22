//! Transparently encrypted local Boards library and autosave engine.
//!
//! Security & durability invariants:
//! - Independent of Meetings: uses its own `SecretStore` service (`com.rendis.lazyworker.whiteboard`),
//!   respects `keychain_gate`, never reads/touches Meetings keys or vault files.
//! - Encrypts library index, board documents, media blobs, and previews at rest with XChaCha20-Poly1305.
//! - Opaque hex filenames, `0700` directories, `0600` files, atomic temp+fsync+rename commits.
//! - Never regenerates a key over existing encrypted data and never falls back to plaintext on failure.
//! - Title-only search: never inspects document bodies, notes, or code blocks.
//! - Media blobs are stored once under `assets/<opaque>.enc`, separate from frequent document edits.

use super::crypto::{self, is_valid_opaque_id, random_opaque_id, SecretKey};
use crate::{
    keychain_gate,
    platform::{self, SecretName, SecretStore},
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroizing;

pub const KEY_NAME: SecretName<'static> = SecretName {
    service: "com.rendis.lazyworker.whiteboard",
    account: "library-key",
};

const MAX_GALLERY_BYTES: usize = 16 * 1024 * 1024;
const GALLERY_AAD: &[u8] = b"lw-wb-gallery:v1";
const MAX_ASSET_BYTES: usize = 16 * 1024 * 1024;
const MAX_IMPORT_BYTES: usize = 32 * 1024 * 1024;
const MAX_IMPORT_OBJECTS: usize = 20_000;
const MAX_IMPORT_ASSETS: usize = 256;
const MAX_IMPORT_STROKE_POINTS: usize = 500_000;
const MAX_OBJECT_TEXT_CHARS: usize = 200_000;
const MAX_FOLDER_DEPTH: usize = 5;
const INDEX_AAD: &[u8] = b"lw-wb-index:v1";
const LWBOARD_SCHEMA: &str = "lazy-worker.board.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StorageError {
    KeychainWaiting,
    KeyAccessDenied,
    KeyMissing,
    DecryptFailed,
    IoFailed,
    NotFound,
    InvalidId,
    RevisionConflict,
    InvalidImport,
    AssetTooLarge,
    UnsupportedMedia,
    FolderDepthLimit,
    InvalidFolderMove,
}

impl StorageError {
    pub fn code(self) -> &'static str {
        match self {
            Self::KeychainWaiting => keychain_gate::WAITING,
            Self::KeyAccessDenied => "whiteboardKeyDenied",
            Self::KeyMissing => "whiteboardKeyMissing",
            Self::DecryptFailed => "whiteboardDecryptFailed",
            Self::IoFailed => "whiteboardStorageFailed",
            Self::NotFound => "whiteboardNotFound",
            Self::InvalidId => "whiteboardInvalidId",
            Self::RevisionConflict => "whiteboardRevisionConflict",
            Self::InvalidImport => "whiteboardInvalidImport",
            Self::AssetTooLarge => "whiteboardAssetTooLarge",
            Self::UnsupportedMedia => "whiteboardUnsupportedMedia",
            Self::FolderDepthLimit => "whiteboardFolderDepthLimit",
            Self::InvalidFolderMove => "whiteboardInvalidFolderMove",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum MetaState {
    Initializing,
    Ready,
}

/// Non-sensitive structural marker only — contains zero titles, IDs, or user data.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibraryMeta {
    version: u32,
    state: MetaState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardSummary {
    pub id: String,
    pub title: String,
    pub folder_id: Option<String>,
    pub favorite: bool,
    pub created_at: u64,
    pub updated_at: u64,
    pub last_opened_at: u64,
    pub revision: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryIndex {
    pub version: u32,
    pub folders: Vec<FolderEntry>,
    pub boards: Vec<BoardSummary>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardRecord {
    pub summary: BoardSummary,
    pub document: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySnapshot {
    pub folders: Vec<FolderEntry>,
    pub boards: Vec<BoardSummary>,
    pub recents: Vec<BoardSummary>,
    pub favorites: Vec<BoardSummary>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAsset {
    pub id: String,
    pub uri: String,
    pub mime: String,
    pub bytes_len: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssetEnvelope {
    mime: String,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LwBoardAsset {
    id: String,
    mime: String,
    data_base64: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LwBoardBundle {
    schema: String,
    title: String,
    document: Value,
    #[serde(default)]
    assets: Vec<LwBoardAsset>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DemoBoard {
    format: String,
    version: u32,
    document: Value,
}

fn valid_paper(paper: &Value) -> bool {
    matches!(paper["pattern"].as_str(), Some("dots" | "plain" | "grid"))
        && paper["color"].as_str().is_some_and(|color| {
            color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|c| c.is_ascii_hexdigit())
        })
}

impl DemoBoard {
    // Demo v1 embeds images in the scene. Convert them in memory so the normal
    // import checks and asset remapping run before anything reaches disk.
    fn into_bundle(mut self) -> Result<LwBoardBundle, StorageError> {
        let invalid = StorageError::InvalidImport;
        let doc = &mut self.document;
        let title = doc["name"].as_str().ok_or(invalid)?.to_owned();
        let paper = &doc["paper"];
        let viewport = &doc["viewport"];
        if self.format != "lwboard" || self.version != 1
            || title.trim().is_empty() || title.chars().count() > 120 || title.chars().any(char::is_control)
            || !valid_paper(paper)
            || !check_finite_number(&viewport["x"]) || !check_finite_number(&viewport["y"])
            || !viewport["zoom"].as_f64().is_some_and(|z| (0.00001..=64.0).contains(&z))
        {
            return Err(invalid);
        }
        let objects = doc["objects"].as_array_mut().ok_or(invalid)?;
        if objects.len() > 10_000 {
            return Err(invalid);
        }
        let mut assets = Vec::new();
        for object in objects {
            match object["type"].as_str() {
                Some("equation") => object["type"] = Value::String("text".into()),
                Some("image") => {
                    let (mime, data) = object["src"].as_str()
                        .and_then(|src| src.strip_prefix("data:"))
                        .and_then(|src| src.split_once(";base64,"))
                        .ok_or(invalid)?;
                    if assets.len() >= MAX_IMPORT_ASSETS || data.len() > (8 * 1024 * 1024_usize).div_ceil(3) * 4 {
                        return Err(invalid);
                    }
                    let id = random_opaque_id();
                    assets.push(LwBoardAsset { id: id.clone(), mime: mime.into(), data_base64: data.into() });
                    object["src"] = Value::String(format!("board-asset://{id}"));
                }
                _ => {}
            }
        }
        Ok(LwBoardBundle { schema: LWBOARD_SCHEMA.into(), title, document: self.document, assets })
    }
}

struct UnlockedState {
    key: SecretKey,
    index: LibraryIndex,
}

pub struct BoardStore {
    root: PathBuf,
    secrets: Arc<dyn SecretStore>,
    state: Mutex<Option<UnlockedState>>,
    respect_keychain_gate: bool,
}

impl BoardStore {
    pub fn new(root: PathBuf, secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            root,
            secrets,
            state: Mutex::new(None),
            respect_keychain_gate: true,
        }
    }

    #[cfg(test)]
    pub fn new_ungated(root: PathBuf, secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            root,
            secrets,
            state: Mutex::new(None),
            respect_keychain_gate: false,
        }
    }

    fn meta_path(&self) -> PathBuf {
        self.root.join("library.meta")
    }

    fn index_path(&self) -> PathBuf {
        self.root.join("index.enc")
    }

    fn docs_dir(&self) -> PathBuf {
        self.root.join("docs")
    }

    fn assets_dir(&self) -> PathBuf {
        self.root.join("assets")
    }

    fn previews_dir(&self) -> PathBuf {
        self.root.join("previews")
    }

    fn doc_path(&self, id: &str) -> PathBuf {
        self.docs_dir().join(format!("{id}.enc"))
    }

    fn staged_path(&self, id: &str, revision: u64) -> PathBuf {
        self.docs_dir().join(format!("{id}.{revision}.enc"))
    }

    // The index rename is the commit point. An interrupted promotion leaves the
    // committed revision in staging, while a newer uncommitted stage is ignored.
    fn read_document(&self, key: &SecretKey, board: &BoardSummary) -> Result<Value, StorageError> {
        let sealed = match fs::read(self.staged_path(&board.id, board.revision)) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => fs::read(self.doc_path(&board.id)),
            result => result,
        }
        .map_err(|_| StorageError::DecryptFailed)?;
        let plain = crypto::open(key, &Self::doc_aad(&board.id), &sealed)
            .map_err(|_| StorageError::DecryptFailed)?;
        let mut document: Value = serde_json::from_slice(&plain).map_err(|_| StorageError::DecryptFailed)?;
        let fields = document.as_object_mut().ok_or(StorageError::DecryptFailed)?;
        fields.insert("name".into(), Value::String(board.title.clone()));
        Ok(document)
    }

    fn asset_path(&self, id: &str) -> PathBuf {
        self.assets_dir().join(format!("{id}.enc"))
    }

    fn preview_path(&self, id: &str) -> PathBuf {
        self.previews_dir().join(format!("{id}.enc"))
    }

    fn doc_aad(id: &str) -> Vec<u8> {
        format!("lw-wb-doc:v1:{id}").into_bytes()
    }

    fn asset_aad(id: &str) -> Vec<u8> {
        format!("lw-wb-asset:v1:{id}").into_bytes()
    }

    fn preview_aad(id: &str) -> Vec<u8> {
        format!("lw-wb-preview:v1:{id}").into_bytes()
    }

    fn prepare_dirs(&self) -> Result<(), StorageError> {
        for dir in [&self.root, &self.docs_dir(), &self.assets_dir(), &self.previews_dir()] {
            platform::create_private_dir(dir).map_err(|_| StorageError::IoFailed)?;
        }
        Ok(())
    }

    fn has_any_encrypted_data(&self) -> bool {
        if self.index_path().exists() || self.gallery_path().exists() {
            return true;
        }
        for dir in [self.docs_dir(), self.assets_dir(), self.previews_dir()] {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    if entry.path().extension().and_then(|e| e.to_str()) == Some("enc") {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn read_meta(&self) -> Option<LibraryMeta> {
        let bytes = fs::read(self.meta_path()).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn write_meta(&self, state: MetaState) -> Result<(), StorageError> {
        let bytes = serde_json::to_vec(&LibraryMeta { version: 1, state }).map_err(|_| StorageError::IoFailed)?;
        atomic_write_private(&self.meta_path(), &bytes)
    }

    /// Ensures the library is unlocked and its key is loaded or safely provisioned.
    /// `automatic`: true for background reads that must wait on `keychain_gate`.
    fn ensure_unlocked<'a>(
        &self,
        guard: &'a mut Option<UnlockedState>,
        automatic: bool,
    ) -> Result<&'a mut UnlockedState, StorageError> {
        if guard.is_some() {
            return Ok(guard.as_mut().expect("checked"));
        }
        if automatic && self.respect_keychain_gate && !keychain_gate::is_open() {
            return Err(StorageError::KeychainWaiting);
        }

        let meta = self.read_meta();
        let has_data = self.has_any_encrypted_data();
        let existing_library = matches!(meta.as_ref().map(|m| m.state), Some(MetaState::Ready)) || has_data;

        if existing_library {
            // Reopening existing encrypted data: NEVER generate or replace a key.
            let secret = self
                .secrets
                .get(KEY_NAME)
                .map_err(|_| StorageError::KeyAccessDenied)?;
            let raw = secret.ok_or(StorageError::KeyMissing)?;
            let key = SecretKey::from_slice(&raw).ok_or(StorageError::DecryptFailed)?;
            let sealed = fs::read(self.index_path()).map_err(|_| StorageError::DecryptFailed)?;
            let plain = crypto::open(&key, INDEX_AAD, &sealed).map_err(|_| StorageError::DecryptFailed)?;
            let index: LibraryIndex =
                serde_json::from_slice(&plain).map_err(|_| StorageError::DecryptFailed)?;
            *guard = Some(UnlockedState { key, index });
            return Ok(guard.as_mut().expect("just inserted"));
        }

        // First initialization (or recovery from an interrupted init before any `.enc` file existed).
        self.prepare_dirs()?;
        self.write_meta(MetaState::Initializing)?;

        let existing_key = self
            .secrets
            .get(KEY_NAME)
            .map_err(|_| StorageError::KeyAccessDenied)?;
        let key = match existing_key {
            Some(raw) => SecretKey::from_slice(&raw).ok_or(StorageError::DecryptFailed)?,
            None => {
                let generated = SecretKey::random();
                self.secrets
                    .set(KEY_NAME, generated.bytes())
                    .map_err(|_| StorageError::KeyAccessDenied)?;
                generated
            }
        };

        let index = LibraryIndex {
            version: 1,
            folders: Vec::new(),
            boards: Vec::new(),
        };
        let index_bytes = Zeroizing::new(serde_json::to_vec(&index).map_err(|_| StorageError::IoFailed)?);
        let sealed = crypto::seal(&key, INDEX_AAD, &index_bytes);
        atomic_write_private(&self.index_path(), &sealed)?;
        self.write_meta(MetaState::Ready)?;

        *guard = Some(UnlockedState { key, index });
        Ok(guard.as_mut().expect("just inserted"))
    }

    fn persist_index_value(&self, key: &SecretKey, index: &LibraryIndex) -> Result<(), StorageError> {
        let plain = Zeroizing::new(serde_json::to_vec(index).map_err(|_| StorageError::IoFailed)?);
        let sealed = crypto::seal(key, INDEX_AAD, &plain);
        atomic_write_private(&self.index_path(), &sealed)
    }

    /// Delete only blobs unused by both the board library and the personal gallery.
    fn gc_unreferenced_assets(&self, unlocked: &UnlockedState) {
        let mut live = HashSet::new();
        for board in &unlocked.index.boards {
            let Ok(doc) = self.read_document(&unlocked.key, board) else {
                // Never delete assets when a remaining board is unreadable.
                return;
            };
            collect_asset_ids(&doc, &mut live);
        }
        let Ok(gallery) = self.read_gallery_with_key(&unlocked.key) else {
            return;
        };
        if let Some(json) = gallery {
            let Ok(data) = serde_json::from_str::<Value>(&json) else {
                return;
            };
            for section in ["saved", "recent"] {
                let Some(entries) = data[section].as_array() else {
                    return;
                };
                collect_image_sources(entries, &mut live);
                for entry in entries {
                    collect_asset_ids(entry, &mut live);
                }
            }
        }
        let Ok(entries) = fs::read_dir(self.assets_dir()) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("enc") {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                if is_valid_opaque_id(stem) && !live.contains(stem) {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }

    /// Drops the in-memory key (for example on system lock or clean shutdown) without deleting any files.
    pub fn lock_in_memory(&self) {
        if let Ok(mut guard) = self.state.lock() {
            *guard = None;
        }
    }

    pub fn snapshot(&self, automatic: bool) -> Result<LibrarySnapshot, StorageError> {
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, automatic)?;
        Ok(build_snapshot(&unlocked.index))
    }

    /// Title-only search: matches ONLY board titles (never note/code/object bodies).
    pub fn search_by_title(&self, query: &str, automatic: bool) -> Result<Vec<BoardSummary>, StorageError> {
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, automatic)?;
        let needle = fold_title(query);
        let mut matches: Vec<BoardSummary> = unlocked
            .index
            .boards
            .iter()
            .filter(|b| needle.is_empty() || fold_title(&b.title).contains(&needle))
            .cloned()
            .collect();
        matches.sort_by_key(|b| std::cmp::Reverse(b.updated_at));
        Ok(matches)
    }

    pub fn create_folder(
        &self,
        name: &str,
        color: Option<String>,
        parent_id: Option<String>,
    ) -> Result<FolderEntry, StorageError> {
        let trimmed = name.trim();
        let clean = if trimmed.is_empty() { "New folder" } else { trimmed };
        let clean_color = sanitize_folder_color(color);
        if let Some(ref pid) = parent_id {
            if !is_valid_opaque_id(pid) {
                return Err(StorageError::InvalidId);
            }
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        let resolved_parent = match parent_id {
            Some(pid) => {
                if !unlocked.index.folders.iter().any(|f| f.id == pid) {
                    return Err(StorageError::NotFound);
                }
                let parent_depth = folder_depth(&unlocked.index.folders, &pid);
                if parent_depth >= MAX_FOLDER_DEPTH {
                    return Err(StorageError::FolderDepthLimit);
                }
                Some(pid)
            }
            None => None,
        };
        let now = now_ms();
        let entry = FolderEntry {
            id: random_opaque_id(),
            name: clean.chars().take(120).collect(),
            color: clean_color,
            parent_id: resolved_parent,
            created_at: now,
            updated_at: now,
        };
        let mut next = unlocked.index.clone();
        next.folders.push(entry.clone());
        self.persist_index_value(&unlocked.key, &next)?;
        unlocked.index = next;
        Ok(entry)
    }

    pub fn move_folder(&self, id: &str, parent_id: Option<String>) -> Result<FolderEntry, StorageError> {
        if !is_valid_opaque_id(id) {
            return Err(StorageError::InvalidId);
        }
        if let Some(ref pid) = parent_id {
            if !is_valid_opaque_id(pid) {
                return Err(StorageError::InvalidId);
            }
            if pid == id {
                return Err(StorageError::InvalidFolderMove);
            }
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        if !unlocked.index.folders.iter().any(|f| f.id == id) {
            return Err(StorageError::NotFound);
        }
        if let Some(ref pid) = parent_id {
            if !unlocked.index.folders.iter().any(|f| &f.id == pid) {
                return Err(StorageError::NotFound);
            }
            if is_descendant_folder(&unlocked.index.folders, pid, id) {
                return Err(StorageError::InvalidFolderMove);
            }
            let target_depth = folder_depth(&unlocked.index.folders, pid);
            let sub_height = folder_subtree_height(&unlocked.index.folders, id);
            if target_depth + sub_height > MAX_FOLDER_DEPTH {
                return Err(StorageError::FolderDepthLimit);
            }
        }
        let mut next = unlocked.index.clone();
        let folder = next
            .folders
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or(StorageError::NotFound)?;
        folder.parent_id = parent_id;
        folder.updated_at = now_ms();
        let updated = folder.clone();
        self.persist_index_value(&unlocked.key, &next)?;
        unlocked.index = next;
        Ok(updated)
    }

    pub fn rename_folder(&self, id: &str, name: &str, color: Option<String>) -> Result<FolderEntry, StorageError> {
        if !is_valid_opaque_id(id) {
            return Err(StorageError::InvalidId);
        }
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(StorageError::InvalidImport);
        }
        let clean_color = sanitize_folder_color(color);
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        let mut next = unlocked.index.clone();
        let folder = next
            .folders
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or(StorageError::NotFound)?;
        folder.name = trimmed.chars().take(120).collect();
        if clean_color.is_some() {
            folder.color = clean_color;
        }
        folder.updated_at = now_ms();
        let updated = folder.clone();
        self.persist_index_value(&unlocked.key, &next)?;
        unlocked.index = next;
        Ok(updated)
    }

    /// Deletes a folder and reparents its direct child folders and boards to its parent (or root) so nothing is lost.
    pub fn delete_folder(&self, id: &str) -> Result<LibrarySnapshot, StorageError> {
        if !is_valid_opaque_id(id) {
            return Err(StorageError::InvalidId);
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        let mut next = unlocked.index.clone();
        let parent_of_deleted = next
            .folders
            .iter()
            .find(|f| f.id == id)
            .ok_or(StorageError::NotFound)?
            .parent_id
            .clone();
        next.folders.retain(|f| f.id != id);
        for child in &mut next.folders {
            if child.parent_id.as_deref() == Some(id) {
                child.parent_id = parent_of_deleted.clone();
            }
        }
        for board in &mut next.boards {
            if board.folder_id.as_deref() == Some(id) {
                board.folder_id = parent_of_deleted.clone();
            }
        }
        self.persist_index_value(&unlocked.key, &next)?;
        unlocked.index = next;
        Ok(build_snapshot(&unlocked.index))
    }

    pub fn create_board(&self, title: &str, folder_id: Option<String>, paper: Option<Value>) -> Result<BoardRecord, StorageError> {
        let paper = paper.unwrap_or_else(|| serde_json::json!({ "color": "#f9f8ed", "pattern": "dots" }));
        if !valid_paper(&paper) || paper.as_object().is_none_or(|fields| fields.len() != 2) {
            return Err(StorageError::InvalidImport);
        }
        if let Some(ref fid) = folder_id {
            if !is_valid_opaque_id(fid) {
                return Err(StorageError::InvalidId);
            }
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        let valid_folder = folder_id.filter(|fid| unlocked.index.folders.iter().any(|f| &f.id == fid));
        let now = now_ms();
        let id = random_opaque_id();
        let clean_title: String = {
            let trimmed = title.trim();
            if trimmed.is_empty() { "Untitled" } else { trimmed }
                .chars()
                .take(160)
                .collect()
        };
        let document = serde_json::json!({
            "name": clean_title,
            "objects": [],
            "paper": paper,
            "viewport": { "x": 0, "y": 0, "zoom": 1 },
            "nextCreatedSeq": 1,
        });
        let doc_bytes = Zeroizing::new(serde_json::to_vec(&document).map_err(|_| StorageError::IoFailed)?);
        let sealed = crypto::seal(&unlocked.key, &Self::doc_aad(&id), &doc_bytes);
        atomic_write_private(&self.doc_path(&id), &sealed)?;

        let summary = BoardSummary {
            id: id.clone(),
            title: clean_title,
            folder_id: valid_folder,
            favorite: false,
            created_at: now,
            updated_at: now,
            last_opened_at: now,
            revision: 1,
        };
        let mut next = unlocked.index.clone();
        next.boards.push(summary.clone());
        if let Err(err) = self.persist_index_value(&unlocked.key, &next) {
            let _ = fs::remove_file(self.doc_path(&id));
            return Err(err);
        }
        unlocked.index = next;
        Ok(BoardRecord { summary, document })
    }

    pub fn open_board(&self, id: &str) -> Result<BoardRecord, StorageError> {
        if !is_valid_opaque_id(id) {
            return Err(StorageError::InvalidId);
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        let mut next = unlocked.index.clone();
        let board = next
            .boards
            .iter_mut()
            .find(|b| b.id == id)
            .ok_or(StorageError::NotFound)?;
        let document = self.read_document(&unlocked.key, board)?;
        board.last_opened_at = now_ms();
        let summary = board.clone();
        self.persist_index_value(&unlocked.key, &next)?;
        unlocked.index = next;
        Ok(BoardRecord { summary, document })
    }

    /// Transparent encrypted autosave with monotonic revision tracking and atomic commit.
    pub fn save_board(
        &self,
        id: &str,
        expected_revision: Option<u64>,
        mut document: Value,
    ) -> Result<BoardSummary, StorageError> {
        if !is_valid_opaque_id(id) {
            return Err(StorageError::InvalidId);
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        let pos = unlocked
            .index
            .boards
            .iter()
            .position(|b| b.id == id)
            .ok_or(StorageError::NotFound)?;
        if let Some(expected) = expected_revision {
            if unlocked.index.boards[pos].revision != expected {
                return Err(StorageError::RevisionConflict);
            }
        }
        let mut next = unlocked.index.clone();
        let board = &mut next.boards[pos];
        board.revision = board.revision.checked_add(1).ok_or(StorageError::RevisionConflict)?;
        board.updated_at = now_ms();
        // Renames are metadata operations. An older editor snapshot must not undo one.
        let fields = document.as_object_mut().ok_or(StorageError::InvalidImport)?;
        fields.insert("name".into(), Value::String(board.title.clone()));
        let plain = Zeroizing::new(serde_json::to_vec(&document).map_err(|_| StorageError::IoFailed)?);
        let sealed = crypto::seal(&unlocked.key, &Self::doc_aad(id), &plain);
        let staged = self.staged_path(&board.id, board.revision);
        atomic_write_private(&staged, &sealed)?;
        let summary = board.clone();
        if let Err(err) = self.persist_index_value(&unlocked.key, &next) {
            let _ = fs::remove_file(staged);
            return Err(err);
        }
        let previous = self.staged_path(id, unlocked.index.boards[pos].revision);
        unlocked.index = next;
        let _ = fs::rename(staged, self.doc_path(id));
        let _ = fs::remove_file(previous);
        Ok(summary)
    }

    pub fn update_board_meta(
        &self,
        id: &str,
        title: Option<String>,
        folder_id: Option<Option<String>>,
        favorite: Option<bool>,
    ) -> Result<BoardSummary, StorageError> {
        if !is_valid_opaque_id(id) {
            return Err(StorageError::InvalidId);
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        if let Some(Some(ref fid)) = folder_id {
            if !is_valid_opaque_id(fid) || !unlocked.index.folders.iter().any(|f| &f.id == fid) {
                return Err(StorageError::NotFound);
            }
        }
        let mut next = unlocked.index.clone();
        let board = next
            .boards
            .iter_mut()
            .find(|b| b.id == id)
            .ok_or(StorageError::NotFound)?;
        if let Some(t) = title {
            let clean = t.trim();
            if !clean.is_empty() {
                board.title = clean.chars().take(160).collect();
            }
        }
        if let Some(fid) = folder_id {
            board.folder_id = fid;
        }
        if let Some(fav) = favorite {
            board.favorite = fav;
        }
        board.updated_at = now_ms();
        let summary = board.clone();
        self.persist_index_value(&unlocked.key, &next)?;
        unlocked.index = next;
        Ok(summary)
    }

    pub fn delete_board(&self, id: &str) -> Result<LibrarySnapshot, StorageError> {
        if !is_valid_opaque_id(id) {
            return Err(StorageError::InvalidId);
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        let mut next = unlocked.index.clone();
        let pos = next.boards.iter().position(|b| b.id == id).ok_or(StorageError::NotFound)?;
        let revision = next.boards.remove(pos).revision;
        self.persist_index_value(&unlocked.key, &next)?;
        unlocked.index = next;
        let _ = fs::remove_file(self.staged_path(id, revision));
        let _ = fs::remove_file(self.staged_path(id, revision.saturating_add(1)));
        let _ = fs::remove_file(self.doc_path(id));
        let _ = fs::remove_file(self.preview_path(id));
        self.gc_unreferenced_assets(unlocked);
        Ok(build_snapshot(&unlocked.index))
    }

    /// Stores a validated image/GIF blob encrypted on disk, separate from document revisions.
    pub fn put_asset(&self, bytes: &[u8]) -> Result<StoredAsset, StorageError> {
        if bytes.is_empty() || bytes.len() > MAX_ASSET_BYTES {
            return Err(StorageError::AssetTooLarge);
        }
        let mime = sniff_safe_image_mime(bytes).ok_or(StorageError::UnsupportedMedia)?.to_owned();
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        let id = random_opaque_id();
        let env = AssetEnvelope {
            mime: mime.clone(),
            bytes: bytes.to_vec(),
        };
        let plain = Zeroizing::new(serde_json::to_vec(&env).map_err(|_| StorageError::IoFailed)?);
        let sealed = crypto::seal(&unlocked.key, &Self::asset_aad(&id), &plain);
        atomic_write_private(&self.asset_path(&id), &sealed)?;
        Ok(StoredAsset {
            uri: format!("board-asset://{id}"),
            id,
            mime,
            bytes_len: bytes.len(),
        })
    }

    pub fn read_asset(&self, id: &str, automatic: bool) -> Result<(String, Vec<u8>), StorageError> {
        if !is_valid_opaque_id(id) {
            return Err(StorageError::InvalidId);
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, automatic)?;
        let sealed = fs::read(self.asset_path(id)).map_err(|_| StorageError::NotFound)?;
        let plain = crypto::open(&unlocked.key, &Self::asset_aad(id), &sealed)
            .map_err(|_| StorageError::DecryptFailed)?;
        let env: AssetEnvelope = serde_json::from_slice(&plain).map_err(|_| StorageError::DecryptFailed)?;
        Ok((env.mime, env.bytes))
    }

    fn gallery_path(&self) -> PathBuf {
        self.root.join("gallery.enc")
    }

    pub fn read_gallery(&self) -> Result<Option<String>, StorageError> {
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, true)?;
        self.read_gallery_with_key(&unlocked.key)
    }

    fn read_gallery_with_key(&self, key: &SecretKey) -> Result<Option<String>, StorageError> {
        let file = match fs::File::open(self.gallery_path()) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(StorageError::IoFailed),
        };
        let limit = MAX_GALLERY_BYTES + crypto::SEAL_OVERHEAD;
        let mut sealed = Vec::new();
        file.take(limit as u64 + 1).read_to_end(&mut sealed).map_err(|_| StorageError::IoFailed)?;
        if sealed.len() > limit {
            return Err(StorageError::AssetTooLarge);
        }
        let plain = crypto::open(key, GALLERY_AAD, &sealed).map_err(|_| StorageError::DecryptFailed)?;
        let json = std::str::from_utf8(&plain).map_err(|_| StorageError::DecryptFailed)?;
        Ok(Some(json.to_owned()))
    }

    pub fn write_gallery(&self, json: &str) -> Result<(), StorageError> {
        if json.len() > MAX_GALLERY_BYTES {
            return Err(StorageError::AssetTooLarge);
        }
        // Keep item definitions in the editor. Validate only the envelope without
        // allocating a second copy of every embedded image and stroke.
        #[derive(Deserialize)]
        struct Gallery {
            version: u32,
            #[serde(rename = "saved")]
            _saved: Vec<serde::de::IgnoredAny>,
            #[serde(rename = "recent")]
            _recent: Vec<serde::de::IgnoredAny>,
        }
        let gallery: Gallery = serde_json::from_str(json).map_err(|_| StorageError::InvalidImport)?;
        if gallery.version != 1 || !json.trim_start().starts_with('{') {
            return Err(StorageError::InvalidImport);
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        let sealed = crypto::seal(&unlocked.key, GALLERY_AAD, json.as_bytes());
        atomic_write_private(&self.gallery_path(), &sealed)
    }

    pub fn save_preview(&self, board_id: &str, png_bytes: &[u8]) -> Result<(), StorageError> {
        if !is_valid_opaque_id(board_id) {
            return Err(StorageError::InvalidId);
        }
        if png_bytes.is_empty() || png_bytes.len() > 2 * 1024 * 1024 {
            return Err(StorageError::AssetTooLarge);
        }
        if sniff_safe_image_mime(png_bytes) != Some("image/png") {
            return Err(StorageError::UnsupportedMedia);
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        let sealed = crypto::seal(&unlocked.key, &Self::preview_aad(board_id), png_bytes);
        atomic_write_private(&self.preview_path(board_id), &sealed)
    }

    pub fn read_preview(&self, board_id: &str, automatic: bool) -> Result<Vec<u8>, StorageError> {
        if !is_valid_opaque_id(board_id) {
            return Err(StorageError::InvalidId);
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, automatic)?;
        let sealed = fs::read(self.preview_path(board_id)).map_err(|_| StorageError::NotFound)?;
        let plain = crypto::open(&unlocked.key, &Self::preview_aad(board_id), &sealed)
            .map_err(|_| StorageError::DecryptFailed)?;
        Ok(plain.to_vec())
    }

    /// Exports an explicit **unencrypted** `.lwboard` bundle for deliberate user portability.
    pub fn export_lwboard(&self, id: &str) -> Result<Vec<u8>, StorageError> {
        if !is_valid_opaque_id(id) {
            return Err(StorageError::InvalidId);
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        let summary = unlocked
            .index
            .boards
            .iter()
            .find(|b| b.id == id)
            .cloned()
            .ok_or(StorageError::NotFound)?;
        let document = self.read_document(&unlocked.key, &summary)?;
        let mut referenced = HashSet::new();
        collect_asset_ids(&document, &mut referenced);
        let mut assets = Vec::new();
        for asset_id in referenced {
            let asset_sealed = fs::read(self.asset_path(&asset_id)).map_err(|_| StorageError::DecryptFailed)?;
            let asset_plain = crypto::open(&unlocked.key, &Self::asset_aad(&asset_id), &asset_sealed)
                .map_err(|_| StorageError::DecryptFailed)?;
            let env: AssetEnvelope =
                serde_json::from_slice(&asset_plain).map_err(|_| StorageError::DecryptFailed)?;
            assets.push(LwBoardAsset {
                id: asset_id,
                mime: env.mime,
                data_base64: BASE64.encode(&env.bytes),
            });
        }

        let bundle = LwBoardBundle {
            schema: LWBOARD_SCHEMA.into(),
            title: summary.title,
            document,
            assets,
        };
        serde_json::to_vec_pretty(&bundle).map_err(|_| StorageError::IoFailed)
    }

    /// Validates and imports an explicit `.lwboard` file into encrypted local storage.
    pub fn import_lwboard(&self, bytes: &[u8], folder_id: Option<String>) -> Result<BoardRecord, StorageError> {
        if bytes.is_empty() || bytes.len() > MAX_IMPORT_BYTES {
            return Err(StorageError::InvalidImport);
        }
        let bundle = match serde_json::from_slice::<LwBoardBundle>(bytes) {
            Ok(bundle) => bundle,
            Err(_) => serde_json::from_slice::<DemoBoard>(bytes)
                .map_err(|_| StorageError::InvalidImport)?
                .into_bundle()?,
        };
        if bundle.schema != LWBOARD_SCHEMA {
            return Err(StorageError::InvalidImport);
        }
        let objects = bundle
            .document
            .get("objects")
            .and_then(Value::as_array)
            .ok_or(StorageError::InvalidImport)?;
        if objects.len() > MAX_IMPORT_OBJECTS || bundle.assets.len() > MAX_IMPORT_ASSETS {
            return Err(StorageError::InvalidImport);
        }
        validate_import_objects(objects)?;

        let mut referenced_ids = HashSet::new();
        collect_asset_ids(&bundle.document, &mut referenced_ids);

        // Validate and decode only referenced embedded assets before writing anything.
        let mut seen_asset_ids = HashSet::new();
        let mut total_decoded_bytes: usize = 0;
        let mut decoded_assets = Vec::new();
        for asset in &bundle.assets {
            if !referenced_ids.contains(&asset.id) || !seen_asset_ids.insert(asset.id.clone()) {
                continue;
            }
            let raw = BASE64.decode(&asset.data_base64).map_err(|_| StorageError::InvalidImport)?;
            if raw.is_empty() || raw.len() > MAX_ASSET_BYTES {
                return Err(StorageError::InvalidImport);
            }
            total_decoded_bytes = total_decoded_bytes.saturating_add(raw.len());
            if total_decoded_bytes > MAX_IMPORT_BYTES {
                return Err(StorageError::InvalidImport);
            }
            let mime = sniff_safe_image_mime(&raw).ok_or(StorageError::UnsupportedMedia)?.to_owned();
            if mime != asset.mime {
                return Err(StorageError::InvalidImport);
            }
            decoded_assets.push((asset.id.clone(), mime, raw));
        }

        // Every referenced `board-asset://<id>` must be bundled — never allow referencing local assets from another board.
        if seen_asset_ids.len() != referenced_ids.len() {
            return Err(StorageError::InvalidImport);
        }

        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;

        let mut written_assets: Vec<String> = Vec::new();
        let mut remapped = HashMap::new();
        for (old_id, mime, raw) in decoded_assets {
            let new_id = random_opaque_id();
            let env = AssetEnvelope { mime, bytes: raw };
            let plain = Zeroizing::new(serde_json::to_vec(&env).map_err(|_| StorageError::IoFailed)?);
            let sealed = crypto::seal(&unlocked.key, &Self::asset_aad(&new_id), &plain);
            if let Err(err) = atomic_write_private(&self.asset_path(&new_id), &sealed) {
                for id in &written_assets {
                    let _ = fs::remove_file(self.asset_path(id));
                }
                return Err(err);
            }
            written_assets.push(new_id.clone());
            remapped.insert(old_id, new_id);
        }

        let mut doc = bundle.document;
        if let Err(err) = remap_asset_uris(&mut doc, &remapped) {
            for id in &written_assets {
                let _ = fs::remove_file(self.asset_path(id));
            }
            return Err(err);
        }

        let now = now_ms();
        let id = random_opaque_id();
        let clean_title: String = {
            let t = bundle.title.trim();
            if t.is_empty() { "Imported board" } else { t }.chars().take(160).collect()
        };
        doc["name"] = Value::String(clean_title.clone());
        let plain_doc = Zeroizing::new(serde_json::to_vec(&doc).map_err(|_| StorageError::IoFailed)?);
        let sealed_doc = crypto::seal(&unlocked.key, &Self::doc_aad(&id), &plain_doc);
        if let Err(err) = atomic_write_private(&self.doc_path(&id), &sealed_doc) {
            for aid in &written_assets {
                let _ = fs::remove_file(self.asset_path(aid));
            }
            return Err(err);
        }

        let valid_folder = folder_id.filter(|fid| unlocked.index.folders.iter().any(|f| &f.id == fid));
        let summary = BoardSummary {
            id: id.clone(),
            title: clean_title,
            folder_id: valid_folder,
            favorite: false,
            created_at: now,
            updated_at: now,
            last_opened_at: now,
            revision: 1,
        };
        let mut next = unlocked.index.clone();
        next.boards.push(summary.clone());
        if let Err(err) = self.persist_index_value(&unlocked.key, &next) {
            let _ = fs::remove_file(self.doc_path(&id));
            for aid in &written_assets {
                let _ = fs::remove_file(self.asset_path(aid));
            }
            return Err(err);
        }
        unlocked.index = next;
        Ok(BoardRecord { summary, document: doc })
    }
}

fn build_snapshot(index: &LibraryIndex) -> LibrarySnapshot {
    let mut boards = index.boards.clone();
    boards.sort_by_key(|b| std::cmp::Reverse(b.updated_at));
    let mut recents = index.boards.clone();
    recents.sort_by_key(|b| std::cmp::Reverse(b.last_opened_at));
    recents.truncate(12);
    let favorites = boards.iter().filter(|b| b.favorite).cloned().collect();
    LibrarySnapshot {
        folders: index.folders.clone(),
        boards,
        recents,
        favorites,
    }
}

fn atomic_write_private(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    let parent = path.parent().ok_or(StorageError::IoFailed)?;
    platform::create_private_dir(parent).map_err(|_| StorageError::IoFailed)?;
    let tmp = parent.join(format!(".{}.tmp", random_opaque_id()));
    let mut file = platform::open_private(&tmp, true).map_err(|_| StorageError::IoFailed)?;
    if file.write_all(bytes).is_err() || platform::sync(&file, true).is_err() {
        let _ = fs::remove_file(&tmp);
        return Err(StorageError::IoFailed);
    }
    drop(file);
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
        return Err(StorageError::IoFailed);
    }
    Ok(())
}

pub(in crate::whiteboard) fn sniff_safe_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

fn check_finite_number(val: &Value) -> bool {
    val.as_f64().is_some_and(f64::is_finite)
}

fn validate_import_objects(objects: &[Value]) -> Result<(), StorageError> {
    let mut ids = HashSet::new();
    let mut total_points: usize = 0;
    for obj in objects {
        let map = obj.as_object().ok_or(StorageError::InvalidImport)?;
        let id = map.get("id").and_then(Value::as_str).ok_or(StorageError::InvalidImport)?;
        if id.is_empty() || id.len() > 128 || !ids.insert(id) {
            return Err(StorageError::InvalidImport);
        }
        let kind = map.get("type").and_then(Value::as_str).ok_or(StorageError::InvalidImport)?;
        if !matches!(
            kind,
            "pen" | "pencil" | "highlight" | "tape" | "shape" | "arrow" | "text" | "note" | "image" | "emoji"
        ) {
            return Err(StorageError::InvalidImport);
        }
        for key in ["x", "y", "w", "h", "angle", "size", "width", "opacity", "radius"] {
            if let Some(val) = map.get(key) {
                if !val.is_null() && !check_finite_number(val) {
                    return Err(StorageError::InvalidImport);
                }
            }
        }
        if let Some(value) = map.get("text") {
            let text = value.as_str().ok_or(StorageError::InvalidImport)?;
            if text.chars().count() > MAX_OBJECT_TEXT_CHARS {
                return Err(StorageError::InvalidImport);
            }
        }
        if matches!(kind, "pen" | "pencil" | "highlight" | "tape" | "arrow") {
            if map.get("points").and_then(Value::as_array).is_none_or(Vec::is_empty) {
                return Err(StorageError::InvalidImport);
            }
        } else if !["x", "y", "w", "h"].iter().all(|key| map.get(*key).is_some_and(check_finite_number)) {
            return Err(StorageError::InvalidImport);
        }
        for key in ["points", "rawPoints", "elbowPoints"] {
            let Some(value) = map.get(key) else { continue };
            let points = value.as_array().ok_or(StorageError::InvalidImport)?;
            total_points = total_points.saturating_add(points.len());
            if total_points > MAX_IMPORT_STROKE_POINTS {
                return Err(StorageError::InvalidImport);
            }
            for pt in points {
                let coords = pt.as_array().ok_or(StorageError::InvalidImport)?;
                if coords.len() < 2 || coords.len() > 4 || !coords.iter().all(check_finite_number) {
                    return Err(StorageError::InvalidImport);
                }
            }
        }
        if kind == "image" {
            let src = map.get("src").and_then(Value::as_str).ok_or(StorageError::InvalidImport)?;
            if !src.starts_with("sticker:") && !src.starts_with("board-asset://") {
                return Err(StorageError::InvalidImport);
            }
        }
    }
    Ok(())
}

fn collect_asset_ids(doc: &Value, out: &mut HashSet<String>) {
    if let Some(objects) = doc.get("objects").and_then(Value::as_array) {
        collect_image_sources(objects, out);
    }
}

fn collect_image_sources(objects: &[Value], out: &mut HashSet<String>) {
    for obj in objects {
        if let Some(src) = obj.get("src").and_then(Value::as_str) {
            if let Some(rest) = src.strip_prefix("board-asset://") {
                let id = rest.split('?').next().unwrap_or("");
                if is_valid_opaque_id(id) {
                    out.insert(id.to_owned());
                }
            }
        }
    }
}

fn remap_asset_uris(doc: &mut Value, map: &HashMap<String, String>) -> Result<(), StorageError> {
    if let Some(objects) = doc.get_mut("objects").and_then(Value::as_array_mut) {
        for obj in objects {
            if let Some(src) = obj.get("src").and_then(Value::as_str).map(str::to_owned) {
                if let Some(rest) = src.strip_prefix("board-asset://") {
                    let old_id = rest.split('?').next().unwrap_or("");
                    let new_id = map.get(old_id).ok_or(StorageError::InvalidImport)?;
                    if let Some(map_obj) = obj.as_object_mut() {
                        map_obj.insert("src".into(), Value::String(format!("board-asset://{new_id}")));
                        map_obj.insert("assetId".into(), Value::String(new_id.clone()));
                    }
                } else if !src.starts_with("sticker:") {
                    return Err(StorageError::InvalidImport);
                }
            }
        }
    }
    Ok(())
}

fn fold_title(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

fn sanitize_folder_color(color: Option<String>) -> Option<String> {
    let raw = color?;
    let clean = raw.trim().to_ascii_lowercase();
    matches!(clean.as_str(), "blue" | "green" | "purple" | "teal" | "amber" | "rose").then_some(clean)
}

/// Depth of `id` in the folder tree (root folders have depth 1). Bounded against malformed cycles.
fn folder_depth(folders: &[FolderEntry], id: &str) -> usize {
    let mut depth = 0usize;
    let mut current = Some(id);
    let mut visited = HashSet::new();
    while let Some(cid) = current {
        if !visited.insert(cid) {
            break;
        }
        let Some(entry) = folders.iter().find(|f| f.id == cid) else {
            break;
        };
        depth += 1;
        current = entry.parent_id.as_deref();
    }
    depth
}

/// Height of the subtree rooted at `id` (a leaf folder has height 1).
fn folder_subtree_height(folders: &[FolderEntry], id: &str) -> usize {
    fn visit<'a>(folders: &'a [FolderEntry], id: &'a str, seen: &mut HashSet<&'a str>) -> usize {
        if !seen.insert(id) {
            return 0;
        }
        let max_child = folders
            .iter()
            .filter(|f| f.parent_id.as_deref() == Some(id))
            .map(|child| visit(folders, &child.id, seen))
            .max()
            .unwrap_or(0);
        1 + max_child
    }
    let mut seen = HashSet::new();
    visit(folders, id, &mut seen)
}

/// True when `candidate_id` is inside the subtree rooted at `ancestor_id`.
fn is_descendant_folder(folders: &[FolderEntry], candidate_id: &str, ancestor_id: &str) -> bool {
    let mut current = Some(candidate_id);
    let mut visited = HashSet::new();
    while let Some(cid) = current {
        if !visited.insert(cid) {
            return false;
        }
        let Some(entry) = folders.iter().find(|f| f.id == cid) else {
            return false;
        };
        if entry.parent_id.as_deref() == Some(ancestor_id) {
            return true;
        }
        current = entry.parent_id.as_deref();
    }
    false
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
