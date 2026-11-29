//! Direct-First `StorageHybrid` engine (`impl = "rust"`) with atomic WAL `commit_batch`
//! coalescing and zero-copy `get_ref` reply streaming.

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use nve_abi::codec::{ByteSink, DEFAULT_MAX_BYTES};
use nve_abi::{
    set_current_batch_op, BatchError, BatchReplyWriter, NveModStatus,
    NVE_DIRECT_BATCH_NO_OP_INDEX,
};

use crate::engine::KvStoreManager;
use crate::generated::{
    StorageBatchIter, StorageBatchOpRef, StorageHybrid, NVE_MOD_STORAGE_METHOD_DELETE,
    NVE_MOD_STORAGE_METHOD_GET,
};
use crate::{
    validate_key, validate_namespace, validate_value, StorageError, StorageWriteOp, MAX_BATCH_OPS,
};

/// Maps [`StorageError`] onto the direct-FFI [`NveModStatus`] wire code.
#[must_use]
#[inline]
pub fn storage_error_to_status(err: &StorageError) -> NveModStatus {
    match err {
        StorageError::InvalidArg(_) => NveModStatus::InvalidArg,
        StorageError::Io(_) => NveModStatus::IoError,
        StorageError::Corrupt(_) => NveModStatus::Codec,
        StorageError::Internal(_) => NveModStatus::InternalError,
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

    #[must_use]
    pub fn manager(&self) -> &KvStoreManager {
        &self.manager
    }

    pub fn manager_mut(&mut self) -> &mut KvStoreManager {
        &mut self.manager
    }
}

struct PendingWriteRun<'a> {
    namespace: &'a str,
    first_op_idx: u32,
    ops: Vec<StorageWriteOp>,
}

impl DirectStorageEngine {
    fn flush_write_run(
        &mut self,
        run: &mut Option<PendingWriteRun<'_>>,
    ) -> Result<(), BatchError<NveModStatus>> {
        let Some(pending) = run.take() else {
            return Ok(());
        };
        if pending.ops.is_empty() {
            return Ok(());
        }
        let store = self
            .manager
            .get_or_open(pending.namespace)
            .map_err(|e| BatchError::op(pending.first_op_idx, storage_error_to_status(&e)))?;
        store
            .commit_batch(&pending.ops)
            .map_err(|e| BatchError::op(pending.first_op_idx, storage_error_to_status(&e)))
    }

    fn key_exists_with_pending(
        &mut self,
        namespace: &str,
        key: &[u8],
        pending: Option<&PendingWriteRun<'_>>,
        op_idx: u32,
    ) -> Result<bool, BatchError<NveModStatus>> {
        if let Some(run) = pending
            && run.namespace == namespace
        {
            for op in run.ops.iter().rev() {
                match op {
                    StorageWriteOp::Put { key: k, .. } if k.as_slice() == key => return Ok(true),
                    StorageWriteOp::Delete { key: k } if k.as_slice() == key => return Ok(false),
                    _ => {}
                }
            }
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
    fn get(&mut self, namespace: &str, key: &[u8]) -> Result<Option<Vec<u8>>, NveModStatus> {
        let store = self
            .manager
            .get_or_open(namespace)
            .map_err(|e| storage_error_to_status(&e))?;
        store.get(key).map_err(|e| storage_error_to_status(&e))
    }

    fn put(&mut self, namespace: &str, key: &[u8], value: &[u8]) -> Result<(), NveModStatus> {
        let store = self
            .manager
            .get_or_open(namespace)
            .map_err(|e| storage_error_to_status(&e))?;
        store
            .put(key, value)
            .map_err(|e| storage_error_to_status(&e))
    }

    fn delete(&mut self, namespace: &str, key: &[u8]) -> Result<bool, NveModStatus> {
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
    ) -> Result<(), BatchError<NveModStatus>> {
        let mut iter = StorageBatchIter::parse(cmds).map_err(BatchError::protocol)?;
        if iter.remaining_ops() == 0 {
            iter.finish().map_err(BatchError::protocol)?;
            on_replies(&[]);
            return Ok(());
        }

        let mut stack = [0u8; 512];
        let mut rw = BatchReplyWriter::new(&mut stack);
        let mut pending: Option<PendingWriteRun<'_>> = None;

        for item in &mut iter {
            let (op_idx, op) = match item {
                Ok(v) => v,
                Err((idx, st)) => {
                    set_current_batch_op(NVE_DIRECT_BATCH_NO_OP_INDEX);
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
                    rw.write_reply(NVE_MOD_STORAGE_METHOD_GET as u16, |w| match val {
                        Some(bytes) => {
                            ByteSink::put_bool(w, true)?;
                            ByteSink::put_bytes_max(w, bytes, DEFAULT_MAX_BYTES)
                        }
                        None => ByteSink::put_bool(w, false),
                    })
                    .map_err(|_| BatchError::protocol_at(op_idx, NveModStatus::Codec))?;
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
                    let must_flush = pending
                        .as_ref()
                        .is_some_and(|r| r.namespace != namespace || r.ops.len() >= MAX_BATCH_OPS);
                    if must_flush {
                        self.flush_write_run(&mut pending)?;
                    }
                    let run = pending.get_or_insert_with(|| PendingWriteRun {
                        namespace,
                        first_op_idx: op_idx,
                        ops: Vec::new(),
                    });
                    run.ops.push(StorageWriteOp::Put {
                        key: key.to_vec(),
                        value: value.to_vec(),
                    });
                }
                StorageBatchOpRef::Delete { namespace, key } => {
                    validate_namespace(namespace)
                        .map_err(|e| BatchError::op(op_idx, storage_error_to_status(&e)))?;
                    validate_key(key)
                        .map_err(|e| BatchError::op(op_idx, storage_error_to_status(&e)))?;
                    let must_flush = pending
                        .as_ref()
                        .is_some_and(|r| r.namespace != namespace || r.ops.len() >= MAX_BATCH_OPS);
                    if must_flush {
                        self.flush_write_run(&mut pending)?;
                    }
                    let existed =
                        self.key_exists_with_pending(namespace, key, pending.as_ref(), op_idx)?;
                    if existed {
                        let run = pending.get_or_insert_with(|| PendingWriteRun {
                            namespace,
                            first_op_idx: op_idx,
                            ops: Vec::new(),
                        });
                        run.ops.push(StorageWriteOp::Delete { key: key.to_vec() });
                    }
                    rw.write_reply(NVE_MOD_STORAGE_METHOD_DELETE as u16, |w| {
                        ByteSink::put_bool(w, existed)
                    })
                    .map_err(|_| BatchError::protocol_at(op_idx, NveModStatus::Codec))?;
                }
            }
        }
        set_current_batch_op(NVE_DIRECT_BATCH_NO_OP_INDEX);
        iter.finish().map_err(BatchError::protocol)?;
        self.flush_write_run(&mut pending)?;
        let bytes = rw
            .finish()
            .map_err(|_| BatchError::protocol(NveModStatus::Codec))?;
        on_replies(bytes);
        Ok(())
    }
}
