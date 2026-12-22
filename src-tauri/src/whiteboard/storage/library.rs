//! Transparently encrypted local Boards library and autosave engine.
//!
//! Security & durability invariants:
//! - Independent of Meetings: uses its own `SecretStore` service (`com.rendis.lazyworker.whiteboard`),
//!   respects `keychain_gate`, never reads/touches Meetings keys or vault files.
//! - Encrypts library index, board documents, media blobs, and previews at rest with XChaCha20-Poly1305.
//! - Opaque hex filenames, `0700` directories, `0600` files, atomic temp+fsync+rename commits.
//! - Never regenerates a key over existing encrypted data and never falls back to plaintext on failure.
//! - A file that a newer version wrote is refused and left as it is.
//! - The index before the last commit stays in `index.prev.enc`. When `index.enc` is damaged it is set aside, never
//!   overwritten, and the library comes back from that copy and the documents on disk.
//! - Unused media goes once per process, never on delete: an open board can still undo back to it.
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
    hash::{DefaultHasher, Hash, Hasher},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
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
/// A `.lwboard` file, on import and on export (`readBoardFile` in `src/whiteboard/engine/media.ts` has the same limit).
pub const MAX_IMPORT_BYTES: usize = 128 * 1024 * 1024;
/// The document of one board, without its media.
const MAX_DOCUMENT_BYTES: usize = 32 * 1024 * 1024;
const MAX_IMPORT_OBJECTS: usize = 100_000;
const MAX_IMPORT_ASSETS: usize = 1024;
const MAX_IMPORT_STROKE_POINTS: usize = 2_000_000;
const MAX_OBJECT_TEXT_CHARS: usize = 1_000_000;
const MAX_FOLDER_DEPTH: usize = 5;
const INDEX_AAD: &[u8] = b"lw-wb-index:v1";
/// The version of `library.meta`, the index and the gallery that this build reads and writes.
const VERSION: u32 = 1;
const LWBOARD_SCHEMA: &str = "lazy-worker.board.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StorageError {
    KeychainWaiting,
    KeyAccessDenied,
    KeyMissing,
    DecryptFailed,
    NewerVersion,
    BoardTooLarge,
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
            Self::NewerVersion => "whiteboardNewerVersion",
            Self::BoardTooLarge => "whiteboardBoardTooLarge",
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

/// The only part read before the rest, so a newer layout is told apart from a damaged file.
#[derive(Deserialize)]
struct Versioned {
    version: u32,
}

/// An asset inside its seal: `ASSET_MAGIC`, the format version, the length of the MIME type, the MIME type, the bytes.
const ASSET_MAGIC: &[u8] = b"LWBA";
const ASSET_VERSION: u8 = 1;

fn encode_asset(mime: &str, bytes: &[u8]) -> Zeroizing<Vec<u8>> {
    let mut out = Zeroizing::new(Vec::with_capacity(ASSET_MAGIC.len() + 2 + mime.len() + bytes.len()));
    out.extend_from_slice(ASSET_MAGIC);
    out.extend_from_slice(&[ASSET_VERSION, mime.len() as u8]);
    out.extend_from_slice(mime.as_bytes());
    out.extend_from_slice(bytes);
    out
}

fn decode_asset(plain: &[u8]) -> Result<(String, Vec<u8>), StorageError> {
    let Some(rest) = plain.strip_prefix(ASSET_MAGIC) else {
        // Development builds before the first release stored a JSON object with the bytes as numbers.
        #[derive(Deserialize)]
        struct Legacy {
            mime: String,
            bytes: Vec<u8>,
        }
        let old: Legacy = serde_json::from_slice(plain).map_err(|_| StorageError::DecryptFailed)?;
        return Ok((old.mime, old.bytes));
    };
    let (&version, rest) = rest.split_first().ok_or(StorageError::DecryptFailed)?;
    if version > ASSET_VERSION {
        return Err(StorageError::NewerVersion);
    }
    let (&length, rest) = rest.split_first().ok_or(StorageError::DecryptFailed)?;
    let (mime, bytes) = rest.split_at_checked(length as usize).ok_or(StorageError::DecryptFailed)?;
    let mime = std::str::from_utf8(mime).map_err(|_| StorageError::DecryptFailed)?;
    Ok((mime.to_owned(), bytes.to_vec()))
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
    /// The board saved last and the fingerprint of what it holds, so a change of view alone is not an edit.
    content: Option<(String, u64)>,
}

/// Clones share one library: the sweep runs on a clone in its own thread.
#[derive(Clone)]
pub struct BoardStore {
    root: PathBuf,
    secrets: Arc<dyn SecretStore>,
    state: Arc<Mutex<Option<UnlockedState>>>,
    /// Set by the first unlock of this process. A later one, after sleep or lock, finds boards that can still undo.
    swept: Arc<AtomicBool>,
    /// Set by any write that can drop a reference to an asset, which ends a sweep under way.
    edited: Arc<AtomicBool>,
    respect_keychain_gate: bool,
}

impl BoardStore {
    pub fn new(root: PathBuf, secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            root,
            secrets,
            state: Arc::default(),
            swept: Arc::default(),
            edited: Arc::default(),
            respect_keychain_gate: true,
        }
    }

    #[cfg(test)]
    pub fn new_ungated(root: PathBuf, secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            root,
            secrets,
            state: Arc::default(),
            swept: Arc::default(),
            edited: Arc::default(),
            respect_keychain_gate: false,
        }
    }

    fn meta_path(&self) -> PathBuf {
        self.root.join("library.meta")
    }

    fn index_path(&self) -> PathBuf {
        self.root.join("index.enc")
    }

    fn previous_index_path(&self) -> PathBuf {
        self.root.join("index.prev.enc")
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
        let mut document = Self::open_document(key, &board.id, &sealed)?;
        let fields = document.as_object_mut().ok_or(StorageError::DecryptFailed)?;
        fields.insert("name".into(), Value::String(board.title.clone()));
        Ok(document)
    }

    fn open_document(key: &SecretKey, id: &str, sealed: &[u8]) -> Result<Value, StorageError> {
        let plain = crypto::open(key, &Self::doc_aad(id), sealed).map_err(|_| StorageError::DecryptFailed)?;
        serde_json::from_slice(&plain).map_err(|_| StorageError::DecryptFailed)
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
        if [self.index_path(), self.previous_index_path(), self.gallery_path()].iter().any(|path| path.exists()) {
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
        let bytes = serde_json::to_vec(&LibraryMeta { version: VERSION, state }).map_err(|_| StorageError::IoFailed)?;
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
        if meta.as_ref().is_some_and(|meta| meta.version > VERSION) {
            return Err(StorageError::NewerVersion);
        }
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
            let index = match self.read_index(&key, &self.index_path()) {
                Ok(index) => {
                    if !self.swept.swap(true, Ordering::SeqCst) {
                        self.start_sweep();
                    }
                    index
                }
                Err(StorageError::DecryptFailed) => {
                    let index = self.recover_index(&key)?;
                    // No sweep in this process: a board whose document did not open is not in the index any more.
                    self.swept.store(true, Ordering::SeqCst);
                    index
                }
                Err(err) => return Err(err),
            };
            *guard = Some(UnlockedState { key, index, content: None });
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
            version: VERSION,
            folders: Vec::new(),
            boards: Vec::new(),
        };
        self.persist_index_value(&key, &index)?;
        self.write_meta(MetaState::Ready)?;
        self.swept.store(true, Ordering::SeqCst);

        *guard = Some(UnlockedState { key, index, content: None });
        Ok(guard.as_mut().expect("just inserted"))
    }

    fn persist_index_value(&self, key: &SecretKey, index: &LibraryIndex) -> Result<(), StorageError> {
        let plain = Zeroizing::new(serde_json::to_vec(index).map_err(|_| StorageError::IoFailed)?);
        let sealed = crypto::seal(key, INDEX_AAD, &plain);
        // The index in place becomes the previous copy. A link, because the rename below gives the new one another file.
        let link = self.root.join(format!(".{}.tmp", random_opaque_id()));
        if fs::hard_link(self.index_path(), &link).is_ok() && fs::rename(&link, self.previous_index_path()).is_err() {
            let _ = fs::remove_file(&link);
        }
        atomic_write_private(&self.index_path(), &sealed)
    }

    /// `DecryptFailed` means damaged or missing. A file that the system would not read is not damaged.
    fn read_index(&self, key: &SecretKey, path: &Path) -> Result<LibraryIndex, StorageError> {
        let sealed = fs::read(path).map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => StorageError::DecryptFailed,
            _ => StorageError::IoFailed,
        })?;
        let plain = crypto::open(key, INDEX_AAD, &sealed).map_err(|_| StorageError::DecryptFailed)?;
        let found: Versioned = serde_json::from_slice(&plain).map_err(|_| StorageError::DecryptFailed)?;
        if found.version > VERSION {
            return Err(StorageError::NewerVersion);
        }
        serde_json::from_slice(&plain).map_err(|_| StorageError::DecryptFailed)
    }

    /// Brings the library back from the previous index, which one commit can separate from the documents: a board
    /// created in that commit returns from its document, and one deleted in it has no document and stays deleted.
    /// A wrong key opens neither index, so it changes nothing on disk.
    fn recover_index(&self, key: &SecretKey) -> Result<LibraryIndex, StorageError> {
        let mut index = self.read_index(key, &self.previous_index_path())?;
        index.boards.retain(|board| {
            self.doc_path(&board.id).exists() || self.staged_path(&board.id, board.revision).exists()
        });
        for entry in fs::read_dir(self.docs_dir()).map_err(|_| StorageError::IoFailed)?.flatten() {
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".enc")) else { continue };
            if !is_valid_opaque_id(id) || index.boards.iter().any(|board| board.id == id) {
                continue;
            }
            let Some(document) = fs::read(entry.path()).ok().and_then(|sealed| Self::open_document(key, id, &sealed).ok()) else {
                continue;
            };
            let now = now_ms();
            index.boards.push(BoardSummary {
                id: id.to_owned(),
                title: document["name"].as_str().unwrap_or("Untitled").to_owned(),
                folder_id: None,
                favorite: false,
                created_at: now,
                updated_at: now,
                last_opened_at: now,
                revision: 1,
            });
        }
        if self.index_path().exists() {
            fs::rename(self.index_path(), self.root.join(format!("index.damaged-{}.enc", now_ms())))
                .map_err(|_| StorageError::IoFailed)?;
        }
        self.persist_index_value(key, &index)?;
        eprintln!("Lazy Worker: the Boards index was damaged. It was set aside and the library came back from the previous copy.");
        Ok(index)
    }

    /// Lists what the sweep may remove, while the caller holds the library: assets stored later are not on the list. The
    /// rest runs on a thread of its own. Temporary files are of a process that ended, so they go at once.
    fn start_sweep(&self) {
        let mut assets = Vec::new();
        for dir in [self.root.clone(), self.docs_dir(), self.assets_dir(), self.previews_dir()] {
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue };
                let temporary = name.strip_prefix('.').and_then(|name| name.strip_suffix(".tmp"));
                if temporary.is_some_and(is_valid_opaque_id) {
                    let _ = fs::remove_file(entry.path());
                } else if let Some(id) = name.strip_suffix(".enc").filter(|id| dir == self.assets_dir() && is_valid_opaque_id(id)) {
                    assets.push(id.to_owned());
                }
            }
        }
        if !assets.is_empty() {
            let store = self.clone();
            let _ = std::thread::Builder::new().name("whiteboard-sweep".into()).spawn(move || store.sweep(&assets));
        }
    }

    /// Removes the assets that no board and no gallery entry uses. It takes the library for one document at a time, and
    /// gives up, until the next launch, when an edit, a lock or an unreadable file leaves any doubt.
    pub(super) fn sweep(&self, assets: &[String]) -> Option<()> {
        let mut live = HashSet::new();
        let boards = self.state.lock().ok()?.as_ref()?.index.boards.clone();
        for board in &boards {
            let guard = self.state.lock().ok()?;
            let unlocked = guard.as_ref().filter(|_| !self.edited.load(Ordering::SeqCst))?;
            collect_asset_ids(&self.read_document(&unlocked.key, board).ok()?, &mut live);
        }
        let guard = self.state.lock().ok()?;
        let unlocked = guard.as_ref().filter(|_| !self.edited.load(Ordering::SeqCst))?;
        if let Some(json) = self.read_gallery_with_key(&unlocked.key).ok()? {
            let data: Value = serde_json::from_str(&json).ok()?;
            for section in ["saved", "recent"] {
                let entries = data[section].as_array()?;
                collect_image_sources(entries, &mut live);
                for entry in entries {
                    collect_asset_ids(entry, &mut live);
                }
            }
        }
        for id in assets.iter().filter(|id| !live.contains(*id)) {
            let _ = fs::remove_file(self.asset_path(id));
        }
        Some(())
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
        // When the board was opened is not worth refusing to show it, for example on a full disk.
        let _ = self.persist_index_value(&unlocked.key, &next);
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
        // Renames are metadata operations. An older editor snapshot must not undo one.
        let fields = document.as_object_mut().ok_or(StorageError::InvalidImport)?;
        fields.insert("name".into(), Value::String(board.title.clone()));
        let plain = Zeroizing::new(serde_json::to_vec(&document).map_err(|_| StorageError::IoFailed)?);
        if plain.len() > MAX_DOCUMENT_BYTES {
            return Err(StorageError::BoardTooLarge);
        }
        // Looking around a board saves its view, which is not an edit of it.
        let content = content_fingerprint(&document);
        let before = match &unlocked.content {
            Some((saved, before)) if saved == id => Some(*before),
            _ => self.read_document(&unlocked.key, board).ok().map(|before| content_fingerprint(&before)),
        };
        if before != Some(content) {
            board.updated_at = now_ms();
        }
        board.revision = board.revision.checked_add(1).ok_or(StorageError::RevisionConflict)?;
        self.edited.store(true, Ordering::SeqCst);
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
        unlocked.content = Some((id.to_owned(), content));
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
            let clean: String = clean.chars().take(160).collect();
            if !clean.is_empty() && clean != board.title {
                board.title = clean;
                board.updated_at = now_ms();
            }
        }
        if let Some(fid) = folder_id {
            board.folder_id = fid;
        }
        if let Some(fav) = favorite {
            board.favorite = fav;
        }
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
        self.edited.store(true, Ordering::SeqCst);
        self.persist_index_value(&unlocked.key, &next)?;
        unlocked.index = next;
        let _ = fs::remove_file(self.staged_path(id, revision));
        let _ = fs::remove_file(self.staged_path(id, revision.saturating_add(1)));
        let _ = fs::remove_file(self.doc_path(id));
        let _ = fs::remove_file(self.preview_path(id));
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
        let sealed = crypto::seal(&unlocked.key, &Self::asset_aad(&id), &encode_asset(&mime, bytes));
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
        self.read_asset_with_key(&unlocked.key, id)
    }

    fn read_asset_with_key(&self, key: &SecretKey, id: &str) -> Result<(String, Vec<u8>), StorageError> {
        let sealed = fs::read(self.asset_path(id)).map_err(|_| StorageError::NotFound)?;
        let plain = crypto::open(key, &Self::asset_aad(id), &sealed).map_err(|_| StorageError::DecryptFailed)?;
        decode_asset(&plain)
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
        let found: Versioned = serde_json::from_str(json).map_err(|_| StorageError::DecryptFailed)?;
        if found.version > VERSION {
            return Err(StorageError::NewerVersion);
        }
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
        if gallery.version != VERSION || !json.trim_start().starts_with('{') {
            return Err(StorageError::InvalidImport);
        }
        let mut guard = self.state.lock().map_err(|_| StorageError::IoFailed)?;
        let unlocked = self.ensure_unlocked(&mut guard, false)?;
        self.edited.store(true, Ordering::SeqCst);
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
        if !within_import_limits(&document, referenced.len()) {
            return Err(StorageError::BoardTooLarge);
        }
        let mut assets = Vec::new();
        let mut media_bytes = 0;
        for asset_id in referenced {
            let (mime, bytes) = self.read_asset_with_key(&unlocked.key, &asset_id).map_err(|err| match err {
                StorageError::NotFound => StorageError::DecryptFailed,
                err => err,
            })?;
            let data_base64 = BASE64.encode(&bytes);
            media_bytes += data_base64.len();
            if media_bytes > MAX_IMPORT_BYTES {
                return Err(StorageError::BoardTooLarge);
            }
            assets.push(LwBoardAsset { id: asset_id, mime, data_base64 });
        }

        let bundle = LwBoardBundle {
            schema: LWBOARD_SCHEMA.into(),
            title: summary.title,
            document,
            assets,
        };
        let bytes = serde_json::to_vec(&bundle).map_err(|_| StorageError::IoFailed)?;
        if bytes.len() > MAX_IMPORT_BYTES {
            return Err(StorageError::BoardTooLarge);
        }
        Ok(bytes)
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
        if !within_import_limits(&bundle.document, bundle.assets.len()) {
            return Err(StorageError::InvalidImport);
        }
        validate_import_objects(objects)?;

        let mut referenced_ids = HashSet::new();
        collect_asset_ids(&bundle.document, &mut referenced_ids);

        // Validate and decode only referenced embedded assets before writing anything.
        let mut seen_asset_ids = HashSet::new();
        let mut decoded_assets = Vec::new();
        for asset in &bundle.assets {
            if !referenced_ids.contains(&asset.id) || !seen_asset_ids.insert(asset.id.clone()) {
                continue;
            }
            let raw = BASE64.decode(&asset.data_base64).map_err(|_| StorageError::InvalidImport)?;
            if raw.is_empty() || raw.len() > MAX_ASSET_BYTES {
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
            let sealed = crypto::seal(&unlocked.key, &Self::asset_aad(&new_id), &encode_asset(&mime, &raw));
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
        let written = if plain_doc.len() > MAX_DOCUMENT_BYTES {
            // It would open and then refuse every save.
            Err(StorageError::InvalidImport)
        } else {
            atomic_write_private(&self.doc_path(&id), &crypto::seal(&unlocked.key, &Self::doc_aad(&id), &plain_doc))
        };
        if let Err(err) = written {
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

const POINT_FIELDS: [&str; 3] = ["points", "rawPoints", "elbowPoints"];

/// Import refuses a board past these counts, so export says so instead of writing a file that cannot come back.
fn within_import_limits(document: &Value, assets: usize) -> bool {
    let objects = document["objects"].as_array().map_or(&[][..], Vec::as_slice);
    let points: usize = objects
        .iter()
        .flat_map(|object| POINT_FIELDS.map(|key| object[key].as_array().map_or(0, Vec::len)))
        .sum();
    assets <= MAX_IMPORT_ASSETS
        && objects.len() <= MAX_IMPORT_OBJECTS
        && points <= MAX_IMPORT_STROKE_POINTS
        && objects.iter().filter_map(|object| object["text"].as_str()).all(|text| text.chars().count() <= MAX_OBJECT_TEXT_CHARS)
}

/// What a board holds, apart from where the person looks at it and its name, which the index owns. Numbers count as
/// `f32`: reading one back from disk can move its last digit.
fn content_fingerprint(document: &Value) -> u64 {
    fn add(value: &Value, top: bool, hasher: &mut DefaultHasher) {
        match value {
            Value::Object(fields) => {
                if !top {
                    fields.len().hash(hasher);
                }
                for (key, value) in fields {
                    if !(top && matches!(key.as_str(), "name" | "viewport" | "viewportSize")) {
                        key.hash(hasher);
                        add(value, false, hasher);
                    }
                }
            }
            Value::Array(items) => {
                items.len().hash(hasher);
                items.iter().for_each(|item| add(item, false, hasher));
            }
            Value::Number(number) => (number.as_f64().unwrap_or_default() as f32).to_bits().hash(hasher),
            Value::String(text) => text.hash(hasher),
            Value::Bool(on) => on.hash(hasher),
            Value::Null => 0u8.hash(hasher),
        }
    }
    let mut hasher = DefaultHasher::new();
    add(document, true, &mut hasher);
    hasher.finish()
}

fn validate_import_objects(objects: &[Value]) -> Result<(), StorageError> {
    let mut ids = HashSet::new();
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
            value.as_str().ok_or(StorageError::InvalidImport)?;
        }
        if matches!(kind, "pen" | "pencil" | "highlight" | "tape" | "arrow") {
            if map.get("points").and_then(Value::as_array).is_none_or(Vec::is_empty) {
                return Err(StorageError::InvalidImport);
            }
        } else if !["x", "y", "w", "h"].iter().all(|key| map.get(*key).is_some_and(check_finite_number)) {
            return Err(StorageError::InvalidImport);
        }
        for key in POINT_FIELDS {
            let Some(value) = map.get(key) else { continue };
            let points = value.as_array().ok_or(StorageError::InvalidImport)?;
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
