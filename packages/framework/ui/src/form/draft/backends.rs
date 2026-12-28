//! Platform persistence backends for [`super::FormDraftStorage`]: crash-atomic native
//! [`NativeFileFormDraftStorage`] and browser `localStorage` (`wasm32` / `web-dom`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES, DEFAULT_MAX_ITEMS};
use nativeview_engine::StateFile;

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
use super::StringKeyValueDraftBackend;
use super::{
    DraftStorageAtomicity, FORM_DRAFT_SCHEMA_VERSION, FormDraftError, FormDraftStorage,
};

/// Binary table header used by [`NativeFileFormDraftStorage`] to store multiple keyed drafts
/// crash-atomically inside one [`StateFile`].
const FORM_DRAFT_TABLE_MAGIC: &[u8; 23] = b"NV_FORM_DRAFT_TABLE_V01";

/// Browser `window.localStorage` [`FormDraftStorage`] implementation for `wasm32` (`web-dom`).
///
/// Cross-tab notifications in a browser are bridged into [`super::FormDraftSyncHub`] by forwarding
/// `window` `storage` or `BroadcastChannel` events to [`super::FormDraftSyncHub::publish`] and
/// calling [`super::FormController::sync_from_external_draft`].
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub struct BrowserLocalStorageFormDraftStorage {
    storage: web_sys::Storage,
}

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
impl BrowserLocalStorageFormDraftStorage {
    /// Opens `window.localStorage`, returning `None` if unavailable or blocked.
    pub fn open() -> Option<Self> {
        let storage = web_sys::window()?.local_storage().ok()??;
        Some(Self { storage })
    }
}

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
impl StringKeyValueDraftBackend for BrowserLocalStorageFormDraftStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        self.storage.get_item(key).ok().flatten()
    }
    fn set_string(&mut self, key: &str, value: &str) -> Result<(), FormDraftError> {
        self.storage
            .set_item(key, value)
            .map_err(|_| FormDraftError::StorageQuotaExceeded)
    }
    fn remove_string(&mut self, key: &str) {
        let _ = self.storage.remove_item(key);
    }
}

static SHARED_NATIVE_FILES: OnceLock<Mutex<BTreeMap<PathBuf, Weak<Mutex<StateFile>>>>> =
    OnceLock::new();

fn canonicalize_draft_path(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    if let Some(parent) = path.parent()
        && let Some(name) = path.file_name()
        && let Ok(canon_parent) = std::fs::canonicalize(parent)
    {
        return canon_parent.join(name);
    }
    path.to_path_buf()
}

/// Crash-atomic native [`FormDraftStorage`] sharing one synchronized [`StateFile`] handle per
/// canonical path via [`Weak`] registry entries (pruned once all handles drop) so concurrent
/// controllers never clobber sibling tenant keys while closed files reopen cleanly from disk.
#[derive(Clone)]
pub struct NativeFileFormDraftStorage {
    store: Arc<Mutex<StateFile>>,
}

impl NativeFileFormDraftStorage {
    /// Opens or attaches to the shared synchronized [`StateFile`] at `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, FormDraftError> {
        let path_ref = path.as_ref();
        let canonical = canonicalize_draft_path(path_ref);
        let registry = SHARED_NATIVE_FILES.get_or_init(|| Mutex::new(BTreeMap::new()));
        let mut map = registry
            .lock()
            .map_err(|_| FormDraftError::Persistence("draft registry lock poisoned".into()))?;
        map.retain(|_, weak| weak.strong_count() > 0);
        if let Some(existing) = map.get(&canonical).and_then(Weak::upgrade) {
            return Ok(Self { store: existing });
        }
        let sf = StateFile::open(path_ref, FORM_DRAFT_SCHEMA_VERSION)
            .map_err(|e| FormDraftError::Persistence(e.to_string()))?;
        let shared = Arc::new(Mutex::new(sf));
        map.insert(canonical, Arc::downgrade(&shared));
        Ok(Self { store: shared })
    }

    /// Creates an isolated in-memory [`StateFile`]-backed draft store (useful for tests).
    pub fn new_in_memory() -> Result<Self, FormDraftError> {
        Ok(Self {
            store: Arc::new(Mutex::new(StateFile::new_in_memory(
                FORM_DRAFT_SCHEMA_VERSION,
            ))),
        })
    }

    /// Returns the monotonic write generation of the underlying [`StateFile`].
    pub fn generation(&self) -> u64 {
        self.store.lock().map_or(0, |s| s.generation())
    }

    /// Loads the keyed draft table. An unreadable file is an error (never an empty table, which
    /// would make the next write wipe every sibling tenant's draft); a corrupt table body reads
    /// as empty so storage self-heals on the next write.
    fn load_table_locked(sf: &StateFile) -> Result<BTreeMap<String, Vec<u8>>, FormDraftError> {
        match sf.load() {
            Ok(Some(bytes)) => Ok(decode_draft_table(&bytes).unwrap_or_default()),
            Ok(None) => Ok(BTreeMap::new()),
            Err(e) => Err(FormDraftError::Persistence(e.to_string())),
        }
    }

    fn save_table_locked(
        sf: &mut StateFile,
        table: &BTreeMap<String, Vec<u8>>,
    ) -> Result<(), FormDraftError> {
        if table.is_empty() {
            sf.reset()
                .map_err(|e| FormDraftError::Persistence(e.to_string()))?;
            return Ok(());
        }
        let encoded =
            encode_draft_table(table).map_err(|e| FormDraftError::Persistence(e.to_string()))?;
        sf.save(&encoded)
            .map_err(|e| FormDraftError::Persistence(e.to_string()))?;
        Ok(())
    }
}

impl FormDraftStorage for NativeFileFormDraftStorage {
    fn load_draft(&self, key: &str) -> Option<Vec<u8>> {
        let sf = self.store.lock().ok()?;
        Self::load_table_locked(&sf).ok()?.remove(key)
    }

    fn save_draft(&mut self, key: &str, bytes: &[u8]) -> Result<(), FormDraftError> {
        let mut sf = self
            .store
            .lock()
            .map_err(|_| FormDraftError::Persistence("draft file lock poisoned".into()))?;
        let mut table = Self::load_table_locked(&sf)?;
        table.insert(key.to_owned(), bytes.to_vec());
        Self::save_table_locked(&mut sf, &table)
    }

    fn clear_draft(&mut self, key: &str) {
        let Ok(mut sf) = self.store.lock() else {
            return;
        };
        let Ok(mut table) = Self::load_table_locked(&sf) else {
            return;
        };
        if table.remove(key).is_some() {
            let _ = Self::save_table_locked(&mut sf, &table);
        }
    }

    fn atomicity(&self) -> DraftStorageAtomicity {
        DraftStorageAtomicity::Atomic
    }

    fn compare_and_save_draft(
        &mut self,
        key: &str,
        bytes: &[u8],
        should_write: &mut dyn FnMut(Option<&[u8]>) -> bool,
    ) -> Result<bool, FormDraftError> {
        let mut sf = self
            .store
            .lock()
            .map_err(|_| FormDraftError::Persistence("draft file lock poisoned".into()))?;
        let mut table = Self::load_table_locked(&sf)?;
        if !should_write(table.get(key).map(Vec::as_slice)) {
            return Ok(false);
        }
        table.insert(key.to_owned(), bytes.to_vec());
        Self::save_table_locked(&mut sf, &table)?;
        Ok(true)
    }

    fn compare_and_clear_draft(
        &mut self,
        key: &str,
        should_clear: &mut dyn FnMut(Option<&[u8]>) -> bool,
    ) -> bool {
        let Ok(mut sf) = self.store.lock() else {
            return false;
        };
        let Ok(mut table) = Self::load_table_locked(&sf) else {
            return false;
        };
        if !should_clear(table.get(key).map(Vec::as_slice)) {
            return false;
        }
        table.remove(key).is_some() && Self::save_table_locked(&mut sf, &table).is_ok()
    }
}

fn encode_draft_table(table: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, CodecError> {
    let mut w = ByteWriter::with_capacity(64 + table.len() * 64);
    w.write_raw(FORM_DRAFT_TABLE_MAGIC);
    w.write_len_max(table.len(), DEFAULT_MAX_ITEMS)?;
    for (k, blob) in table {
        w.write_str_max(k, DEFAULT_MAX_BYTES)?;
        w.write_bytes_max(blob, DEFAULT_MAX_BYTES)?;
    }
    Ok(w.into_bytes())
}

fn decode_draft_table(bytes: &[u8]) -> Option<BTreeMap<String, Vec<u8>>> {
    let mut r = ByteReader::new(bytes);
    r.expect_magic(FORM_DRAFT_TABLE_MAGIC).ok()?;
    let count = r.read_len(DEFAULT_MAX_ITEMS, 8).ok()?;
    let mut table = BTreeMap::new();
    for _ in 0..count {
        let key = r.read_string(DEFAULT_MAX_BYTES).ok()?;
        let blob = r.read_bytes(DEFAULT_MAX_BYTES).ok()?.to_vec();
        table.insert(key, blob);
    }
    r.finish().ok()?;
    Some(table)
}
