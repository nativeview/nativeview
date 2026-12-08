//! Minimal Direct-FFI `cdylib` exposing `nv_mod_storage_*` for `packages/modules/storage/example/cxx`.

use nativeview_abi::{BatchError, NvModStatus};
use nativeview_storage::{DirectStorageEngine, StorageHybrid};

/// Storage instance exported via `export_storage_direct!`.
///
/// Reads `NV_STORAGE_DATA_DIR` at creation time to back namespaces with on-disk crash-safe WAL
/// files, falling back to an in-memory store when the variable is unset or empty.
pub struct ShowcaseStorage(DirectStorageEngine);

impl Default for ShowcaseStorage {
    fn default() -> Self {
        let engine = match std::env::var_os("NV_STORAGE_DATA_DIR") {
            Some(dir) if !dir.is_empty() => DirectStorageEngine::with_root_dir(dir),
            _ => DirectStorageEngine::in_memory(),
        };
        Self(engine)
    }
}

impl StorageHybrid for ShowcaseStorage {
    fn get(&mut self, namespace: &str, key: &[u8]) -> Result<Option<Vec<u8>>, NvModStatus> {
        self.0.get(namespace, key)
    }

    fn put(&mut self, namespace: &str, key: &[u8], value: &[u8]) -> Result<(), NvModStatus> {
        self.0.put(namespace, key, value)
    }

    fn delete(&mut self, namespace: &str, key: &[u8]) -> Result<bool, NvModStatus> {
        self.0.delete(namespace, key)
    }

    fn execute_batch(
        &mut self,
        cmds: &[u8],
        on_replies: &mut dyn FnMut(&[u8]),
    ) -> Result<(), BatchError<NvModStatus>> {
        self.0.execute_batch(cmds, on_replies)
    }
}

nativeview_storage::export_storage_direct!(ShowcaseStorage);
