//! Direct-First `StorageHybrid` engine (`impl = "rust"`) with atomic WAL `commit_batch`
//! coalescing and zero-copy `get_ref` reply streaming.

use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use nativeview_abi::codec::{ByteSink, DEFAULT_MAX_BYTES};
use nativeview_abi::{
    set_current_batch_op, BatchError, BatchReplyWriter, NvModStatus,
    NV_DIRECT_BATCH_NO_OP_INDEX,
};

use crate::engine::KvStoreManager;
use crate::spec::{
    StorageBatchIter, StorageBatchOpRef, StorageHybrid, NV_MOD_STORAGE_METHOD_DELETE,
    NV_MOD_STORAGE_METHOD_GET,
};
use crate::{
    validate_key, validate_namespace, validate_value, StorageError, StorageWriteOp, MAX_BATCH_OPS,
};

/// Maps [`StorageError`] onto the direct-FFI [`NvModStatus`] wire code.
#[must_use]
#[inline]
pub fn storage_error_to_status(err: &StorageError) -> NvModStatus {
    match err {
        StorageError::InvalidArg(_) => NvModStatus::InvalidArg,
        StorageError::Io(_) | StorageError::QuotaExceeded(_) => NvModStatus::IoError,
        StorageError::Unavailable(_) => NvModStatus::Unsupported,
        StorageError::Corrupt(_) => NvModStatus::Codec,
        StorageError::Internal(_) => NvModStatus::InternalError,
    }
}

/// Stateful Direct-First `StorageHybrid` engine backed by [`KvStoreManager`].
///
/// Single-op calls execute directly; `execute_batch` coalesces every contiguous run of `put` /
/// `delete` operations targeting the same namespace into a single atomic WAL `KvStore::commit_batch`
/// frame (1 WAL frame + 1 `sync_data()` fsync), and serves `get` via zero-copy `KvStore::get_ref`
/// straight into `BatchReplyWriter`.
pub struct DirectStorageEngine {
    manager: KvStoreManager,
}

impl Default for DirectStorageEngine {
    fn default() -> Self {
        Self::in_memory()
    }
}

impl DirectStorageEngine {
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            manager: KvStoreManager::in_memory(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn with_root_dir(root_dir: impl Into<PathBuf>) -> Self {
        Self {
            manager: KvStoreManager::with_root_dir(root_dir),
        }
    }

    /// Configures Apple iCloud / iTunes backup exclusion (`NSURLIsExcludedFromBackupKey`) for
    /// on-disk WAL files managed by this engine (default `false`).
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn with_exclude_from_backup(mut self, exclude: bool) -> Self {
        self.manager = self.manager.with_exclude_from_backup(exclude);
        self
    }

    /// Returns whether this engine excludes its on-disk WAL files from Apple backups.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub const fn exclude_from_backup(&self) -> bool {
        self.manager.exclude_from_backup()
    }

    #[must_use]
    pub fn manager(&self) -> &KvStoreManager {
        &self.manager
    }

    pub fn manager_mut(&mut self) -> &mut KvStoreManager {
        &mut self.manager
    }
}

#[derive(Default)]
struct PendingWriteRun<'a> {
    active: Option<(&'a str, u32)>,
    ops: Vec<StorageWriteOp>,
    /// O(1) pending key visibility index borrowing keys directly from `cmds` (zero extra key
    /// allocations); `true` = staged `Put`, `false` = staged `Delete`. Cleared on flush to reuse
    /// capacity across multiple write runs in one batch.
    key_state: HashMap<&'a [u8], bool>,
}

impl<'a> PendingWriteRun<'a> {
    #[inline]
    fn needs_flush(&self, namespace: &str) -> bool {
        self.active
            .is_some_and(|(ns, _)| ns != namespace || self.ops.len() >= MAX_BATCH_OPS)
    }

    #[inline]
    fn stage_put(&mut self, namespace: &'a str, op_idx: u32, key: &'a [u8], value: &[u8]) {
        self.active.get_or_insert((namespace, op_idx));
        self.key_state.insert(key, true);
        self.ops.push(StorageWriteOp::Put {
            key: key.to_vec(),
            value: value.to_vec(),
        });
    }

    #[inline]
    fn stage_delete(&mut self, namespace: &'a str, op_idx: u32, key: &'a [u8]) {
        self.active.get_or_insert((namespace, op_idx));
        self.key_state.insert(key, false);
        self.ops.push(StorageWriteOp::Delete { key: key.to_vec() });
    }
}

impl DirectStorageEngine {
    fn flush_write_run(
        &mut self,
        pending: &mut PendingWriteRun<'_>,
    ) -> Result<(), BatchError<NvModStatus>> {
        let Some((namespace, first_op_idx)) = pending.active.take() else {
            return Ok(());
        };
        if pending.ops.is_empty() {
            pending.key_state.clear();
            return Ok(());
        }
        let res = self
            .manager
            .get_or_open(namespace)
            .and_then(|store| store.commit_batch(&pending.ops))
            .map_err(|e| BatchError::op(first_op_idx, storage_error_to_status(&e)));
        pending.ops.clear();
        pending.key_state.clear();
        res
    }

    fn key_exists_with_pending(
        &mut self,
        namespace: &str,
        key: &[u8],
        pending: &PendingWriteRun<'_>,
        op_idx: u32,
    ) -> Result<bool, BatchError<NvModStatus>> {
        if let Some((ns, _)) = pending.active
            && ns == namespace
            && let Some(&exists) = pending.key_state.get(key)
        {
            return Ok(exists);
        }
        let store = self
            .manager
            .get_or_open(namespace)
            .map_err(|e| BatchError::op(op_idx, storage_error_to_status(&e)))?;
        Ok(store
            .get_ref(key)
            .map_err(|e| BatchError::op(op_idx, storage_error_to_status(&e)))?
            .is_some())
    }
}

impl StorageHybrid for DirectStorageEngine {
    fn get(&mut self, namespace: &str, key: &[u8]) -> Result<Option<Vec<u8>>, NvModStatus> {
        let store = self
            .manager
            .get_or_open(namespace)
            .map_err(|e| storage_error_to_status(&e))?;
        store.get(key).map_err(|e| storage_error_to_status(&e))
    }

    fn put(&mut self, namespace: &str, key: &[u8], value: &[u8]) -> Result<(), NvModStatus> {
        let store = self
            .manager
            .get_or_open(namespace)
            .map_err(|e| storage_error_to_status(&e))?;
        store
            .put(key, value)
            .map_err(|e| storage_error_to_status(&e))
    }

    fn delete(&mut self, namespace: &str, key: &[u8]) -> Result<bool, NvModStatus> {
        let store = self
            .manager
            .get_or_open(namespace)
            .map_err(|e| storage_error_to_status(&e))?;
        store.delete(key).map_err(|e| storage_error_to_status(&e))
    }

    fn execute_batch(
        &mut self,
        cmds: &[u8],
        on_replies: &mut dyn FnMut(&[u8]),
    ) -> Result<(), BatchError<NvModStatus>> {
        let mut iter = StorageBatchIter::parse(cmds).map_err(BatchError::protocol)?;
        if iter.remaining_ops() == 0 {
            iter.finish().map_err(BatchError::protocol)?;
            on_replies(&[]);
            return Ok(());
        }

        let mut stack = [0u8; 512];
        let mut rw = BatchReplyWriter::new(&mut stack);
        let mut pending = PendingWriteRun::default();

        for item in &mut iter {
            let (op_idx, op) = match item {
                Ok(v) => v,
                Err((idx, st)) => {
                    set_current_batch_op(NV_DIRECT_BATCH_NO_OP_INDEX);
                    return Err(BatchError::protocol_at(idx, st));
                }
            };
            set_current_batch_op(op_idx);
            match op {
                StorageBatchOpRef::Get { namespace, key } => {
                    // Flush any buffered writes first so reads observe exact sequential consistency.
                    self.flush_write_run(&mut pending)?;
                    let store = self
                        .manager
                        .get_or_open(namespace)
                        .map_err(|e| BatchError::op(op_idx, storage_error_to_status(&e)))?;
                    let val = store
                        .get_ref(key)
                        .map_err(|e| BatchError::op(op_idx, storage_error_to_status(&e)))?;
                    rw.write_reply(NV_MOD_STORAGE_METHOD_GET as u16, |w| match val {
                        Some(bytes) => {
                            ByteSink::put_bool(w, true)?;
                            ByteSink::put_bytes_max(w, bytes, DEFAULT_MAX_BYTES)
                        }
                        None => ByteSink::put_bool(w, false),
                    })
                    .map_err(|_| BatchError::protocol_at(op_idx, NvModStatus::Codec))?;
                }
                StorageBatchOpRef::Put {
                    namespace,
                    key,
                    value,
                } => {
                    validate_namespace(namespace)
                        .map_err(|e| BatchError::op(op_idx, storage_error_to_status(&e)))?;
                    validate_key(key)
                        .map_err(|e| BatchError::op(op_idx, storage_error_to_status(&e)))?;
                    validate_value(value)
                        .map_err(|e| BatchError::op(op_idx, storage_error_to_status(&e)))?;
                    if pending.needs_flush(namespace) {
                        self.flush_write_run(&mut pending)?;
                    }
                    pending.stage_put(namespace, op_idx, key, value);
                }
                StorageBatchOpRef::Delete { namespace, key } => {
                    validate_namespace(namespace)
                        .map_err(|e| BatchError::op(op_idx, storage_error_to_status(&e)))?;
                    validate_key(key)
                        .map_err(|e| BatchError::op(op_idx, storage_error_to_status(&e)))?;
                    if pending.needs_flush(namespace) {
                        self.flush_write_run(&mut pending)?;
                    }
                    let existed =
                        self.key_exists_with_pending(namespace, key, &pending, op_idx)?;
                    if existed {
                        pending.stage_delete(namespace, op_idx, key);
                    }
                    rw.write_reply(NV_MOD_STORAGE_METHOD_DELETE as u16, |w| {
                        ByteSink::put_bool(w, existed)
                    })
                    .map_err(|_| BatchError::protocol_at(op_idx, NvModStatus::Codec))?;
                }
            }
        }
        set_current_batch_op(NV_DIRECT_BATCH_NO_OP_INDEX);
        iter.finish().map_err(BatchError::protocol)?;
        self.flush_write_run(&mut pending)?;
        let bytes = rw
            .finish()
            .map_err(|_| BatchError::protocol(NvModStatus::Codec))?;
        on_replies(bytes);
        Ok(())
    }
}
