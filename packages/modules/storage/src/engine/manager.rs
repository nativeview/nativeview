//! Named WAL namespace manager ([`KvStoreManager`]) and atomic on-disk compaction helpers.

use std::collections::BTreeMap;

#[cfg(not(target_arch = "wasm32"))]
use std::fs::OpenOptions;
#[cfg(unix)]
use std::fs::File;
#[cfg(not(target_arch = "wasm32"))]
use std::io::{BufWriter, Write};
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

#[cfg(not(target_arch = "wasm32"))]
use crate::wal::{stream_compacted_entries, STORAGE_WAL_FILE_EXT};
use crate::{validate_namespace, StorageError, StorageOpenInfo};

use super::KvStore;

/// Manages named storage WAL namespaces either in-memory or under a root directory on disk.
pub struct KvStoreManager {
    #[cfg(not(target_arch = "wasm32"))]
    root_dir: Option<PathBuf>,
    stores: BTreeMap<String, KvStore>,
}

impl KvStoreManager {
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            root_dir: None,
            stores: BTreeMap::new(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn with_root_dir(root_dir: impl Into<PathBuf>) -> Self {
        Self {
            root_dir: Some(root_dir.into()),
            stores: BTreeMap::new(),
        }
    }

    pub fn open(&mut self, namespace: &str) -> Result<StorageOpenInfo, StorageError> {
        validate_namespace(namespace)?;
        if let Some(store) = self.stores.get(namespace) {
            return Ok(store.open_info());
        }
        let store = self.create_store(namespace)?;
        let info = store.open_info();
        self.stores.insert(namespace.to_owned(), store);
        Ok(info)
    }

    pub fn get_or_open(&mut self, namespace: &str) -> Result<&mut KvStore, StorageError> {
        validate_namespace(namespace)?;
        if !self.stores.contains_key(namespace) {
            self.open(namespace)?;
        }
        self.stores
            .get_mut(namespace)
            .ok_or_else(|| StorageError::Internal("missing storage namespace".into()))
    }

    fn create_store(&self, namespace: &str) -> Result<KvStore, StorageError> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(root) = &self.root_dir {
            let path = root.join(format!("{namespace}.{STORAGE_WAL_FILE_EXT}"));
            return KvStore::open(path);
        }
        let _ = namespace;
        Ok(KvStore::in_memory())
    }

    #[cfg(feature = "devtools")]
    pub(crate) fn stores_map(&self) -> &BTreeMap<String, KvStore> {
        &self.stores
    }

    #[cfg(feature = "devtools")]
    pub(crate) fn stores_map_mut(&mut self) -> &mut BTreeMap<String, KvStore> {
        &mut self.stores
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn write_compacted_temp(
    tmp_path: &Path,
    entries: &BTreeMap<Vec<u8>, Vec<u8>>,
) -> Result<(u64, u64), StorageError> {
    let tmp = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(tmp_path)?;
    let mut buffered = BufWriter::new(tmp);
    let pair = stream_compacted_entries(entries, &mut buffered)?;
    buffered.flush()?;
    let tmp = buffered.into_inner().map_err(|e| e.into_error())?;
    tmp.sync_all()?;
    Ok(pair)
}

#[cfg(unix)]
pub(super) fn sync_parent_dir(path: &Path) -> std::io::Result<()> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    File::open(parent)?.sync_all()
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn temp_compact_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".compact.tmp");
    PathBuf::from(os)
}
